"""Prepare and grade the public Paca editing exercises. Run only trusted answers."""
import argparse
from difflib import SequenceMatcher
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
from tempfile import TemporaryDirectory

if __package__:
    from .tasks import PROMPTS, cases, fixture, replace_once
else:
    from tasks import PROMPTS, cases, fixture, replace_once

ROOT = Path(__file__).resolve().parents[2]


def prepare(dest):
    dest.mkdir()
    for name, prompt in PROMPTS.items():
        folder = dest / name
        folder.mkdir()
        (folder / "TASK.md").write_text(prompt, encoding="utf-8")
        (folder / "answer.paca").write_text(fixture(name)[0], encoding="utf-8")


def changes(before, after):
    diff = SequenceMatcher(None, before.splitlines(), after.splitlines())
    added = removed = 0
    for kind, i, j, x, y in diff.get_opcodes():
        if kind != "equal":
            added += y - x
            removed += j - i
    return {"added": added, "removed": removed}


def invoke(compiler, work, *args):
    env = dict(os.environ, PACA_WEB_SDK="", TMPDIR=str(work))
    with subprocess.Popen([compiler, *args, "--format", "json"], cwd=ROOT, env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          stdin=subprocess.DEVNULL, start_new_session=True) as process:
        try:
            stdout, stderr = process.communicate(timeout=60)
        except subprocess.TimeoutExpired:
            if os.name == "posix":
                os.killpg(process.pid, signal.SIGKILL)
            else:
                process.kill()
            process.communicate()
            raise
        if process.returncode not in (0, 1):
            raise RuntimeError(f"Paca returned {process.returncode} for {args[0]}: "
                               f"{stderr[:1024].decode(errors='replace')}")
        return process.returncode, stdout, stderr


def grade(compiler, name, answer, release=False):
    starter, reference = fixture(name)
    checks = cases(name)
    report = {"schema": 1, "task": name, "profile": "release" if release else "debug",
              "lines": changes(starter.encode(), answer), "cases": len(checks)}
    with TemporaryDirectory(prefix="paca edit ") as tmp:
        work = Path(tmp).resolve()
        source, expected = work / "answer.paca", work / "reference.paca"
        source.write_bytes(answer)
        expected.write_text(reference, encoding="utf-8")

        def run(*args):
            return invoke(compiler, work, *args)

        def output(*args):
            code, data, err = run(*args)
            if code or err:
                raise RuntimeError(f"Unexpected {args[0]} failure: {err!r}")
            return data

        for stage, flags in (("syntax", ["--syntax-only"]), ("check", [])):
            code, _, err = run("check", source, *flags)
            if code:
                diagnostic = json.loads(err)
                detail = {k: diagnostic[k] for k in ("code", "start", "end", "message")}
                return dict(report, result=stage, diagnostic=detail)
        report["formatted"] = run("fmt", "--check", source)[0] == 0
        baseline, actual = (json.loads(output("inspect", f)) for f in (expected, source))
        report["compiler"] = actual["compiler"]
        for report_data in (baseline, actual):
            report_data["functions"].sort()
        fields = ("kind", "package", "endpoints", "functions")
        for key in fields:
            if actual.get(key) != baseline.get(key):
                return dict(report, result="contract", mismatch=key)
        if name == "catalog":
            for kind in ("proto", "openapi"):
                if output("schema", kind, expected) != output("schema", kind, source):
                    return dict(report, result="contract", mismatch=kind)

        # A separate temporary copy keeps answer files and public example tests intact.
        suite = work / "suite.paca"
        suite.write_bytes(answer + b"\n\n" + "\n".join(checks.values()).encode("utf-8"))
        code, data, err = run("test", suite, *(["--release"] if release else []))
        if err:
            try:
                diagnostic = json.loads(err)
            except (json.JSONDecodeError, UnicodeError):
                return dict(report, result="tests", mismatch="test process terminated")
            return dict(report, result="tests", diagnostic={"code": diagnostic["code"]})
        lines = data.decode("utf-8").splitlines()
        failed = [test for test in checks if lines.count("ok " + test) != 1]
        report["passed"] = len(checks) - len(failed)
        if code or failed:
            return dict(report, result="tests", failed=failed)
        return dict(report, result="pass")


def variants(name):
    starter, reference = fixture(name)
    yield "reference", reference, "pass"
    yield "unchanged", starter, {"order": "tests", "checkout": "syntax", "catalog": "contract"}[name]
    if name == "order":
        yield "exclusive limit", replace_once(reference, "quantity > 10", "quantity >= 10"), "tests"
        yield "equal stock", replace_once(reference, "count > stock", "count >= stock"), "tests"
        yield "missing try", replace_once(reference, "try checkQuantity", "checkQuantity"), "check"
    elif name == "checkout":
        yield "wrong group", replace_once(reference, "inStock and (pickup or hasAddress)",
                                          "(inStock and pickup) or hasAddress"), "tests"
        yield "unknown name", replace_once(reference, "inStock and", "available and"), "check"
    else:
        yield "retag", replace_once(reference, "name: string tag 2", "name: string tag 3"), "contract"
        yield "RPC rename", replace_once(reference, "grpc GetItem ", "grpc Lookup "), "contract"
        yield "wrong item", replace_once(reference, "request.id != 7", "request.id != 8"), "tests"


def verify(compiler, release):
    rejected = passed = 0
    for name in PROMPTS:
        for variant, source, expected in variants(name):
            report = grade(compiler, name, source.encode(), release)
            if report["result"] != expected:
                raise RuntimeError(f"{name} {variant} expected {expected}, got {report}")
            if expected == "pass":
                if not report["formatted"] or report["passed"] != report["cases"]:
                    raise RuntimeError(f"invalid reference: {report}")
                passed += report["passed"]
                print(json.dumps(report, ensure_ascii=False))
            else:
                rejected += 1
    print(f"Reference cases passed: {passed}. Incorrect answers rejected: {rejected}.", file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    modes.add_parser("prepare").add_argument("directory", type=Path)
    for mode in ("grade", "verify"):
        sub = modes.add_parser(mode)
        sub.add_argument("compiler", type=Path)
        sub.add_argument("--release", action="store_true")
        if mode == "grade":
            sub.add_argument("task", choices=tuple(PROMPTS))
            sub.add_argument("source", type=Path)
    args = parser.parse_args()
    if args.mode == "prepare":
        prepare(args.directory)
        return 0
    compiler = args.compiler.resolve(strict=True)
    if args.mode == "verify":
        verify(compiler, args.release)
        return 0
    with args.source.open("rb") as src:
        answer = src.read(1024 * 1024 + 1)
    if len(answer) > 1024 * 1024:
        raise ValueError("Answer exceeds the compiler's 1 MiB input limit.")
    report = grade(compiler, args.task, answer, args.release)
    print(json.dumps(report, ensure_ascii=False))
    return int(report["result"] != "pass")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, RuntimeError, ValueError, subprocess.TimeoutExpired) as error:
        print(error, file=sys.stderr)
        sys.exit(2)
