use std::process::ExitCode;
use veri_cli::{EXIT_ERRORS, EXIT_USAGE, Outcome};
use veri_diagnostics::SourceFile;

/// The most `build --depth` allows: the C runtime's 1 GiB stack holds a
/// million frames of a wrapper and a body.
const MAX_DEPTH: u32 = 1_000_000;

const USAGE: &str = "usage: veri <command> <file.vr>

commands:
  tokens <file>               print the token stream
  ast [--json|--spans] <file> print the parsed syntax tree (--json: as JSON
                              that `fmt --from-json` reads back; --spans:
                              with each node's source span)
  fmt [--check] <file>        rewrite the file in canonical layout
  expand <file>               print the file with its macro calls expanded
  check [--json] <file>       check syntax, layout, names and types
  check --strength <file>     change proved code in small ways; report changes
                              that every proof still accepts (weak specs)
  check --explore [--tasks N] [--steps N] <file>
                              run the tasks in many orders; report one whose
                              result differs from the default order's
  prove [--json] [--save] <file>
                              check, then prove with Z3 that no runtime check
                              fails; --save keeps failing calls in tests/found/
  test <file>                 run examples, test blocks and property tests,
                              then the failing calls saved in tests/found/
  explain <file>              say every contract in plain English
  export --lean <file>        write file.lean: the pure functions as Lean
                              definitions, their ensures as theorems, which
                              Lean re-checks if it is installed
  trust [--json] <file>       list what is trusted without proof: each
                              `unsafe:` block and its trusted ensures
  context <file> [symbol]     print the specs a task needs, without bodies:
                              the whole file, or a function, type or
                              Type.method with what it uses
  grammar [--gbnf]            print the grammar of canonical Veri as GBNF,
                              for constrained decoding
  grammar --check <file>      say where a file leaves that grammar
  grammar --json-schema       print the JSON Schema of syntax trees, as
                              `ast --json` writes and `fmt --from-json` reads
  diff <old> <new>            spec changes apart from code changes; marks a
                              weaker ensures or stronger requires (decided by
                              Z3) and names the version bump they need
  run [--record <trace>] <file> [words...]
                              check, then run with the interpreter, the words
                              after the file as its `program_args()`;
                              --record saves the input and output to a trace
  replay <trace>              rerun a recorded program on its recorded input
                              and report the first difference
  new <folder>                create a package: veri.toml and main.vr
  approve <dep> <effect>      allow dependency <dep> the effect <effect> in
                              ./veri.toml
  publish <folder>            release the package in <folder>: compare its
                              specs with the last release (.veri/release)
                              and pick or check the version bump
  build --target c|wasm|js|native|web [--proved] [--depth N] <file>
                              check, then compile: to C and build it with cc,
                              to WebAssembly (`node NAME.wasm.mjs`), to
                              JavaScript (`node NAME.mjs`), to native
                              arm64 code, or to a web page (NAME.html, from
                              the views); --proved leaves out the checks Z3
                              proves; --depth N lets calls nest N deep in C
                              (default 10000)

environment:
  VERI_DRIVER=veri            run the command with the driver written in
                              Veri (selfhost/veri.vr), built once and kept
                              in ~/.cache/veri (or VERI_CACHE)
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = match veri_cli::veri_driver_chosen() {
        Ok(true) => match veri_cli::launch(&args) {
            Ok(code) => return ExitCode::from(code.clamp(0, 255) as u8),
            Err(o) => o,
        },
        Ok(false) => dispatch(&args),
        Err(o) => o,
    };
    print!("{}", outcome.stdout);
    eprint!("{}", outcome.stderr);
    ExitCode::from(outcome.code.clamp(0, 255) as u8)
}

/// `veri grammar [--gbnf]` prints the grammar; `veri grammar --check
/// <file>` says where a file leaves it; `--json-schema` prints the
/// schema of syntax trees as JSON.
fn grammar(flags: &[String], paths: &[String]) -> Outcome {
    let known = ["--gbnf", "--check", "--json-schema"];
    if let Some(bad) = flags.iter().find(|f| !known.contains(&f.as_str())) {
        return usage(&format!("unknown option `{bad}` for `grammar`"));
    }
    if flags.iter().any(|f| f == "--json-schema") {
        return match (paths, flags.len()) {
            ([], 1) => Outcome::ok(veri_grammar::json_schema()),
            _ => usage("`grammar --json-schema` takes no file and no other option"),
        };
    }
    if !flags.iter().any(|f| f == "--check") {
        return match paths {
            [] => Outcome::ok(veri_grammar::gbnf()),
            _ => usage("`grammar` takes no file, except with --check"),
        };
    }
    let [path] = paths else {
        return usage("`grammar --check` needs one .vr file");
    };
    match read(path) {
        Ok(file) => veri_cli::grammar_check(&file),
        Err(o) => o,
    }
}

/// Read a source file named on the command line.
fn read(path: &str) -> Result<SourceFile, Outcome> {
    let text = std::fs::read_to_string(path).map_err(|e| Outcome {
        stderr: format!("error: cannot read {path}: {e}\n"),
        code: EXIT_ERRORS,
        ..Outcome::default()
    })?;
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    Ok(SourceFile::new(name, text).at(path))
}

fn usage(msg: &str) -> Outcome {
    Outcome {
        stderr: format!("error: {msg}\n\n{USAGE}"),
        code: EXIT_USAGE,
        ..Outcome::default()
    }
}

fn dispatch(args: &[String]) -> Outcome {
    let Some(command) = args.first() else {
        return usage("no command given");
    };
    let mut flags = Vec::new();
    let mut paths = Vec::new();
    // `veri run file.vr a b`: the words after the file are the program's.
    let mut program_args = Vec::new();
    let mut rest = args[1..].iter();
    while let Some(a) = rest.next() {
        if command == "run" && !paths.is_empty() {
            program_args.push(a.clone());
        } else if ["--target", "--record", "--tasks", "--steps", "--depth"].contains(&a.as_str()) {
            match rest.next() {
                Some(t) => flags.push(format!("{a}={t}")),
                None => return usage(&format!("{a} needs a value")),
            }
        } else if a.starts_with("--") {
            flags.push(a.clone());
        } else {
            paths.push(a.clone());
        }
    }
    if command == "grammar" {
        return grammar(&flags, &paths);
    }
    if command == "approve" {
        return match (flags.as_slice(), paths.as_slice()) {
            ([], [dep, effect]) => {
                veri_cli::approve(std::path::Path::new("veri.toml"), dep, effect)
            }
            _ => usage("`approve` takes a dependency and an effect: `veri approve log io`"),
        };
    }
    if command == "new" {
        return match (flags.as_slice(), paths.as_slice()) {
            ([], [dir]) => veri_cli::new_package(std::path::Path::new(dir)),
            _ => usage("`new` takes the new package's folder: `veri new my_tool`"),
        };
    }
    if command == "publish" {
        return match (flags.as_slice(), paths.as_slice()) {
            ([], [dir]) => veri_cli::publish(std::path::Path::new(dir)),
            _ => usage("`publish` takes the package's folder: `veri publish .`"),
        };
    }
    if command == "replay" {
        return match (flags.as_slice(), paths.as_slice()) {
            ([], [trace]) => veri_cli::replay_trace(std::path::Path::new(trace)),
            _ => usage("`replay` takes one trace file and no options"),
        };
    }
    let record = flags.iter().find_map(|f| f.strip_prefix("--record="));
    if let Some(trace) = record {
        if command != "run" {
            return usage("only `run` takes `--record`");
        }
        let [path] = paths.as_slice() else {
            return usage("expected exactly one .vr file");
        };
        return match read(path) {
            Ok(file) => veri_cli::run_recording(
                &file,
                std::path::Path::new(trace),
                &mut std::io::BufReader::new(std::io::stdin()),
                &mut std::io::stdout(),
                veri_interp::Outside {
                    args: program_args,
                    echo_errors: true,
                    ..veri_cli::outside_from_env()
                },
            ),
            Err(o) => o,
        };
    }
    let (path, second) = match paths.as_slice() {
        [path] => (path, None),
        [path, second] if command == "context" || command == "diff" => {
            (path, Some(second.as_str()))
        }
        _ if command == "diff" => return usage("diff needs two .vr files: the old, then the new"),
        _ => return usage("expected exactly one .vr file"),
    };
    let file = match read(path) {
        Ok(f) => f,
        Err(o) => return o,
    };
    let has = |f: &str| flags.iter().any(|x| x == f);
    let mut limits = veri_cli::DEFAULT_LIMITS;
    let mut numbers = Vec::new();
    for f in &flags {
        for (name, slot) in [
            ("--tasks=", &mut limits.tasks),
            ("--steps=", &mut limits.steps),
        ] {
            if let Some(n) = f.strip_prefix(name) {
                match n.parse() {
                    Ok(n) if command == "check" && has("--explore") => *slot = n,
                    _ => {
                        let flag = name.trim_end_matches('=');
                        return usage(&format!("`{flag} N` needs `check --explore` and a number"));
                    }
                }
                numbers.push(f.clone());
            }
        }
    }
    // `build --target c --depth N`: calls may nest N deep instead of 10000.
    let mut depth = None;
    if let Some(n) = flags.iter().find_map(|f| f.strip_prefix("--depth=")) {
        match n.parse::<u32>() {
            Ok(n) if command == "build" && has("--target=c") && (1..=MAX_DEPTH).contains(&n) => {
                depth = Some(n);
                numbers.push(format!("--depth={n}"));
            }
            _ => {
                return usage(&format!(
                    "`--depth N` needs `build --target c` and a number from 1 to {MAX_DEPTH}"
                ));
            }
        }
    }
    let allowed: &[&str] = match command.as_str() {
        "tokens" | "run" | "test" | "explain" | "context" | "diff" | "expand" => &[],
        "ast" => &["--json", "--spans"],
        "fmt" => &["--check", "--from-json"],
        "check" => &["--json", "--strength", "--explore"],
        "prove" => &["--json", "--save"],
        "trust" => &["--json"],
        "export" => &["--lean"],
        "build" => &[
            "--target=c",
            "--target=wasm",
            "--target=js",
            "--target=native",
            "--target=web",
            "--proved",
        ],
        other => return usage(&format!("unknown command `{other}`")),
    };
    if let Some(bad) = flags
        .iter()
        .find(|f| !allowed.contains(&f.as_str()) && !numbers.contains(f))
    {
        return usage(&format!("unknown option `{bad}` for `{command}`"));
    }
    match command.as_str() {
        "tokens" => veri_cli::tokens(&file),
        "ast" if has("--json") => veri_cli::ast_json(&file),
        "ast" if has("--spans") => veri_cli::ast_spans(&file),
        "ast" => veri_cli::ast(&file),
        "fmt" if has("--from-json") => from_json(path, &file),
        "fmt" => fmt(path, &file, has("--check")),
        "check" if has("--strength") => veri_cli::strength(&file, has("--json")),
        "check" if has("--explore") => veri_cli::explore(&file, limits),
        "check" => veri_cli::check(&file, has("--json")),
        "prove" => veri_cli::prove_saving(&file, has("--json"), has("--save")),
        "test" => veri_cli::test_found(&file),
        "explain" => veri_cli::explain(&file),
        "export" if has("--lean") => veri_cli::export_lean(&file),
        "export" => usage("export needs `--lean`, the only format for now"),
        "trust" => veri_cli::trust(&file, has("--json")),
        "expand" => veri_cli::expand(&file),
        "context" => veri_cli::context(&file, second),
        "diff" => match second.map(read) {
            Some(Ok(new)) => veri_cli::diff(&file, &new),
            Some(Err(o)) => o,
            None => usage("diff needs two .vr files: the old, then the new"),
        },
        "run" => veri_cli::run_to(
            &file,
            &mut std::io::BufReader::new(std::io::stdin()),
            &mut std::io::stdout(),
            &mut veri_interp::Outside {
                args: program_args,
                echo_errors: true,
                ..veri_cli::outside_from_env()
            },
        ),
        "build" => {
            if has("--target=wasm") {
                return veri_cli::build_wasm(path, &file, has("--proved"));
            }
            if has("--target=native") {
                return veri_cli::build_native(path, &file, has("--proved"));
            }
            if has("--target=js") {
                return veri_cli::build_js(path, &file, has("--proved"));
            }
            if has("--target=web") {
                return veri_cli::build_web(path, &file);
            }
            if !has("--target=c") {
                return usage(
                    "build needs a target: `--target c`, `--target wasm`, `--target js`, `--target native` or `--target web`",
                );
            }
            veri_cli::build_c(path, &file, has("--proved"), depth)
        }
        _ => unreachable!("commands are validated above"),
    }
}

/// `veri fmt --from-json tree.json`: write the program to `tree.vr`.
fn from_json(path: &str, file: &SourceFile) -> Outcome {
    let text = match veri_cli::from_json(file) {
        Ok(t) => t,
        Err(o) => return o,
    };
    let out = std::path::Path::new(path).with_extension("vr");
    match std::fs::write(&out, text) {
        Ok(()) => Outcome::ok(format!("wrote {}\n", out.display())),
        Err(e) => Outcome {
            stderr: format!("error: cannot write {}: {e}\n", out.display()),
            code: EXIT_ERRORS,
            ..Outcome::default()
        },
    }
}

fn fmt(path: &str, file: &SourceFile, check_only: bool) -> Outcome {
    let formatted = match veri_cli::fmt(file) {
        Ok(f) => f,
        Err(outcome) => return outcome,
    };
    if formatted == file.text {
        return Outcome::default();
    }
    if check_only {
        return Outcome {
            stderr: format!("{path} is not formatted; run `veri fmt {path}`\n"),
            code: EXIT_ERRORS,
            ..Outcome::default()
        };
    }
    match std::fs::write(path, formatted) {
        Ok(()) => Outcome::ok(format!("formatted {path}\n")),
        Err(e) => Outcome {
            stderr: format!("error: cannot write {path}: {e}\n"),
            code: EXIT_ERRORS,
            ..Outcome::default()
        },
    }
}
