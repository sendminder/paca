"""Collect exactly the link inputs reported by Cargo, without relying on its layout."""
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"


def main():
    result = subprocess.run([
        "cargo", "build", "--frozen", "--release", "--manifest-path", "sdk/web/Cargo.toml",
        "--target-dir", TARGET / "web-sdk", "--message-format", "json-render-diagnostics",
    ], cwd=ROOT, stdout=subprocess.PIPE)
    if result.returncode:
        raise SystemExit(result.returncode)

    dest = TARGET / "paca-web-sdk"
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
                elif path.suffix in {".rlib", ".so", ".dylib", ".dll"}:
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
