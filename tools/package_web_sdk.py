"""Build the optional web SDK and collect Cargo's host and target link inputs."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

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

    build = TARGET / "web-sdk"
    extra = ["--target", args.target] if args.target else []
    result = subprocess.run([
        "cargo", "build", "--frozen", "--release", *MANIFEST, *extra,
        "--target-dir", build, "--message-format", "json-render-diagnostics",
    ], cwd=ROOT, env=build_environment(), stdout=subprocess.PIPE)
    if result.returncode:
        raise SystemExit(result.returncode)

    dest = TARGET / ("paca-web-sdk-" + args.target if args.target else "paca-web-sdk")
    with TemporaryDirectory(dir=TARGET) as tmp:
        package = Path(tmp) / "sdk"
        deps = package / "deps"
        deps.mkdir(parents=True)
        for raw in result.stdout.splitlines():
            entry = json.loads(raw)
            if entry["reason"] != "compiler-artifact":
                continue
            for filename in entry["filenames"]:
                path = Path(filename)
                if path.name == "libpaca_web.rlib":
                    shutil.copyfile(path, package / path.name)
                elif "proc-macro" in entry["target"]["kind"] and path.suffix in {".so", ".dylib", ".dll"}:
                    # Derive macros run on the host even when the executable targets Linux.
                    shutil.copyfile(path, deps / path.name)
                elif path.suffix == ".rlib" and (not args.target or build / args.target in path.parents):
                    shutil.copyfile(path, deps / path.name)
        if not (package / "libpaca_web.rlib").is_file() or not any(deps.iterdir()):
            raise SystemExit("Missing SDK artifacts")
        shutil.copyfile(ROOT / "sdk/web/COMPONENTS.csv", package / "COMPONENTS.csv")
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
