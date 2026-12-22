use paca::{MAX_SOURCE_BYTES, check, diagnostic::quote};
use std::{
    env,
    ffi::OsString,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::ExitCode,
};

const HELP: &str = "Paca — native language prototype

Usage:
  paca check <file.paca> [--format text|json]
  paca --version";

fn read_source(path: &Path) -> io::Result<Vec<u8>> {
    if !path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "일반 파일이 필요합니다.",
        ));
    }
    let file = File::open(path)?;
    let mut input = Vec::new();
    file.take((MAX_SOURCE_BYTES + 1) as u64)
        .read_to_end(&mut input)?;
    Ok(input)
}

fn run(args: Vec<OsString>, json: &mut bool) -> Result<ExitCode, String> {
    let mut items = args.into_iter();
    let command = items.next().ok_or(HELP)?;
    if command == "--help" || command == "-h" {
        println!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    if command == "--version" || command == "-V" {
        println!("paca {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    if command != "check" {
        return Err(HELP.to_owned());
    }
    let mut path = None;
    while let Some(arg) = items.next() {
        if arg == "--format" {
            let format = items.next().ok_or("--format requires text or json")?;
            if format != "text" && format != "json" {
                return Err("--format requires text or json".into());
            }
            *json = format == "json";
        } else if arg.to_string_lossy().starts_with('-') || path.is_some() {
            return Err(HELP.to_owned());
        } else {
            path = Some(PathBuf::from(arg));
        }
    }
    let path = path.ok_or(HELP)?;
    let filename = path.to_string_lossy();
    let input = read_source(&path).map_err(|err| format!("{filename}: {err}"))?;
    if let Err(err) = check(&input) {
        eprintln!("{}", err.render(&filename, &input, *json));
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let mut json = false;
    match run(env::args_os().skip(1).collect(), &mut json) {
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
