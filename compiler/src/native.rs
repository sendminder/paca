//! Native build driver. Publish an executable only after the backend succeeds.
use crate::files::{Scratch, verify_destination};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

fn compile(program: &str, dir: &Scratch, release: bool) -> io::Result<PathBuf> {
    let source = dir.0.join("program.rs");
    let executable = dir.0.join("program");
    fs::write(&source, program)?;
    let result = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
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

pub fn build(input: &Path, program: &str, output: &Path, release: bool) -> io::Result<()> {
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

pub fn run(program: &str, release: bool) -> io::Result<ExitStatus> {
    let dir = Scratch::new(&std::path::absolute(env::temp_dir())?)?;
    let exe = compile(program, &dir, release)?;
    Command::new(exe).status()
}
