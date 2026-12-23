"""Run an alternating, fixed-rate HTTP/1.1 comparison on loopback."""
import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "tools"))
from benchmarks.http.report import CASES, check_sample, summary
from check_web import check_http, check_post, server


def run(cmd):
    env = dict(os.environ, CGO_ENABLED="0", GOPROXY="off", GOTOOLCHAIN="local",
               GOFLAGS="", GOENV="off")
    return subprocess.check_output(cmd, cwd=ROOT, env=env, text=True).strip()


def build(tmp, cli):
    for binary in ["reference", "load"]:
        run(["go", "build", "-trimpath", "-o", tmp / binary, HERE / binary / "main.go"])
    for name in ["catalog", "echo"]:
        run([cli, "build", ROOT / "examples" / f"{name}.paca", "--release", "-o", tmp / name])
    with server(tmp / "reference", ("HTTP",), label="Go") as addr:
        check_http(addr["HTTP"])
        check_post(addr["HTTP"])
    with server(tmp / "catalog") as addr:
        check_http(addr["HTTP"])
    with server(tmp / "echo") as addr:
        check_post(addr["HTTP"])


def usage(pid):
    if platform.system() == "Linux":
        fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        cpu = (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
        return cpu, int(fields[21]) * os.sysconf("SC_PAGE_SIZE") / 1024
    clock, rss = run(["ps", "-p", str(pid), "-o", "time=,rss="]).split()
    cpu = 0.0
    for piece in clock.split(":"):
        cpu = cpu * 60 + float(piece)
    return cpu, int(rss)


def measure(command, pid, seconds):
    with subprocess.Popen(command + ["-sync"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True) as child:
        try:
            if child.stdout.readline().strip() != "ready":
                raise RuntimeError("load generator did not complete warm-up")
            start, _ = usage(pid)
            output, _ = child.communicate("x", timeout=seconds+10)
            end, rss = usage(pid)
        except BaseException:
            if child.poll() is None:
                child.kill()
            raise
        if child.returncode:
            raise RuntimeError(f"load generator exited with {child.returncode}")
    row = json.loads(output)
    row["server_cpu_seconds"] = end - start
    row["server_end_rss_kib"] = rss
    if row["ok"]:
        row["server_cpu_us_per_success"] = (end - start) * 1_000_000 / row["ok"]
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--warmup", type=int, default=2)
    parser.add_argument("--seconds", type=int, default=5)
    parser.add_argument("--workers", type=int, default=16)
    parser.add_argument("--rate", type=int, default=1000)
    parser.add_argument("--large-rate", type=int, default=250)
    args = parser.parse_args()
    if not 1 <= args.repeats <= 100:
        parser.error("repeats must be between 1 and 100")
    if args.output.exists():
        parser.error("choose a new output file")
    cli = args.compiler.resolve(strict=True)
    meta = dict(date=datetime.now(timezone.utc).isoformat(), host=platform.system(),
                arch=platform.machine(), logical_cpus=os.cpu_count(), go=run(["go", "version"]),
                paca=run([cli, "--version"]), rust=run(["rustc", "--version"]),
                revision=run(["git", "rev-parse", "HEAD"]),
                modified_sources=bool(run(["git", "status", "--porcelain", "--", "compiler",
                                           "examples", "sdk/web", "benchmarks/http", "tools"])),
                repeats=args.repeats, warmup_seconds=args.warmup, seconds=args.seconds,
                workers=args.workers, network="loopback", tls=False, compression=False)
    if platform.system() == "Darwin":
        meta.update(cpu=run(["sysctl", "-n", "machdep.cpu.brand_string"]),
                    memory=run(["sysctl", "-n", "hw.memsize"]), os=platform.mac_ver()[0])
    rows = []
    with TemporaryDirectory(prefix="paca http ") as tmp:
        tmp = Path(tmp)
        build(tmp, cli)
        with args.output.open("x", encoding="utf-8") as output:
            print(json.dumps(meta), file=output, flush=True)
            for repeat in range(args.repeats):
                for index, (_, size) in enumerate(CASES):
                    name = "catalog" if size == 0 else "echo"
                    rate = args.large_rate if size == 65536 else args.rate
                    order = ["Paca", "Go"]
                    if (repeat + index) % 2:
                        order.reverse()
                    for language in order:
                        if language == "Go":
                            app = server(tmp / "reference", ("HTTP",), label="Go", with_pid=True)
                        else:
                            app = server(tmp / name, with_pid=True)
                        with app as (addr, pid):
                            port = addr["HTTP"].split(":")[1]
                            row = measure([tmp / "load", "-port", port, "-size", str(size),
                                                  "-rate", str(rate), "-workers", str(args.workers),
                                                  "-warmup", str(args.warmup), "-seconds", str(args.seconds)], pid, args.seconds)
                        row.update(repeat=repeat+1, language=language, size=size, target=rate)
                        print(json.dumps(row, separators=(",", ":")), file=output, flush=True)
                        check_sample(row, args.seconds)
                        del row["latency_us"]
                        rows.append(row)
                        print(f"{repeat+1:2}/{args.repeats} {language:4} {size:5} {row['ok']}/{row['offered']} "
                              f"p99 {row['p99_ms']:.3f} ms", flush=True)
    summary(rows)
    if any(r["errors"] or r["dropped"] for r in rows):
        raise SystemExit("Some scheduled requests failed or were dropped")


if __name__ == "__main__":
    main()
