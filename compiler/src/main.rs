mod files;
mod inspect;
mod native;
mod sdk;
use files::read_source;

use paca::{
    Entry, Schema, check,
    diagnostic::{self, Diagnostic, Span, quote},
};
use std::io::Write;
use std::{env, ffi::OsString, path::PathBuf, process::ExitCode};

const HELP: &str = "Paca — native language prototype

Usage:
  paca new <directory|file.paca> [--service]
  paca check <file.paca> [--syntax-only]
  paca fmt <file.paca> [--check]
  paca inspect <file.paca> [--components] [--target x86_64-unknown-linux-musl]
  paca schema openapi <file.paca> [-o <openapi.json>]
  paca schema proto <file.paca> [-o <schema.proto>]
  paca compat <previous.paca> <current.paca>
  paca build <file.paca> [-o <executable>] [--release] [--target x86_64-unknown-linux-musl]
  paca run <file.paca> [--release]
  paca test <file.paca> [--release]
  paca --version

Use --format json for structured diagnostics on stderr and inspection reports on stdout.";

#[derive(Clone, Copy, PartialEq)]
enum Action {
    New { service: bool },
    Check,
    Syntax,
    Fmt,
    FmtCheck,
    Schema(Schema),
    Inspect { components: bool },
    Compat,
    Build,
    Run,
    Test,
}

struct Options {
    action: Action,
    source: PathBuf,
    previous: Option<PathBuf>,
    output: Option<PathBuf>,
    release: bool,
    target: native::Target,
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
        Some("new") => Action::New { service: false },
        Some("check") => Action::Check,
        Some("fmt") => Action::Fmt,
        Some("inspect") => Action::Inspect { components: false },
        Some("schema") => match args.next().as_deref().and_then(|x| x.to_str()) {
            Some("proto") => Action::Schema(Schema::Proto),
            Some("openapi") => Action::Schema(Schema::OpenApi),
            _ => return Err(HELP.into()),
        },
        Some("compat") => Action::Compat,
        Some("build") => Action::Build,
        Some("run") => Action::Run,
        Some("test") => Action::Test,
        _ => return Err(HELP.into()),
    };
    let (mut source, mut output, mut release) = (None, None, false);
    let mut previous = None;
    let mut target = native::Target::Host;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--service") if matches!(action, Action::New { service: false }) => {
                action = Action::New { service: true }
            }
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
            Some("--components") if matches!(action, Action::Inspect { components: false }) => {
                action = Action::Inspect { components: true }
            }
            Some("--target")
                if matches!(action, Action::Build | Action::Inspect { .. })
                    && target == native::Target::Host =>
            {
                if args.next().as_deref().and_then(|x| x.to_str()) != Some(native::LINUX_MUSL) {
                    return Err(format!("--target requires {}", native::LINUX_MUSL));
                }
                target = native::Target::LinuxMusl;
            }
            Some("-o")
                if matches!(action, Action::Build | Action::Schema(_)) && output.is_none() =>
            {
                let path = args.next().ok_or("-o requires a path")?;
                if path.is_empty() || path.to_string_lossy().starts_with('-') {
                    return Err("-o requires a path".into());
                }
                output = Some(PathBuf::from(path))
            }
            _ if action == Action::Compat
                && previous.is_none()
                && !arg.to_string_lossy().starts_with('-') =>
            {
                previous = Some(PathBuf::from(arg))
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
        previous,
        output,
        release,
        target,
    }))
}

enum Task {
    Nothing,
    Format(String),
    Schema(String),
    Inspect(Box<paca::Program>, bool),
    Build(paca::NativeCode),
    Run(paca::NativeCode),
}

fn prepare(
    action: Action,
    input: &[u8],
    previous: Option<&paca::Program>,
) -> diagnostic::Result<Task> {
    match action {
        Action::New { .. } => unreachable!("new does not read a source file"),
        Action::Syntax => {
            paca::parse(input)?;
            Ok(Task::Nothing)
        }
        Action::Compat => {
            check(input)?.compatible_with(previous.expect("compat takes two source paths"))?;
            Ok(Task::Nothing)
        }
        Action::Check => {
            check(input)?;
            Ok(Task::Nothing)
        }
        Action::Inspect { components } => Ok(Task::Inspect(Box::new(check(input)?), components)),
        Action::Schema(kind) => Ok(Task::Schema(check(input)?.schema(kind)?)),
        Action::Build => Ok(Task::Build(check(input)?.rust_source(Entry::Main)?)),
        Action::Run => Ok(Task::Run(check(input)?.rust_source(Entry::Main)?)),
        Action::Test => Ok(Task::Run(check(input)?.rust_source(Entry::Tests)?)),
        Action::Fmt | Action::FmtCheck => {
            let formatted = paca::format_source(input)?;
            if formatted.as_bytes() == input {
                return Ok(Task::Nothing);
            }
            if action == Action::FmtCheck {
                let start = input
                    .iter()
                    .zip(formatted.as_bytes())
                    .take_while(|(a, b)| a == b)
                    .count();
                return Err(Diagnostic::new(
                    "S0102",
                    Span { start, end: start },
                    "포맷이 필요합니다. paca fmt로 정리하세요.",
                ));
            }
            Ok(Task::Format(formatted))
        }
    }
}

fn execute(json: &mut bool) -> Result<ExitCode, String> {
    let Some(options) = parse(env::args_os().skip(1), json)? else {
        return Ok(ExitCode::SUCCESS);
    };
    if let Action::New { service } = options.action {
        let file = files::new_project(&options.source, service)
            .map_err(|e| format!("{}: {e}", options.source.display()))?;
        println!("{}", file.display());
        return Ok(ExitCode::SUCCESS);
    }
    let previous = if let Some(path) = &options.previous {
        let filename = path.to_string_lossy();
        let input = read_source(path).map_err(|err| format!("{filename}: {err}"))?;
        match check(&input) {
            Ok(program) if !program.contract().messages.is_empty() => Some(program),
            result => {
                let err = result.err().unwrap_or_else(|| {
                    Diagnostic::new(
                        "E0505",
                        Span::default(),
                        "비교 기준에 message 선언이 필요합니다.",
                    )
                });
                eprintln!("{}", err.render(&filename, &input, *json));
                return Ok(ExitCode::FAILURE);
            }
        }
    } else {
        None
    };
    let path = &options.source;
    let filename = path.to_string_lossy();
    let input = read_source(path).map_err(|err| format!("{filename}: {err}"))?;
    match prepare(options.action, &input, previous.as_ref()) {
        Err(err) => {
            eprintln!("{}", err.render(&filename, &input, *json));
            return Ok(if err.code.starts_with("E09") {
                ExitCode::from(3)
            } else {
                ExitCode::FAILURE
            });
        }
        Ok(Task::Nothing) => {}
        Ok(Task::Format(formatted)) => files::replace_source(path, &input, &formatted)
            .map_err(|err| format!("{filename}: {err}"))?,
        Ok(Task::Inspect(program, components)) => {
            let report = inspect::render(&program, options.target, components, *json)
                .map_err(|e| e.to_string())?;
            std::io::stdout()
                .lock()
                .write_all(report.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        Ok(Task::Schema(schema)) => {
            if let Some(output) = options.output {
                files::publish(path, &output, schema.as_bytes())
                    .map_err(|err| format!("{}: {err}", output.display()))?;
            } else {
                std::io::stdout()
                    .lock()
                    .write_all(schema.as_bytes())
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(Task::Build(source)) => {
            let output = options.output.unwrap_or_else(|| path.with_extension(""));
            native::build(path, &source, &output, options.release, options.target)
                .map_err(|e| format!("{}: {e}", output.display()))?;
        }
        Ok(Task::Run(source)) => {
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
