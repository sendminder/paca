use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "paca test {}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_paca"));
        command.current_dir(&self.0);
        command
    }
    fn write(&self, source: impl AsRef<[u8]>) {
        fs::write(self.0.join("main.paca"), source).unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn check_does_not_build_or_need_a_backend() {
    let p = Project::new();
    p.write(include_bytes!("../../examples/hello.paca"));
    let result = p
        .command()
        .env("PATH", "")
        .args(["check", "main.paca"])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty() && result.stdout.is_empty());
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 1);
}

#[test]
fn diagnostic_streams_and_exit_codes() {
    let p = Project::new();
    p.write("// 파카 🦙\r\nfunc main() { print(42) }\r\n");
    let result = p
        .command()
        .args(["check", "--format", "json", "main.paca"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    let error = String::from_utf8(result.stderr).unwrap();
    assert_eq!(error.lines().count(), 1);
    assert!(error.contains(r#""start":36,"end":38,"expected":"string","actual":"i64""#));
    let result = p.command().args(["check", "main.paca"]).output().unwrap();
    assert!(String::from_utf8_lossy(&result.stderr).starts_with("main.paca:2:21 E0201"));
    for args in [
        &["check", "missing.paca"][..],
        &["check"],
        &["check", "--format", "bad", "main.paca"],
        &["unknown"],
    ] {
        let output = p.command().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty() && !output.stderr.is_empty());
    }
}
