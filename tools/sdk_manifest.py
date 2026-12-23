"""Print the locked web SDK inventory, including host build steps. Requires Python 3.11+."""
import csv
import json
from pathlib import Path
import subprocess
import sys
import tomllib

SDK = Path(__file__).resolve().parents[1] / "sdk/web"


def main():
    lock = tomllib.loads((SDK / "Cargo.lock").read_text(encoding="utf-8"))
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--frozen"], cwd=SDK))
    packages = {(p["name"], p["version"]): p for p in meta["packages"]}
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["name", "version", "license", "build_script", "proc_macro", "sha256", "source"])
    for entry in lock["package"]:
        if entry.get("source") is None:
            continue
        name, version = entry["name"], entry["version"]
        info = packages[name, version]
        if not info["license"] or entry["source"] != "registry+https://github.com/rust-lang/crates.io-index":
            raise SystemExit(f"review package source or license: {name}")
        targets = {kind for t in info["targets"] for kind in t["kind"]}
        writer.writerow([name, version, info["license"], "custom-build" in targets,
                         "proc-macro" in targets, entry["checksum"],
                         f"https://crates.io/crates/{name}/{version}"])


if __name__ == "__main__":
    main()
