//! Write through a private temporary directory on the destination filesystem.
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::{
    fs, io,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(parent: &Path) -> io::Result<Self> {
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

pub fn verify_destination(input: &Path, output: &Path) -> io::Result<()> {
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
    if metadata.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "읽기 전용 출력 파일을 덮어쓸 수 없습니다.",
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

pub fn read_source(path: &Path) -> io::Result<Vec<u8>> {
    if !path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "일반 파일이 필요합니다.",
        ));
    }
    let file = fs::File::open(path)?;
    let mut input = Vec::new();
    file.take((paca::MAX_SOURCE_BYTES + 1) as u64)
        .read_to_end(&mut input)?;
    Ok(input)
}

pub fn replace_source(path: &Path, original: &[u8], formatted: &str) -> io::Result<()> {
    let absolute = std::path::absolute(path)?;
    let parent = absolute
        .parent()
        .ok_or_else(|| io::Error::other("파일 경로가 필요합니다."))?;
    let metadata = fs::symlink_metadata(&absolute)?;
    if !metadata.is_file() || metadata.permissions().readonly() {
        return Err(io::Error::other("쓰기 가능한 일반 파일이 필요합니다."));
    }
    #[cfg(unix)]
    if metadata.nlink() != 1 {
        return Err(io::Error::other(
            "하드 링크가 있는 파일은 덮어쓰지 않습니다.",
        ));
    }
    let scratch = Scratch::new(parent)?;
    let tmp = scratch.0.join("formatted.paca");
    fs::write(&tmp, formatted)?;
    fs::set_permissions(&tmp, metadata.permissions())?;
    let current = fs::symlink_metadata(&absolute)?;
    if !current.is_file() || read_source(&absolute)? != original {
        return Err(io::Error::other("검사 중에 원본이 변경되었습니다."));
    }
    #[cfg(unix)]
    if current.ino() != metadata.ino()
        || current.dev() != metadata.dev()
        || current.nlink() != 1
        || current.mode() != metadata.mode()
    {
        return Err(io::Error::other(
            "검사 중에 원본 파일 정보가 변경되었습니다.",
        ));
    }
    fs::rename(tmp, absolute)
}

pub fn publish(input: &Path, output: &Path, data: &[u8]) -> io::Result<()> {
    let output = std::path::absolute(output)?;
    verify_destination(input, &output)?;
    let parent = output
        .parent()
        .ok_or_else(|| io::Error::other("출력 경로가 필요합니다."))?;
    let dir = Scratch::new(parent)?;
    let tmp = dir.0.join("output");
    fs::write(&tmp, data)?;
    verify_destination(input, &output)?;
    fs::rename(tmp, output)
}

/// Create a starter without replacing an existing file, directory or symbolic link.
pub fn new_project(path: &Path, service: bool) -> io::Result<PathBuf> {
    let source = if service {
        include_str!("../templates/service.paca")
    } else {
        include_str!("../templates/main.paca")
    };
    let file = path.extension().is_some_and(|ext| ext == "paca");
    let output = if file {
        path.to_owned()
    } else {
        path.join("main.paca")
    };
    let parent = std::path::absolute(path)?
        .parent()
        .ok_or_else(|| io::Error::other("새 프로젝트 경로가 필요합니다."))?
        .to_owned();
    let dir = Scratch::new(&parent)?;
    let staged = dir.0.join("new.paca");
    fs::write(&staged, source)?;
    if !file {
        fs::create_dir(path)?;
    }
    // Linking the completed file is atomic and, unlike rename, fails if the target exists.
    if let Err(err) = fs::hard_link(staged, &output) {
        if !file {
            let _ = fs::remove_dir(path);
        }
        return Err(err);
    }
    Ok(output)
}
