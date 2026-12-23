"""Print the locked web SDK inventory, including host build steps. Requires Python 3.11+."""
import csv
import json
from pathlib import Path
import subprocess
import sys

SDK = Path(__file__).resolve().parents[1] / "sdk/web"
SOURCE = "registry+https://github.com/rust-lang/crates.io-index"
HEADER = ["name", "version", "license", "build_script", "proc_macro", "sha256", "source"]


def metadata():
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--frozen"], cwd=SDK))
    return {p["id"]: p for p in meta["packages"]}


def row(info, checksum):
    name, version = info["name"], info["version"]
    if not info["license"] or info["source"] != SOURCE:
        raise SystemExit(f"review package source or license: {name}")
    targets = {kind for t in info["targets"] for kind in t["kind"]}
    return [name, version, info["license"], str("custom-build" in targets),
            str("proc-macro" in targets), checksum, f"https://crates.io/crates/{name}/{version}"]


def main():
    import tomllib

    lock = tomllib.loads((SDK / "Cargo.lock").read_text(encoding="utf-8"))
    packages = {(p["name"], p["version"]): p for p in metadata().values()}
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(HEADER)
    for entry in lock["package"]:
        if entry.get("source") is None:
            continue
        if entry["source"] != SOURCE:
            raise SystemExit(f"review package source: {entry['name']}")
        writer.writerow(row(packages[entry["name"], entry["version"]], entry["checksum"]))


if __name__ == "__main__":
    main()
