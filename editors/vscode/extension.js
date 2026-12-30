"use strict";
// The VS Code side: commands, providers and diagnostics. The logic they use
// is in lib/core.js (pure) and lib/tools.js (runs `veree`); this file only
// connects them to the editor, so it stays small.

const vscode = require("vscode");
const fs = require("node:fs");
const path = require("node:path");
const core = require("./lib/core");
const tools = require("./lib/tools");

const SEVERITY = {
  error: () => vscode.DiagnosticSeverity.Error,
  warning: () => vscode.DiagnosticSeverity.Warning,
};

/** @param {vscode.ExtensionContext} context */
function activate(context) {
  const output = vscode.window.createOutputChannel("Veree");
  const checkDiagnostics = vscode.languages.createDiagnosticCollection("veree");
  const proveDiagnostics = vscode.languages.createDiagnosticCollection("veree-prove");
  const running = new Map(); // document uri -> AbortController of its check
  const touched = new Map(); // document uri -> uris that its last check put diagnostics on
  const warned = new Set(); // one message per kind of problem and session
  let completionRun = null;

  context.subscriptions.push(output, checkDiagnostics, proveDiagnostics);

  const setting = () => {
    // `veree.path` is declared machine-scoped, so a workspace file cannot set
    // it; reading only the user value as well keeps that true if VS Code changes.
    const i = vscode.workspace.getConfiguration("veree").inspect("path");
    return i.globalValue ?? i.defaultValue ?? "veree";
  };
  const option = (name) => vscode.workspace.getConfiguration("veree").get(name);
  const isVeree = (doc) => doc.languageId === "veree" && doc.uri.scheme === "file";

  /** The program to run, or null after telling the user why not (once per
   *  reason unless `loud`, which is for commands the user ran). */
  function program(loud) {
    if (!vscode.workspace.isTrusted) {
      if (loud) vscode.window.showWarningMessage("Veree: tools are not run in an untrusted workspace. Trust the workspace to check, prove or format.");
      return null;
    }
    const folders = (vscode.workspace.workspaceFolders || []).map((f) => f.uri.fsPath);
    const found = core.resolveProgram({
      setting: setting(), pathEnv: process.env.PATH || "", pathExt: process.env.PATHEXT || "",
      workspaceFolders: folders, fs: tools.fsProbe,
    });
    if (found.ok) return found.path;
    if (loud || !warned.has(found.reason)) {
      warned.add(found.reason);
      vscode.window.showErrorMessage(`Veree: ${found.message}`, "Open Settings").then((choice) => {
        if (choice) vscode.commands.executeCommand("workbench.action.openSettings", "veree.path");
      });
    }
    return null;
  }

  const toVscode = (items) => items.map((d) => {
    const r = new vscode.Range(d.range.start.line, d.range.start.character, d.range.end.line, d.range.end.character);
    const diagnostic = new vscode.Diagnostic(r, d.message, SEVERITY[d.severity]());
    diagnostic.code = d.code;
    diagnostic.source = "veree";
    return diagnostic;
  });

  /** Put diagnostics from one run on the checked file and on the modules
   *  it uses; clear the files an earlier run marked and this one did not. */
  function publish(collection, document, diagnostics, memory) {
    const text = document.getText();
    const groups = core.groupByFile(diagnostics, document.uri.fsPath);
    const perUri = new Map();
    const add = (uri, items) => perUri.set(uri.toString(), { uri, items: [...(perUri.get(uri.toString())?.items || []), ...items] });
    for (const [name, list] of groups) {
      if (name === "") { add(document.uri, core.toEditorDiagnostics(text, list)); continue; }
      const file = path.resolve(path.dirname(document.uri.fsPath), name);
      let other = null;
      try { other = fs.readFileSync(file, "utf8"); } catch { /* library files such as std/ are not on disk */ }
      if (other === null) {
        // Not a file we can show: put it on the checked file, naming where it is.
        const moved = list.map((d) => ({ ...d, message: `in ${d.at}: ${d.message}`, span: { start: 0, end: 0 } }));
        add(document.uri, core.toEditorDiagnostics(text, moved));
      } else {
        add(vscode.Uri.file(file), core.toEditorDiagnostics(other, list));
      }
    }
    if (!perUri.has(document.uri.toString())) add(document.uri, []);
    const before = memory.get(document.uri.toString()) || [];
    for (const old of before) if (!perUri.has(old.toString())) collection.delete(old);
    for (const { uri, items } of perUri.values()) collection.set(uri, toVscode(items));
    memory.set(document.uri.toString(), [...perUri.values()].map((p) => p.uri));
  }

  function showToolFailure(collection, document, result) {
    output.appendLine(`[${new Date().toISOString()}] ${document.uri.fsPath}: ${result.error}`);
    if (result.notFound) {
      warned.delete("notFound");
      program(true);
      return;
    }
    collection.set(document.uri, [new vscode.Diagnostic(new vscode.Range(0, 0, 0, 0), `veree could not check this file: ${result.error}`, vscode.DiagnosticSeverity.Warning)]);
  }

  async function checkDocument(document, loud = false) {
    if (!isVeree(document) || !option("check.enable") && !loud) return;
    if (document.isDirty) return; // positions would not match the file on disk
    const exe = program(loud);
    if (!exe) return;
    const key = document.uri.toString();
    running.get(key)?.abort();
    const controller = new AbortController();
    running.set(key, controller);
    const version = document.version;
    const result = await tools.check(exe, document.uri.fsPath, { signal: controller.signal });
    if (running.get(key) === controller) running.delete(key);
    // Edited meanwhile: the places are those of the old text.
    if (result.aborted || document.version !== version) return;
    if (!result.ok) return showToolFailure(checkDiagnostics, document, result);
    publish(checkDiagnostics, document, result.diagnostics, touched);
  }

  const provedTouched = new Map();
  async function proveCommand() {
    const editor = vscode.window.activeTextEditor;
    if (!editor || !isVeree(editor.document)) {
      vscode.window.showInformationMessage("Veree: open a saved .vr file to prove it.");
      return;
    }
    const document = editor.document;
    if (!(await document.save())) return;
    const exe = program(true);
    if (!exe) return;
    await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Notification, title: "Veree: proving…", cancellable: true },
      async (_progress, token) => {
        const controller = new AbortController();
        token.onCancellationRequested(() => controller.abort());
        const version = document.version;
        const result = await tools.prove(exe, document.uri.fsPath, { signal: controller.signal });
        if (result.aborted) return;
        if (!result.ok) {
          output.appendLine(`prove failed: ${result.error}`);
          vscode.window.showErrorMessage(`Veree: prove failed: ${result.error.split("\n")[0]}`);
          return;
        }
        if (document.version !== version) {
          vscode.window.showInformationMessage("Veree: the file changed while it was being proved. Prove it again.");
          return;
        }
        publish(proveDiagnostics, document, result.diagnostics, provedTouched);
        const message = core.proveMessage(result.summary, result.diagnostics);
        const show = { info: "showInformationMessage", warning: "showWarningMessage", error: "showErrorMessage" }[message.level];
        vscode.window[show](message.text);
      },
    );
  }

  // Proof results describe the text that was proved; drop them when it changes.
  const onChange = vscode.workspace.onDidChangeTextDocument((e) => {
    if (e.contentChanges.length === 0) return;
    for (const uri of provedTouched.get(e.document.uri.toString()) || []) proveDiagnostics.delete(uri);
    provedTouched.delete(e.document.uri.toString());
  });

  const formatter = vscode.languages.registerDocumentFormattingEditProvider("veree", {
    async provideDocumentFormattingEdits(document, _options, token) {
      const exe = program(true);
      if (!exe) return [];
      const controller = new AbortController();
      token.onCancellationRequested(() => controller.abort());
      const original = document.getText();
      const result = await tools.format(exe, original, document.fileName, { signal: controller.signal });
      if (!result.ok) {
        output.appendLine(`format failed: ${result.error}`);
        vscode.window.setStatusBarMessage(`Veree: not formatted: ${String(result.error).split("\n")[0]}`, 8000);
        return []; // the user's text stays as it is
      }
      if (result.text === original.replace(/\r\n/g, "\n")) return [];
      const whole = new vscode.Range(document.positionAt(0), document.positionAt(original.length));
      return [vscode.TextEdit.replace(whole, result.text)];
    },
  });

  const completer = vscode.languages.registerCompletionItemProvider("veree", {
    async provideCompletionItems(document, position, token) {
      if (!option("completion.enable") || !isVeree(document)) return undefined;
      const exe = program(false);
      if (!exe) return undefined;
      completionRun?.abort();
      const controller = new AbortController();
      completionRun = controller;
      token.onCancellationRequested(() => controller.abort());
      await new Promise((r) => setTimeout(r, 150)); // typing quickly starts nothing
      if (controller.signal.aborted) return undefined;
      const found = await tools.names(exe, {
        file: document.uri.fsPath, text: document.getText(), onDisk: !document.isDirty,
        line: position.line, character: position.character,
      }, { signal: controller.signal });
      if (!found || controller.signal.aborted) return undefined;
      return found.names.map((n) => {
        const item = new vscode.CompletionItem(n.name, vscode.CompletionItemKind.Variable);
        item.detail = n.type;
        item.documentation = `${n.kind}${found.function ? ` in ${found.function}` : ""}`;
        return item;
      });
    },
  });

  context.subscriptions.push(
    onChange, formatter, completer,
    vscode.commands.registerCommand("veree.prove", proveCommand),
    vscode.commands.registerCommand("veree.check", () => {
      const editor = vscode.window.activeTextEditor;
      if (editor) return checkDocument(editor.document, true);
    }),
    vscode.workspace.onDidOpenTextDocument((d) => checkDocument(d)),
    vscode.workspace.onDidSaveTextDocument((d) => checkDocument(d)),
    vscode.workspace.onDidCloseTextDocument((d) => {
      const key = d.uri.toString();
      running.get(key)?.abort();
      for (const uri of touched.get(key) || []) checkDiagnostics.delete(uri);
      touched.delete(key);
      proveDiagnostics.delete(d.uri);
    }),
    vscode.workspace.onDidGrantWorkspaceTrust(() => vscode.workspace.textDocuments.forEach((d) => checkDocument(d))),
  );

  vscode.workspace.textDocuments.forEach((d) => checkDocument(d));
}

function deactivate() {}

module.exports = { activate, deactivate };
