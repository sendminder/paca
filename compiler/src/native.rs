//! Native build driver. Publish an executable only after the backend succeeds.
use crate::files::{Scratch, verify_destination};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Target {
    Host,
    LinuxMusl,
}

pub const LINUX_MUSL: &str = "x86_64-unknown-linux-musl";

impl Target {
    /// Known Rust triples, without spawning rustc or guessing another ABI.
    pub fn triple(self) -> Option<String> {
        if self == Self::LinuxMusl {
            return Some(LINUX_MUSL.into());
        }
        let arch = env::consts::ARCH;
        if !matches!(arch, "aarch64" | "x86_64") {
            return None;
        }
        let platform = match env::consts::OS {
            "macos" => "apple-darwin",
            "linux" if cfg!(target_env = "musl") => "unknown-linux-musl",
            "linux" if cfg!(target_env = "gnu") => "unknown-linux-gnu",
            "windows" if cfg!(target_env = "msvc") => "pc-windows-msvc",
            _ => return None,
        };
        Some(format!("{arch}-{platform}"))
    }
}

enum Invocation {
    Build(Target),
    Run,
}

fn compile(
    program: &paca::NativeCode,
    dir: &Scratch,
    release: bool,
    invocation: Invocation,
) -> io::Result<PathBuf> {
    let target = match invocation {
        Invocation::Build(target) => target,
        Invocation::Run => Target::Host,
    };
    let source = dir.0.join("program.rs");
    let executable = dir.0.join("program");
    fs::write(&source, &program.source)?;
    let mut compiler = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    let mut remap = dir.0.as_os_str().to_owned();
    remap.push("=/paca/app");
    compiler.arg("--remap-path-prefix").arg(remap);
    if target == Target::LinuxMusl {
        compiler.args(["--target", LINUX_MUSL]);
    }
    // The musl toolchain contains both the CRT and LLD. No host C linker is needed.
    if target == Target::LinuxMusl
        || cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "musl"
        ))
    {
        compiler.arg("-Clinker=rust-lld");
    }
    if release {
        // Ask Apple's linker directly. A standalone rustc can lack the LLVM
        // search path for rust-objcopy and silently keep absolute library paths.
        compiler.arg(if target == Target::Host && cfg!(target_os = "macos") {
            "-Clink-arg=-Wl,-S"
        } else {
            "-Cstrip=debuginfo"
        });
    }
    if program.web {
        let sdk = crate::sdk::resolve(target)?.for_build(target)?;
        #[cfg(unix)]
        if matches!(invocation, Invocation::Run) {
            compiler
                .arg("--cfg")
                .arg("paca_temporary_service")
                .env("PACA_SCRATCH_NAME", dir.0.file_name().unwrap());
        }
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
    target: Target,
) -> io::Result<()> {
    let output = std::path::absolute(output)?;
    verify_destination(input, &output)?;
    let parent = output
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "출력 경로가 필요합니다."))?;
    let dir = Scratch::new(parent)?;
    let exe = compile(program, &dir, release, Invocation::Build(target))?;
    verify_destination(input, &output)?;
    fs::rename(exe, output)
}

pub fn run(program: &paca::NativeCode, release: bool) -> io::Result<ExitStatus> {
    let dir = Scratch::new(&std::path::absolute(env::temp_dir())?)?;
    let exe = compile(program, &dir, release, Invocation::Run)?;
    #[cfg(unix)]
    if program.web {
        // A supervisor must be able to terminate the server by the CLI's PID.
        // On success exec never returns. The temporary service unlinks the
        // remaining executable on startup, before announcing any listener.
        use std::os::unix::process::CommandExt;
        fs::remove_file(dir.0.join("program.rs"))?;
        return Err(Command::new(exe).exec());
    }
    // Keep the directory alive through startup. On macOS removing an
    // executable just after spawn can race the loader.
    Command::new(exe).status()
}
