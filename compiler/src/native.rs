//! Native build driver. Publish an executable only after the backend succeeds.
use paca::Program;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    sync::atomic::{AtomicU64, Ordering},
};

pub struct Scratch(PathBuf);

impl Scratch {
    fn new(parent: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        for _ in 0..128 {
            let path = parent.join(format!(
                ".paca-build-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "임시 빌드 경로를 생성하지 못했습니다.",
        ))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn verify_destination(input: &Path, output: &Path) -> io::Result<()> {
    if output.extension().is_some_and(|ext| ext == "paca") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            ".paca 소스 파일을 덮어쓸 수 없습니다.",
        ));
    }
    let metadata = match fs::symlink_metadata(output) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "출력 경로는 일반 파일이어야 합니다.",
        ));
    }
    #[cfg(unix)]
    let same = {
        let src = fs::metadata(input)?;
        src.ino() == metadata.ino() && src.dev() == metadata.dev()
    };
    #[cfg(not(unix))]
    let same = input.canonicalize()? == output.canonicalize()?;
    if same {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "입력과 출력이 같은 파일입니다.",
        ));
    }
    Ok(())
}

fn compile(program: &Program, dir: &Scratch, release: bool) -> io::Result<PathBuf> {
    let source = dir.0.join("program.rs");
    let executable = dir.0.join("program");
    // Debug-escaped string literals are data, never a format string or raw source.
    let code = format!(
        "#![forbid(unsafe_code)]\nfn main() {{ println!(\"{{}}\", {:?}); }}\n",
        program.output
    );
    fs::write(&source, code)?;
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

pub fn build(input: &Path, program: &Program, output: &Path, release: bool) -> io::Result<()> {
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

pub fn run(program: &Program, release: bool) -> io::Result<ExitStatus> {
    let dir = Scratch::new(&std::path::absolute(env::temp_dir())?)?;
    let exe = compile(program, &dir, release)?;
    Command::new(exe).status()
}
