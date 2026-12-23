"""Build with an empty Cargo home and OS-enforced network isolation.

The web SDK is prepared once before the test. Only its packaged link inputs
are available to the app build. A loopback HTTP smoke test follows the build.
"""
import argparse
import csv
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

from check_web import check_http, server

ROOT = Path(__file__).resolve().parents[1]


def tool(name):
    env = os.environ.copy()
    local = ROOT / ".paca-dev"
    if (local / "cargo/bin/rustup").exists():
        env.update(RUSTUP_HOME=str(local / "rustup"), CARGO_HOME=str(local / "cargo"),
                   PATH=str(local / "cargo/bin") + os.pathsep + env["PATH"])
    if shutil.which("rustup", path=env["PATH"]):
        result = subprocess.check_output(["rustup", "which", name], cwd=ROOT, env=env, text=True)
        return Path(result.strip()).resolve(strict=True)
    return Path(shutil.which(name, path=env["PATH"])).resolve(strict=True)


def guard(*, network, hidden):
    if platform.system() == "Darwin":
        rules = ["(version 1)", "(allow default)"]
        if not network:
            rules.append("(deny network*)")
        for path in hidden:
            rules.append(f"(deny file-read* (subpath {json.dumps(str(path), ensure_ascii=False)}))")
        return ["/usr/bin/sandbox-exec", "-p", "".join(rules)]
    if platform.system() == "Linux" and shutil.which("unshare"):
        return [] if network else ["unshare", "--user", "--map-root-user", "--net", "--"]
    raise RuntimeError("No supported OS network guard. No offline result was recorded.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--web", action="store_true", help="include an already packaged web SDK")
    args = parser.parse_args()
    cargo, rustc = tool("cargo"), tool("rustc")
    with TemporaryDirectory(prefix="paca offline ") as tmp:
        work = Path(tmp).resolve()
        for path in ["Cargo.toml", "Cargo.lock"]:
            shutil.copyfile(ROOT / path, work / path)
        shutil.copytree(ROOT / "compiler", work / "compiler")
        shutil.copytree(ROOT / "examples", work / "examples")
        cache = work / "empty cargo home"
        cache.mkdir()
        sdk = work / "web sdk"
        if args.web:
            shutil.copytree(ROOT / "target/paca-web-sdk", sdk)
        paths = os.pathsep.join([str(rustc.parent), "/usr/bin", "/bin"])
        env = dict(HOME=str(work), PATH=paths, TMPDIR=str(work), RUSTC=str(rustc),
                   CARGO_HOME=str(cache), CARGO_NET_OFFLINE="true", PACA_WEB_SDK=str(sdk))
        blocked = guard(network=False, hidden=[ROOT / ".paca-dev/cargo", ROOT / "target"])
        # Confirm that the isolation policy is actually active before making any claim.
        probe = """
import socket,sys
with socket.socket() as sock:
    try: sock.bind(('127.0.0.1',0))
    except OSError: sys.exit(0)
    sys.exit(1)
"""
        def run(*cmd):
            subprocess.run([*blocked, *cmd], cwd=work, env=env, check=True)
        run(sys.executable, "-I", "-B", "-c", probe)
        # rustup normally supplies LLVM's library directory for rust-objcopy.
        # Pass it inside the sandbox because macOS filters DYLD_* on entry.
        rust_env = []
        if platform.system() == "Darwin":
            rust_env = ["/usr/bin/env", f"DYLD_LIBRARY_PATH={rustc.parent.parent / 'lib'}"]
        run(*rust_env, cargo, "build", "--release", "--frozen")
        compiler = work / "target/release/paca"
        def inspect(name):
            data = subprocess.check_output(
                [*blocked, compiler, "inspect", f"examples/{name}.paca", "--components", "--format", "json"],
                env=dict(env, PATH="", RUSTC="unavailable"), cwd=work, timeout=10)
            if os.fsencode(work) in data:
                raise RuntimeError("Inspection includes the local path")
            report = json.loads(data)
            if report["appPackages"] or report["schema"] != 1 or report["permissions"]["enforced"]:
                raise RuntimeError("Unexpected inspection scope")
            return report["webSdk"]

        if inspect("hello") != {"status": "not-required"}:
            raise RuntimeError("Program should not need a web SDK")
        web = inspect("catalog")
        if args.web:
            with (sdk / "COMPONENTS.csv").open(encoding="utf-8", newline="") as src:
                expected = list(csv.DictReader(src))
            recorded = web["components"]
            if (web["status"] != "packaged" or len(expected) != web["lockedPackages"]
                    or len(recorded) != len(expected)):
                raise RuntimeError("SDK package count mismatch")
            for row, item in zip(expected, recorded):
                if any(row[k] != item[k] for k in ("name", "version", "license", "source")) or (
                        row["sha256"], row["build_script"], row["proc_macro"]) != (
                            item["sourceSha256"], str(item["buildScript"]), str(item["procMacro"])):
                    raise RuntimeError(f"SDK inventory mismatch for {row['name']}")
            files = list((sdk / "deps").iterdir())
            for role, count, number in (
                ("target-library", "targetLibraries", sum(p.suffix == ".rlib" for p in files)),
                ("host-macro", "hostMacros", sum(p.suffix in (".so", ".dylib", ".dll") for p in files)),
            ):
                if sum(c["role"] == role for c in recorded) != number or web[count] != number:
                    raise RuntimeError(f"SDK {role} count mismatch")
        elif web != {"status": "missing"}:
            raise RuntimeError("Missing web SDK should be visible to inspect")
        print("Offline inspection OK")
        run(compiler, "check", "examples/hello.paca")
        run(compiler, "build", "examples/hello.paca", "--release", "-o", "hello")
        run(compiler, "test", "examples/checkout.paca")
        if args.web:
            run(compiler, "build", "examples/catalog.paca", "--release", "-o", "catalog")
        if (cache / "registry/src").exists() or (cache / "git/checkouts").exists():
            raise RuntimeError("Cargo populated a package source cache")
        hidden = [ROOT, work / "target", rustc.parent.parent, sdk, cache]
        for binary in (["hello", "catalog"] if args.web else ["hello"]):
            data = (work / binary).read_bytes()
            for path in [work, *hidden]:
                if os.fsencode(path) in data:
                    raise RuntimeError(f"release {binary} includes local build path {path}")
        print("Release build paths absent")
        runtime = guard(network=False, hidden=hidden)
        output = subprocess.check_output([*runtime, work / "hello"], env={}, cwd=work)
        if output != b"Hello, Paca!\n":
            raise RuntimeError(f"unexpected output: {output!r}")
        print(f"Isolated {platform.system()} {platform.machine()} build OK")
        if args.web:
            with server(work / "catalog", prefix=guard(network=True, hidden=hidden)) as addresses:
                check_http(addresses["HTTP"])
            print("Packaged server OK")


if __name__ == "__main__":
    main()
