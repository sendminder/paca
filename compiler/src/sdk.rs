//! Read the optional SDK's inventory without running Cargo, rustc or library code.
//! File names and target metadata describe the package. They do not authenticate it.
use crate::native::{LINUX_MUSL, Target};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub struct Component {
    pub name: String,
    pub version: String,
    pub license: String,
    pub build_script: bool,
    pub proc_macro: bool,
    pub checksum: String,
    pub packaged: bool,
}

pub struct Inventory {
    pub version: String,
    pub host: String,
    pub target: String,
    pub rustc: String,
    pub components: Vec<Component>,
}

pub enum Sdk {
    NotRequired,
    Missing,
    Legacy(PathBuf),
    Invalid,
    Incompatible(Inventory),
    Packaged(PathBuf, Inventory),
}

impl Sdk {
    pub fn status(&self) -> &'static str {
        match self {
            Self::NotRequired => "not-required",
            Self::Missing => "missing",
            Self::Legacy(_) => "unrecorded",
            Self::Invalid => "invalid",
            Self::Incompatible(_) => "incompatible",
            Self::Packaged(..) => "packaged",
        }
    }

    pub fn inventory(&self) -> Option<&Inventory> {
        match self {
            Self::Incompatible(info) | Self::Packaged(_, info) => Some(info),
            _ => None,
        }
    }

    pub fn for_build(self, target: Target) -> io::Result<PathBuf> {
        let (kind, problem) = match self {
            Self::Packaged(dir, _) | Self::Legacy(dir) => return dir.canonicalize(),
            Self::Incompatible(_) => (
                io::ErrorKind::InvalidInput,
                "웹 SDK의 호스트 또는 대상이 다릅니다.",
            ),
            Self::Invalid => (
                io::ErrorKind::InvalidData,
                "웹 SDK의 구성품 목록과 파일을 확인하세요.",
            ),
            _ => (io::ErrorKind::NotFound, "웹 SDK가 필요합니다."),
        };
        let option = match target {
            Target::Host => String::new(),
            Target::LinuxMusl => format!(" --target {LINUX_MUSL}"),
        };
        Err(io::Error::new(
            kind,
            format!("{problem} 저장소에서 ./tools/build-web-sdk{option} 명령으로 준비하세요."),
        ))
    }
}

pub fn resolve(target: Target) -> io::Result<Sdk> {
    let location = if let Some(path) = env::var_os("PACA_WEB_SDK") {
        if path.is_empty() {
            return Ok(Sdk::Missing);
        }
        PathBuf::from(path)
    } else {
        let exe = env::current_exe()?;
        exe.parent()
            .and_then(Path::parent)
            .ok_or_else(|| io::Error::other("Paca SDK 경로를 찾을 수 없습니다."))?
            .join(match target {
                Target::Host => "paca-web-sdk".to_owned(),
                Target::LinuxMusl => format!("paca-web-sdk-{LINUX_MUSL}"),
            })
    };
    Ok(describe(location, target))
}

fn describe(location: PathBuf, target: Target) -> Sdk {
    if !location.join("libpaca_web.rlib").is_file() || !location.join("deps").is_dir() {
        return Sdk::Missing;
    }
    const MAX: u64 = 256 * 1024;
    let path = location.join("SDK.tsv");
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Sdk::Legacy(location),
        Ok(meta) if meta.is_file() && meta.len() <= MAX => {}
        _ => return Sdk::Invalid,
    }
    let mut bytes = String::new();
    let result =
        fs::File::open(path).and_then(|file| file.take(MAX + 1).read_to_string(&mut bytes));
    if result.is_err() || bytes.len() > MAX as usize {
        return Sdk::Invalid;
    }
    let Some(info) = parse(&bytes, &location.join("deps")) else {
        return Sdk::Invalid;
    };
    if Target::Host.triple().is_some_and(|host| host != info.host)
        || target.triple().is_some_and(|triple| triple != info.target)
    {
        return Sdk::Incompatible(info);
    }
    Sdk::Packaged(location, info)
}

fn boolean(value: &str) -> Option<bool> {
    match value {
        "True" => Some(true),
        "False" => Some(false),
        _ => None,
    }
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-+".contains(&b))
}

fn parse(data: &str, deps: &Path) -> Option<Inventory> {
    let mut lines = data.lines();
    let ["paca-web-sdk-v1", version, host, target, rustc, count] =
        <[&str; 6]>::try_from(lines.next()?.split('\t').collect::<Vec<_>>()).ok()?
    else {
        return None;
    };
    let count = count.parse::<usize>().ok()?;
    if count == 0 || ![version, host, target, rustc].into_iter().all(identifier) {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut files = BTreeSet::new();
    let mut components = Vec::new();
    for line in lines {
        let [
            name,
            version,
            license,
            build_script,
            proc_macro,
            checksum,
            file,
        ] = <[&str; 7]>::try_from(line.split('\t').collect::<Vec<_>>()).ok()?;
        let proc_macro = boolean(proc_macro)?;
        if !identifier(name)
            || !identifier(version)
            || !seen.insert((name, version))
            || license.is_empty()
            || !license.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
            || checksum.len() != 64
            || !checksum.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return None;
        }
        if file != "-" {
            let suffix = Path::new(file).extension()?.to_str()?;
            if !identifier(file)
                || !files.insert(file)
                || !deps.join(file).is_file()
                || !matches!(
                    (proc_macro, suffix),
                    (false, "rlib") | (true, "so" | "dll" | "dylib")
                )
            {
                return None;
            }
        }
        components.push(Component {
            name: name.into(),
            version: version.into(),
            license: license.into(),
            checksum: checksum.into(),
            build_script: boolean(build_script)?,
            proc_macro,
            packaged: file != "-",
        });
    }
    if components.len() != count || files.is_empty() {
        return None;
    }
    for entry in fs::read_dir(deps).ok()? {
        let name = entry.ok()?.file_name();
        let name = name.to_str()?;
        if matches!(
            Path::new(name).extension().and_then(|s| s.to_str()),
            Some("rlib" | "so" | "dll" | "dylib")
        ) && !files.contains(name)
        {
            return None;
        }
    }
    Some(Inventory {
        version: version.into(),
        host: host.into(),
        target: target.into(),
        rustc: rustc.into(),
        components,
    })
}
