"""Build the optional web SDK and collect Cargo's host and target link inputs."""
import argparse
import csv
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory

if __package__:
    from . import sdk_manifest
else:
    import sdk_manifest

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
LINUX = "x86_64-unknown-linux-musl"
MANIFEST = ["--manifest-path", "sdk/web/Cargo.toml"]


def build_environment():
    # Paths from SDK dependencies can otherwise survive in panic locations.
    env = os.environ.copy()
    sep = "\x1f"
    flags = env.get("CARGO_ENCODED_RUSTFLAGS")
    if flags is None:
        flags = sep.join(env.get("RUSTFLAGS", "").split())
    cargo = Path(env.get("CARGO_HOME", Path.home() / ".cargo")).absolute()
    prefixes = [(ROOT, "/paca"), (cargo, "/cargo"), (cargo.resolve(), "/cargo")]
    extra = [f"--remap-path-prefix={path}={name}" for path, name in dict(prefixes).items()]
    env["CARGO_ENCODED_RUSTFLAGS"] = sep.join([*([flags] if flags else []), *extra])
    return env


def inventory():
    """Associate reviewed CSV rows with Cargo identities, including duplicate crate names."""
    packages = sdk_manifest.metadata()
    external = {(p["name"], p["version"]): p for p in packages.values() if p["source"]}
    local = [p for p in packages.values() if not p["source"]]
    if len(local) != 1 or local[0]["name"] != "paca_web" or len(external) + 1 != len(packages):
        raise SystemExit("Unexpected SDK package graph")
    components = {}
    lock = (sdk_manifest.SDK / "Cargo.lock").read_text(encoding="utf-8")
    with (sdk_manifest.SDK / "COMPONENTS.csv").open(encoding="utf-8", newline="") as src:
        reader = csv.reader(src)
        if next(reader, None) != sdk_manifest.HEADER:
            raise SystemExit("Unexpected SDK inventory header")
        for row in reader:
            info = external.pop(tuple(row[:2]), None)
            if (not info or len(row) != 7 or not re.fullmatch("[0-9a-f]{64}", row[5])
                    or row != sdk_manifest.row(info, row[5])):
                raise SystemExit("SDK inventory differs from Cargo metadata")
            # Cargo validates the lockfile. Match its exact v4 package prefix,
            # so older Python installations need no TOML dependency to package the SDK.
            prefix = (f'[[package]]\nname = "{row[0]}"\nversion = "{row[1]}"\n'
                      f'source = "{sdk_manifest.SOURCE}"\nchecksum = "{row[5]}"\n')
            if prefix not in lock:
                raise SystemExit(f"SDK inventory differs from Cargo.lock: {row[0]} {row[1]}")
            components[info["id"]] = row
    if external:
        raise SystemExit("SDK inventory is missing packages")
    return local[0], components


def toolchain():
    version = subprocess.check_output([os.environ.get("RUSTC", "rustc"), "-vV"],
                                      cwd=ROOT, text=True)
    fields = dict(line.split(": ", 1) for line in version.splitlines() if ": " in line)
    return fields["host"], fields["release"]


def write_inventory(package, version, host, rustc, target, components, files):
    # Columns are deliberately unquoted. Reject unsupported metadata rather
    # than pass arbitrary delimiters or terminal controls through to inspect.
    rows = [["paca-web-sdk-v1", version, host, target, rustc, str(len(components))]]
    for identity, component in components.items():
        rows.append([*component[:-1], files.get(identity, "-")])
    if any(not field or not field.isprintable() for row in rows for field in row):
        raise SystemExit("Unsupported SDK metadata")
    data = "".join("\t".join(row) + "\n" for row in rows)
    (package / "SDK.tsv").write_bytes(data.encode("utf-8"))


def main():
    parser = argparse.ArgumentParser(prog="tools/build-web-sdk", description=__doc__,
                                     allow_abbrev=False)
    parser.add_argument("--offline", action="store_true", help="use previously fetched sources")
    parser.add_argument("--target", choices=[LINUX], help="default to the host platform")
    args = parser.parse_args()
    if not args.offline:
        fetch = subprocess.run(["cargo", "fetch", "--locked", *MANIFEST], cwd=ROOT)
        if fetch.returncode:
            raise SystemExit(fetch.returncode)

    sdk, components = inventory()
    host, rustc = toolchain()
    target = args.target or host
    build = TARGET / "web-sdk"
    result = subprocess.run([
        "cargo", "build", "--frozen", "--release", *MANIFEST, "--target", target,
        "--target-dir", build, "--message-format", "json-render-diagnostics",
    ], cwd=ROOT, env=build_environment(), stdout=subprocess.PIPE)
    if result.returncode:
        raise SystemExit(result.returncode)

    dest = TARGET / ("paca-web-sdk-" + args.target if args.target else "paca-web-sdk")
    with TemporaryDirectory(dir=TARGET) as tmp:
        package = Path(tmp) / "sdk"
        deps = package / "deps"
        deps.mkdir(parents=True)
        files = {}
        for raw in result.stdout.splitlines():
            entry = json.loads(raw)
            if entry["reason"] != "compiler-artifact":
                continue
            for filename in entry["filenames"]:
                path = Path(filename)
                identity = entry["package_id"]
                if identity == sdk["id"]:
                    if path.name == "libpaca_web.rlib":
                        shutil.copyfile(path, package / path.name)
                    continue
                # Derive macros run on the host even for a different app target.
                macro = "proc-macro" in entry["target"]["kind"] and path.suffix in {".so", ".dylib", ".dll"}
                library = path.suffix == ".rlib" and build / target in path.parents
                if not (macro or library):
                    continue
                if identity not in components or identity in files or (deps / path.name).exists():
                    raise SystemExit(f"Unexpected SDK artifact: {path.name}")
                files[identity] = path.name
                shutil.copyfile(path, deps / path.name)
        if not (package / "libpaca_web.rlib").is_file() or not any(deps.iterdir()):
            raise SystemExit("Missing SDK artifacts")
        shutil.copyfile(ROOT / "sdk/web/COMPONENTS.csv", package / "COMPONENTS.csv")
        write_inventory(package, sdk["version"], host, rustc, target, components, files)
        previous = Path(tmp) / "previous"
        if dest.exists():
            if dest.is_symlink() or not (dest / "libpaca_web.rlib").is_file():
                raise SystemExit(f"Unexpected SDK path: {dest}")
            dest.rename(previous)
        try:
            package.rename(dest)
        except OSError:
            if previous.exists():
                previous.rename(dest)
            raise
    print(f"Web SDK ready in {dest}")


if __name__ == "__main__":
    main()
