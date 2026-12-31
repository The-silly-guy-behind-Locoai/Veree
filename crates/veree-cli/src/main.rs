use std::process::ExitCode;
use veree_cli::{EXIT_ERRORS, EXIT_USAGE, Outcome};
use veree_diagnostics::SourceFile;

/// The most `build --depth` allows: the C runtime's 1 GiB stack holds a
/// million frames of a wrapper and a body.
const MAX_DEPTH: u32 = 1_000_000;

/// The help text, printed after a usage error.
const USAGE: &str = include_str!("usage.txt");

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = match veree_cli::veree_driver_chosen() {
        Ok(true) => match veree_cli::launch(&args) {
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

/// The commands on the dependencies of the package in this folder.
fn dependencies(command: &str, flags: &[String], paths: &[String]) -> Outcome {
    let here = std::path::Path::new(".");
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let tag = flags.iter().find_map(|f| f.strip_prefix("--tag="));
    let rev = flags.iter().find_map(|f| f.strip_prefix("--rev="));
    let known = |f: &String| match command {
        "add" => f.starts_with("--tag=") || f.starts_with("--rev="),
        "fetch" => f == "--locked",
        _ => false,
    };
    if let Some(bad) = flags.iter().find(|f| !known(f)) {
        return usage(&format!("unknown option `{bad}` for `{command}`"));
    }
    match (command, paths.as_slice()) {
        ("add", [name, source]) => veree_cli::add(here, name, source, tag, rev),
        ("add", _) => usage("`add` takes a name and a source: `veree add log ../log`"),
        ("remove", [name]) => veree_cli::remove(here, name),
        ("remove", _) => usage("`remove` takes a dependency: `veree remove log`"),
        ("fetch", []) => veree_cli::fetch(here, !flags.is_empty()),
        ("update", []) => veree_cli::update(here, None),
        ("update", [name]) => veree_cli::update(here, Some(name)),
        ("packages", []) => veree_cli::list_packages(here),
        ("update", _) => usage("`update` takes at most one dependency"),
        _ => usage(&format!("`{command}` takes no argument")),
    }
}

/// `veree grammar [--gbnf]` prints the grammar; `veree grammar --check
/// <file>` says where a file leaves it; `--json-schema` prints the
/// schema of syntax trees as JSON.
fn grammar(flags: &[String], paths: &[String]) -> Outcome {
    let known = ["--gbnf", "--check", "--json-schema"];
    if let Some(bad) = flags.iter().find(|f| !known.contains(&f.as_str())) {
        return usage(&format!("unknown option `{bad}` for `grammar`"));
    }
    if flags.iter().any(|f| f == "--json-schema") {
        return match (paths, flags.len()) {
            ([], 1) => Outcome::ok(veree_grammar::json_schema()),
            _ => usage("`grammar --json-schema` takes no file and no other option"),
        };
    }
    if !flags.iter().any(|f| f == "--check") {
        return match paths {
            [] => Outcome::ok(veree_grammar::gbnf()),
            _ => usage("`grammar` takes no file, except with --check"),
        };
    }
    let [path] = paths else {
        return usage("`grammar --check` needs one .vr file");
    };
    match read(path) {
        Ok(file) => veree_cli::grammar_check(&file),
        Err(o) => o,
    }
}

/// The options of `veree test` among `flags` (`--name=value`).
fn test_options(flags: &[String]) -> Result<veree_cli::TestOptions, String> {
    let mut o = veree_cli::TestOptions::default();
    for f in flags {
        if let Some(text) = f.strip_prefix("-k=") {
            o.filter = Some(text.to_string());
        } else if let Some(n) = f.strip_prefix("--slowest=") {
            match n.parse() {
                Ok(n) => o.slowest = Some(n),
                Err(_) => return Err("`--slowest N` needs a number".to_string()),
            }
        } else if let Some(tag) = f.strip_prefix("--tag=") {
            o.tags.push(tag.to_string());
        } else if let Some(tag) = f.strip_prefix("--skip-tag=") {
            o.skip_tags.push(tag.to_string());
        } else if let Some(text) = f.strip_prefix("--seeds=") {
            let Some(seeds) = veree_cli::parse_seeds(text) else {
                return Err("`--seeds START:COUNT` needs numbers, COUNT up to 1000000".into());
            };
            o.seeds = Some(seeds);
        } else if let Some(text) = f.strip_prefix("--seed=") {
            match text.parse::<i64>() {
                Ok(s) if s < i64::MAX => o.seeds = Some((s, 1)),
                _ => return Err("`--seed S` needs a number".into()),
            }
        } else if f == "--list" {
            o.list = true;
        }
    }
    Ok(o)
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
    // `veree run file.vr a b`: the words after the file are the program's.
    let mut program_args = Vec::new();
    let mut rest = args[1..].iter();
    while let Some(a) = rest.next() {
        if command == "run" && !paths.is_empty() {
            program_args.push(a.clone());
        } else if [
            "--target",
            "--record",
            "--tasks",
            "--steps",
            "--depth",
            "--arch",
            "-k",
            "--slowest",
            "--tag",
            "--rev",
            "--skip-tag",
            "--seeds",
            "--seed",
            "--link-dir",
            "--include-dir",
        ]
        .contains(&a.as_str())
        {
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
                veree_cli::approve(std::path::Path::new("veree.toml"), dep, effect)
            }
            _ => usage("`approve` takes a dependency and an effect: `veree approve log io`"),
        };
    }
    if let "add" | "remove" | "fetch" | "update" | "packages" = command.as_str() {
        return dependencies(command, &flags, &paths);
    }
    if command == "new" {
        return match (flags.as_slice(), paths.as_slice()) {
            ([], [dir]) => veree_cli::new_package(std::path::Path::new(dir)),
            ([web], [dir]) if web == "--web" => {
                veree_cli::new_web_package(std::path::Path::new(dir))
            }
            _ => usage("`new` takes the new package's folder: `veree new [--web] my_tool`"),
        };
    }
    if command == "publish" {
        return match (flags.as_slice(), paths.as_slice()) {
            ([], [dir]) => veree_cli::publish(std::path::Path::new(dir)),
            _ => usage("`publish` takes the package's folder: `veree publish .`"),
        };
    }
    if command == "replay" {
        return match (flags.as_slice(), paths.as_slice()) {
            ([], [trace]) => veree_cli::replay_trace(std::path::Path::new(trace)),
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
            Ok(file) => veree_cli::run_recording(
                &file,
                std::path::Path::new(trace),
                &mut std::io::BufReader::new(std::io::stdin()),
                &mut std::io::stdout(),
                veree_interp::Outside {
                    args: program_args,
                    echo_errors: true,
                    ..veree_cli::outside_from_env()
                },
            ),
            Err(o) => o,
        };
    }
    let (path, second) = match paths.as_slice() {
        [path] => (path, None),
        [path, second] if command == "context" || command == "diff" || command == "names" => {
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
    let mut limits = veree_cli::DEFAULT_LIMITS;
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
    // `build --target native --arch x86-64`: another processor than this one.
    let mut arch = veree_codegen_native::Arch::host();
    if let Some(name) = flags.iter().find_map(|f| f.strip_prefix("--arch=")) {
        let chosen = match name {
            "arm64" | "aarch64" => Some(veree_codegen_native::Arch::Arm64),
            "x86-64" | "x86_64" => Some(veree_codegen_native::Arch::X86_64),
            _ => None,
        };
        match chosen {
            Some(a) if command == "build" && has("--target=native") => {
                arch = Some(a);
                numbers.push(format!("--arch={name}"));
            }
            _ => {
                return usage("`--arch A` needs `build --target native` and `arm64` or `x86-64`");
            }
        }
    }
    let tests = match test_options(&flags) {
        Ok(t) => t,
        Err(message) => return usage(&message),
    };
    if command == "test" {
        numbers.extend(
            flags
                .iter()
                .filter(|f| {
                    [
                        "-k=",
                        "--slowest=",
                        "--tag=",
                        "--skip-tag=",
                        "--seeds=",
                        "--seed=",
                    ]
                    .iter()
                    .any(|name| f.starts_with(name))
                })
                .cloned(),
        );
    }
    // `build --target c --link-dir DIR --include-dir DIR`: where the
    // program's C libraries and their headers are, if not where `cc` looks.
    let mut foreign = veree_cli::Foreign::default();
    for f in &flags {
        for (name, dirs) in [
            ("--link-dir=", &mut foreign.link_dirs),
            ("--include-dir=", &mut foreign.include_dirs),
        ] {
            if let Some(dir) = f.strip_prefix(name) {
                if command != "build" || !has("--target=c") {
                    let flag = name.trim_end_matches('=');
                    return usage(&format!("`{flag} DIR` needs `build --target c`"));
                }
                dirs.push(dir.into());
                numbers.push(f.clone());
            }
        }
    }
    let allowed: &[&str] = match command.as_str() {
        "tokens" | "run" | "explain" | "context" | "diff" | "expand" => &[],
        "test" => &["--list"],
        "ast" => &["--json", "--spans"],
        "fmt" => &["--check", "--from-json"],
        "check" => &["--json", "--strength", "--explore"],
        "prove" => &["--json", "--save"],
        "trust" | "names" => &["--json"],
        "export" => &["--lean"],
        "build" => &[
            "--target=c",
            "--target=wasm",
            "--target=wasi",
            "--target=js",
            "--target=native",
            "--target=llvm",
            "--target=web",
            "--proved",
            "--threads",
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
        "tokens" => veree_cli::tokens(&file),
        "ast" if has("--json") => veree_cli::ast_json(&file),
        "ast" if has("--spans") => veree_cli::ast_spans(&file),
        "ast" => veree_cli::ast(&file),
        "fmt" if has("--from-json") => from_json(path, &file),
        "fmt" => fmt(path, &file, has("--check")),
        "check" if has("--strength") => veree_cli::strength(&file, has("--json")),
        "check" if has("--explore") => veree_cli::explore(&file, limits),
        "check" => veree_cli::check(&file, has("--json")),
        "prove" => veree_cli::prove_saving(&file, has("--json"), has("--save")),
        "test" => {
            let file_name = path.to_string();
            veree_cli::test_chosen(
                &file,
                &veree_cli::TestOptions {
                    file: file_name,
                    ..tests
                },
            )
        }
        "explain" => veree_cli::explain(&file),
        "export" if has("--lean") => veree_cli::export_lean(&file),
        "export" => usage("export needs `--lean`, the only format for now"),
        "trust" => veree_cli::trust(&file, has("--json")),
        "expand" => veree_cli::expand(&file),
        "context" => veree_cli::context(&file, second),
        "names" => veree_cli::names(&file, second, has("--json")),
        "diff" => match second.map(read) {
            Some(Ok(new)) => veree_cli::diff(&file, &new),
            Some(Err(o)) => o,
            None => usage("diff needs two .vr files: the old, then the new"),
        },
        "run" => veree_cli::run_to(
            &file,
            &mut std::io::BufReader::new(std::io::stdin()),
            &mut std::io::stdout(),
            &mut veree_interp::Outside {
                args: program_args,
                echo_errors: true,
                ..veree_cli::outside_from_env()
            },
        ),
        "build" => {
            if has("--threads") && !has("--target=c") {
                return usage("`--threads` needs `build --target c`");
            }
            if has("--target=wasm") {
                return veree_cli::build_wasm(path, &file, has("--proved"));
            }
            if has("--target=wasi") {
                return veree_cli::build_wasi(path, &file, has("--proved"));
            }
            if has("--target=native") {
                return veree_cli::build_native(path, &file, has("--proved"), arch);
            }
            if has("--target=llvm") {
                return veree_cli::build_llvm(path, &file, has("--proved"));
            }
            if has("--target=js") {
                return veree_cli::build_js(path, &file, has("--proved"));
            }
            if has("--target=web") {
                return veree_cli::build_web(path, &file);
            }
            if !has("--target=c") {
                return usage(
                    "build needs a target: `--target c`, `--target wasm`, `--target wasi`, `--target js`, `--target native`, `--target llvm` or `--target web`",
                );
            }
            veree_cli::build_c(
                path,
                &file,
                has("--proved"),
                depth,
                has("--threads"),
                foreign,
            )
        }
        _ => unreachable!("commands are validated above"),
    }
}

/// `veree fmt --from-json tree.json`: write the program to `tree.vr`.
fn from_json(path: &str, file: &SourceFile) -> Outcome {
    let text = match veree_cli::from_json(file) {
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
    let formatted = match veree_cli::fmt(file) {
        Ok(f) => f,
        Err(outcome) => return outcome,
    };
    if formatted == file.text {
        return Outcome::default();
    }
    if check_only {
        return Outcome {
            stderr: format!("{path} is not formatted; run `veree fmt {path}`\n"),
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
