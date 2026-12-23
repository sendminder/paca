//! Native build driver. Publish an executable only after the backend succeeds.
use crate::files::{Scratch, verify_destination};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

fn web_sdk() -> io::Result<PathBuf> {
    let location = if let Some(path) = env::var_os("PACA_WEB_SDK") {
        PathBuf::from(path)
    } else {
        let exe = env::current_exe()?;
        exe.parent()
            .and_then(Path::parent)
            .ok_or_else(|| io::Error::other("Paca SDK 경로를 찾을 수 없습니다."))?
            .join("paca-web-sdk")
    };
    if !location.join("libpaca_web.rlib").is_file() || !location.join("deps").is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "웹 SDK가 필요합니다. 저장소에서 ./tools/build-web-sdk를 먼저 실행하세요.",
        ));
    }
    location.canonicalize()
}

fn compile(program: &paca::NativeCode, dir: &Scratch, release: bool) -> io::Result<PathBuf> {
    let source = dir.0.join("program.rs");
    let executable = dir.0.join("program");
    fs::write(&source, &program.source)?;
    let mut compiler = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    if program.web {
        let sdk = web_sdk()?;
        let mut library = std::ffi::OsString::from("paca_web=");
        library.push(sdk.join("libpaca_web.rlib"));
        let mut deps = std::ffi::OsString::from("dependency=");
        deps.push(sdk.join("deps"));
        compiler.arg("--extern").arg(library).arg("-L").arg(deps);
    }
    let result = compiler
        .args([
            "--edition=2024",
            "--crate-name",
            "paca_app",
            "-C",
            "debuginfo=0",
        ])
        .arg(if release {
            "-Copt-level=3"
        } else {
            "-Copt-level=0"
        })
        .arg(&source)
        .arg("-o")
        .arg(&executable)
        .output()
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("rustc 실행 실패. Rust 설치 및 PATH를 확인하세요. {e}"),
            )
        })?;
    if !result.status.success() {
        let detail = String::from_utf8_lossy(&result.stderr);
        return Err(io::Error::other(format!(
            "네이티브 빌드 실패 ({}) {}",
            result.status,
            detail.lines().next().unwrap_or_default()
        )));
    }
    if !fs::symlink_metadata(&executable)?.is_file() {
        return Err(io::Error::other("실행 파일이 생성되지 않았습니다."));
    }
    Ok(executable)
}

pub fn build(
    input: &Path,
    program: &paca::NativeCode,
    output: &Path,
    release: bool,
) -> io::Result<()> {
    let output = std::path::absolute(output)?;
    verify_destination(input, &output)?;
    let parent = output
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "출력 경로가 필요합니다."))?;
    let dir = Scratch::new(parent)?;
    let exe = compile(program, &dir, release)?;
    verify_destination(input, &output)?;
    fs::rename(exe, output)
}

pub fn run(program: &paca::NativeCode, release: bool) -> io::Result<ExitStatus> {
    let dir = Scratch::new(&std::path::absolute(env::temp_dir())?)?;
    let exe = compile(program, &dir, release)?;
    Command::new(exe).status()
}
