//! Pages in the interpreter: the views of a program drawn and clicked
//! through as the web target's runtime (veree-codegen-web src/view.js)
//! does in its test driver (src/driver.mjs), printing the same tree. The
//! differential test compares the two, so views run in the interpreter
//! as they do in the browser.

use crate::eval::{Flow, Interp};
use crate::value::Value;
use std::collections::HashMap;
use tree::{Act, Child, El, find};
use veree_ast::tast::view::{TNode, TRule};
use veree_ast::tast::{FnId, TProgram};
use veree_diagnostics::Sources;

mod tree;

/// Draw the page, then do each action of `actions` (lines as driver.mjs
/// reads them: `click LABEL`, `type LABEL: TEXT`, `go #/Name`), drawing it
/// after each. Returns what the driver prints and its exit code.
pub fn drive(prog: &TProgram, file: &Sources, actions: &str) -> (String, i32) {
    let mut page = Page {
        prog,
        file,
        store: HashMap::new(),
        focus: None,
        failure: None,
        hash: String::new(),
        drawn: Vec::new(),
    };
    page.render();
    let mut out = page.print("start");
    for line in actions.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (verb, arg) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "click" => match find(&page.drawn, &|e| e.clickable() && e.text_content() == arg) {
                Some(Act::Link(href)) => page.go(href),
                Some(act) => page.act(act, None),
                None => return (format!("{out}--- {line}: nothing to click\n"), 1),
            },
            "type" => {
                let (label, typed) = arg.split_once(": ").unwrap_or((arg, ""));
                for ch in typed.chars() {
                    match find(&page.drawn, &|e| e.labels(label)) {
                        Some(act) => page.act(act, Some(ch)),
                        None => {
                            return (format!("{out}--- {line}: no field labelled {label}\n"), 1);
                        }
                    }
                }
                if typed.is_empty() && find(&page.drawn, &|e| e.labels(label)).is_none() {
                    return (format!("{out}--- {line}: no field labelled {label}\n"), 1);
                }
            }
            "go" => page.go(arg.to_string()),
            _ => {}
        }
        out.push_str(&page.print(line));
    }
    (out, 0)
}

struct Page<'p> {
    prog: &'p TProgram,
    file: &'p Sources,
    /// Each shown view's states, by where it is shown.
    store: HashMap<String, Vec<Value>>,
    /// The key of the element clicked or typed in last.
    focus: Option<String>,
    failure: Option<String>,
    hash: String,
    drawn: Vec<Child>,
}

/// Where the names in scope of a view's nodes come from.
struct Ctx {
    /// The view's number in the program.
    decl: usize,
    key: String,
    base: usize,
    count: usize,
    iters: Vec<usize>,
}

type Drawn = Result<(), String>;

impl Page<'_> {
    fn go(&mut self, hash: String) {
        self.hash = hash;
        self.focus = None;
        self.render();
    }

    /// Click a button, or type one character into a field.
    fn act(&mut self, act: Act, typed: Option<char>) {
        match act {
            Act::Click {
                handler,
                decl,
                scope,
                view,
                base,
                count,
                key,
            } => {
                self.focus = Some(key);
                if self.failure.is_none() {
                    let scope = scope.iter().map(Value::deep_clone).collect();
                    match self.call(handler, scope) {
                        Ok((_, back)) => {
                            let states = self.store.get_mut(&view).expect("a shown view");
                            for (i, v) in back {
                                if i >= base && i - base < count {
                                    states[i - base] = v;
                                }
                            }
                            self.keep(decl, &view);
                        }
                        Err(message) => self.failure = Some(message),
                    }
                }
            }
            Act::Field {
                decl,
                view,
                state,
                mut value,
                key,
            } => {
                value.extend(typed);
                let states = self.store.get_mut(&view).expect("a shown view");
                states[state] = Value::Str(value.as_str().into());
                self.focus = Some(key);
                self.keep(decl, &view);
            }
            Act::Link(href) => return self.go(href),
        }
        self.render();
    }

    /// Check the invariants of view `decl`, shown at `key`, after a
    /// change of its states.
    fn keep(&mut self, decl: usize, key: &str) {
        let prog = self.prog;
        let rules = &prog.views[decl].invariants;
        if let Err(message) = self.check(rules, &self.store[key], decl, "invariant") {
            self.failure = Some(message);
        }
    }

    fn check(&self, rules: &[TRule], args: &[Value], decl: usize, what: &str) -> Drawn {
        for r in rules {
            if !self.value(r.func, args)?.bool() {
                let name = &self.prog.views[decl].name;
                let said = format!("{what} of `{name}` failed: {}", r.text);
                let span = self.prog.func(r.func).span;
                return Err(crate::trap_message(self.file, span, &said));
            }
        }
        Ok(())
    }

    fn render(&mut self) {
        let route = self.hash.strip_prefix("#/").unwrap_or("");
        let start = self
            .prog
            .views
            .iter()
            .position(|v| v.name == route && v.params.is_empty());
        let start = start.or_else(|| self.prog.views.iter().position(|v| v.name == "App"));
        let mut out = Vec::new();
        if self.failure.is_none()
            && let Some(v) = start
        {
            let name = self.prog.views[v].name.clone();
            if let Err(message) = self.view(v, Vec::new(), name, &mut out) {
                self.failure = Some(message);
            }
        }
        if let Some(message) = &self.failure {
            let mut e = El::new("pre", None);
            e.attrs.push(("role", "alert".into()));
            e.text = Some(message.clone());
            out = vec![Child::El(Box::new(e))];
        }
        self.drawn = out;
    }

    fn call(&self, f: FnId, args: Vec<Value>) -> Result<(Value, Vec<(usize, Value)>), String> {
        let mut input: &[u8] = b"";
        let mut sink = std::io::sink();
        let mut outside = crate::Outside::test();
        let mut x = Interp::new(
            self.prog,
            self.file,
            &mut input,
            &mut sink,
            &mut outside,
            None,
        );
        match x.call(f, args, self.prog.func(f).span) {
            Ok(v) => Ok((v, std::mem::take(&mut x.lent_back))),
            Err(Flow::Trap(message)) => Err(message),
            Err(_) => Err("the view stopped without a value".into()),
        }
    }

    fn value(&self, f: FnId, scope: &[Value]) -> Result<Value, String> {
        Ok(self.call(f, scope.to_vec())?.0)
    }

    fn text(&self, f: FnId, scope: &[Value]) -> Result<String, String> {
        Ok(self.value(f, scope)?.display())
    }

    fn view(&mut self, v: usize, args: Vec<Value>, key: String, out: &mut Vec<Child>) -> Drawn {
        let view = &self.prog.views[v];
        self.check(&view.requires, &args, v, "requires")?;
        if !self.store.contains_key(&key) {
            let mut states = Vec::new();
            for (_, f) in &view.states {
                states.push(self.value(*f, &args)?);
            }
            self.check(&view.invariants, &states, v, "invariant")?;
            self.store.insert(key.clone(), states);
        }
        let states = self.store[&key].clone();
        let mut ctx = Ctx {
            decl: v,
            key,
            base: args.len(),
            count: states.len(),
            iters: Vec::new(),
        };
        let scope: Vec<Value> = args.into_iter().chain(states).collect();
        self.nodes(&view.body, 1, &scope, &mut ctx, out)
    }

    /// Nodes numbered from `id` in walk order, as veree-codegen-web numbers
    /// them.
    fn nodes(
        &mut self,
        list: &[TNode],
        mut id: usize,
        sc: &[Value],
        ctx: &mut Ctx,
        out: &mut Vec<Child>,
    ) -> Drawn {
        for n in list {
            self.node(n, id, sc, ctx, out)?;
            id += size(n);
        }
        Ok(())
    }

    fn node(
        &mut self,
        n: &TNode,
        id: usize,
        sc: &[Value],
        ctx: &mut Ctx,
        out: &mut Vec<Child>,
    ) -> Drawn {
        let at = format!(
            "{}/{id}{}",
            ctx.key,
            ctx.iters
                .iter()
                .map(|i| format!(":{i}"))
                .collect::<String>()
        );
        let class = |s: &Option<usize>| s.map(|i| class_name(&self.prog.styles[i].name));
        match n {
            TNode::Text { value, style } => {
                let mut e = El::new("p", class(style));
                e.text = Some(self.text(*value, sc)?);
                out.push(Child::El(Box::new(e)));
            }
            TNode::Button {
                label,
                style,
                on_click,
            } => {
                let mut e = El::new("button", class(style));
                e.text = Some(self.text(*label, sc)?);
                e.act = Some(Act::Click {
                    handler: *on_click,
                    decl: ctx.decl,
                    scope: sc.to_vec(),
                    view: ctx.key.clone(),
                    base: ctx.base,
                    count: ctx.count,
                    key: at.clone(),
                });
                e.key = Some(at);
                out.push(Child::El(Box::new(e)));
            }
            TNode::Input { label, state, .. } => {
                let mut e = El::new("label", Some("v-input".into()));
                let mut field = El::new("input", None);
                let value = self.store[&ctx.key][*state].display();
                field.value = Some(value.clone());
                field.act = Some(Act::Field {
                    decl: ctx.decl,
                    view: ctx.key.clone(),
                    state: *state,
                    value,
                    key: at.clone(),
                });
                field.key = Some(at);
                e.children = vec![
                    Child::Text(self.text(*label, sc)?),
                    Child::El(Box::new(field)),
                ];
                out.push(Child::El(Box::new(e)));
            }
            TNode::Image { src, alt } => {
                let mut e = El::new("img", None);
                e.attrs.push(("src", self.text(*src, sc)?));
                e.attrs.push(("alt", self.text(*alt, sc)?));
                out.push(Child::El(Box::new(e)));
            }
            TNode::Link { label, to, style } => {
                let mut e = El::new("a", class(style));
                let href = format!("#/{}", self.prog.views[*to].name);
                e.attrs.push(("href", href.clone()));
                e.text = Some(self.text(*label, sc)?);
                e.act = Some(Act::Link(href));
                e.key = Some(at);
                out.push(Child::El(Box::new(e)));
            }
            TNode::Stack {
                row,
                gap,
                style,
                children,
            } => {
                let kind = if *row { "v-row" } else { "v-column" };
                let class = match class(style) {
                    Some(s) => format!("{kind} {s}"),
                    None => kind.to_string(),
                };
                let mut e = El::new("div", Some(class));
                if let Some(g) = gap {
                    e.attrs.push(("style", format!("gap: {g}px")));
                }
                self.nodes(children, id + 1, sc, ctx, &mut e.children)?;
                out.push(Child::El(Box::new(e)));
            }
            TNode::If {
                branches,
                otherwise,
            } => {
                let mut first = id + 1;
                for (cond, body) in branches {
                    if self.value(*cond, sc)?.bool() {
                        return self.nodes(body, first, sc, ctx, out);
                    }
                    first += body.iter().map(size).sum::<usize>();
                }
                self.nodes(otherwise, first, sc, ctx, out)?;
            }
            TNode::For { items, hi, body } => {
                let list: Vec<Value> = match hi {
                    Some(hi) => {
                        let lo = self.value(*items, sc)?.int();
                        let hi = self.value(*hi, sc)?.int();
                        (lo..hi).map(Value::Int).collect()
                    }
                    None => match self.value(*items, sc)? {
                        Value::Array(xs) => xs.borrow().clone(),
                        _ => Vec::new(),
                    },
                };
                for (i, x) in list.into_iter().enumerate() {
                    ctx.iters.push(i);
                    let mut inner = sc.to_vec();
                    inner.push(x);
                    let drawn = self.nodes(body, id + 1, &inner, ctx, out);
                    ctx.iters.pop();
                    drawn?;
                }
            }
            TNode::Use { view, args, .. } => {
                let mut values = Vec::new();
                for a in args {
                    values.push(self.value(*a, sc)?);
                }
                self.view(*view, values, at, out)?;
            }
        }
        Ok(())
    }

    /// The page as driver.mjs prints it, under `--- TITLE`.
    fn print(&self, title: &str) -> String {
        let mut out = format!("--- {title}\n");
        for c in &self.drawn {
            tree::show(c, 0, &self.focus, &mut out);
        }
        out
    }
}

/// How many nodes `n` is, itself and those inside it.
fn size(n: &TNode) -> usize {
    let all = |list: &[TNode]| list.iter().map(size).sum::<usize>();
    1 + match n {
        TNode::Stack { children, .. } => all(children),
        TNode::If {
            branches,
            otherwise,
        } => branches.iter().map(|(_, b)| all(b)).sum::<usize>() + all(otherwise),
        TNode::For { body, .. } => all(body),
        _ => 0,
    }
}

/// The CSS class of a style, as veree-codegen-web names it.
fn class_name(name: &str) -> String {
    format!("s-{}", name.replace('.', "-"))
}
