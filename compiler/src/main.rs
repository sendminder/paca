mod files;
mod native;
use files::read_source;

use paca::{Entry, check, diagnostic::quote};
use std::{env, ffi::OsString, path::PathBuf, process::ExitCode};

const HELP: &str = "Paca — native language prototype

Usage:
  paca check <file.paca> [--syntax-only]
  paca fmt <file.paca> [--check]
  paca build <file.paca> [-o <executable>] [--release]
  paca run <file.paca> [--release]
  paca test <file.paca> [--release]
  paca --version

Use --format json to emit structured diagnostics on stderr.";

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Check,
    Syntax,
    Fmt,
    FmtCheck,
    Build,
    Run,
    Test,
}

struct Options {
    action: Action,
    source: PathBuf,
    output: Option<PathBuf>,
    release: bool,
}

fn parse(
    mut args: impl Iterator<Item = OsString>,
    json: &mut bool,
) -> Result<Option<Options>, String> {
    let command = args.next().ok_or(HELP)?;
    let mut action = match command.to_str() {
        Some("-h" | "--help") => {
            println!("{HELP}");
            return Ok(None);
        }
        Some("-V" | "--version") => {
            println!("paca {}", env!("CARGO_PKG_VERSION"));
            return Ok(None);
        }
        Some("check") => Action::Check,
        Some("fmt") => Action::Fmt,
        Some("build") => Action::Build,
        Some("run") => Action::Run,
        Some("test") => Action::Test,
        _ => return Err(HELP.into()),
    };
    let (mut source, mut output, mut release) = (None, None, false);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--check") if action == Action::Fmt => action = Action::FmtCheck,
            Some("--syntax-only") if action == Action::Check => action = Action::Syntax,
            Some("--format") => match args.next().as_deref().and_then(|x| x.to_str()) {
                Some("json") => *json = true,
                Some("text") => *json = false,
                _ => return Err("--format requires text or json".into()),
            },
            Some("--release") if matches!(action, Action::Build | Action::Run | Action::Test) => {
                release = true
            }
            Some("-o") if action == Action::Build && output.is_none() => {
                let path = args.next().ok_or("-o requires a path")?;
                if path.is_empty() || path.to_string_lossy().starts_with('-') {
                    return Err("-o requires a path".into());
                }
                output = Some(PathBuf::from(path))
            }
            _ if source.is_none() && !arg.to_string_lossy().starts_with('-') => {
                source = Some(PathBuf::from(arg))
            }
            _ => return Err(HELP.into()),
        }
    }
    let source = source.ok_or(HELP)?;
    Ok(Some(Options {
        action,
        source,
        output,
        release,
    }))
}

fn execute(json: &mut bool) -> Result<ExitCode, String> {
    let Some(options) = parse(env::args_os().skip(1), json)? else {
        return Ok(ExitCode::SUCCESS);
    };
    let path = &options.source;
    let filename = path.to_string_lossy();
    let input = read_source(path).map_err(|err| format!("{filename}: {err}"))?;
    if matches!(options.action, Action::Fmt | Action::FmtCheck) {
        let formatted = match paca::format_source(&input) {
            Ok(formatted) => formatted,
            Err(err) => {
                eprintln!("{}", err.render(&filename, &input, *json));
                return Ok(ExitCode::FAILURE);
            }
        };
        if formatted.as_bytes() != input {
            if options.action == Action::FmtCheck {
                let start = input
                    .iter()
                    .zip(formatted.as_bytes())
                    .take_while(|(a, b)| a == b)
                    .count();
                let err = paca::diagnostic::Diagnostic::new(
                    "S0102",
                    paca::diagnostic::Span { start, end: start },
                    "포맷이 필요합니다. paca fmt로 정리하세요.",
                );
                eprintln!("{}", err.render(&filename, &input, *json));
                return Ok(ExitCode::FAILURE);
            }
            files::replace_source(path, &input, &formatted)
                .map_err(|err| format!("{filename}: {err}"))?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    if options.action == Action::Syntax {
        if let Err(err) = paca::parse(&input) {
            eprintln!("{}", err.render(&filename, &input, *json));
            return Ok(ExitCode::FAILURE);
        }
        return Ok(ExitCode::SUCCESS);
    }
    let program = match check(&input) {
        Ok(program) => program,
        Err(err) => {
            eprintln!("{}", err.render(&filename, &input, *json));
            return Ok(ExitCode::FAILURE);
        }
    };
    let entry = match options.action {
        Action::Check | Action::Syntax | Action::Fmt | Action::FmtCheck => {
            return Ok(ExitCode::SUCCESS);
        }
        Action::Test => Entry::Tests,
        Action::Run | Action::Build => Entry::Main,
    };
    let source = match program.rust_source(entry) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{}", err.render(&filename, &input, *json));
            return Ok(ExitCode::FAILURE);
        }
    };
    match options.action {
        Action::Check | Action::Syntax | Action::Fmt | Action::FmtCheck => unreachable!(),
        Action::Build => {
            let output = options.output.unwrap_or_else(|| path.with_extension(""));
            native::build(path, &source, &output, options.release)
                .map_err(|e| format!("{}: {e}", output.display()))?;
        }
        Action::Run | Action::Test => {
            let status = native::run(&source, options.release).map_err(|e| e.to_string())?;
            return Ok(ExitCode::from(status.code().unwrap_or(1) as u8));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let mut json = false;
    match execute(&mut json) {
        Ok(code) => code,
        Err(message) => {
            if json {
                eprintln!(
                    r#"{{"schema":1,"code":"CLI","severity":"error","message":{}}}"#,
                    quote(&message)
                );
            } else {
                eprintln!("{message}");
            }
            ExitCode::from(2)
        }
    }
}
