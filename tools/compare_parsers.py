"""Compare the Rust parser to the independent EBNF recognizer on edited examples."""
import argparse
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from check_syntax import ROOT, SyntaxIssue, check, tokens


def inputs(source):
    yield "original", source
    yield "CRLF", source.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
    stack = []
    for kind, start, end in tokens(source.decode("utf-8")):
        if start == end:
            continue
        yield f"delete {kind} at {start}", source[:start] + source[end:]
        if kind == '"("':
            stack.append(start)
        elif kind == '")"':
            left = stack.pop()
            yield f"drop pair at {left}", source[:left] + source[left+1:start] + source[end:]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path, help="path to the compiled paca binary")
    compiler = parser.parse_args().compiler.resolve(strict=True)
    count = 0
    with TemporaryDirectory() as tmp:
        filename = Path(tmp) / "input.paca"
        for example in sorted((ROOT / "examples").glob("*.paca")):
            for operation, data in inputs(example.read_bytes()):
                try:
                    check(data)
                    expected = 0
                except SyntaxIssue:
                    expected = 1
                filename.write_bytes(data)
                result = subprocess.run([compiler, "check", "--syntax-only", filename],
                                        capture_output=True, timeout=10)
                if result.returncode != expected:
                    raise SystemExit(
                        f"{example.name}: {operation}, expected {expected}, got "
                        f"{result.returncode}\n{result.stderr.decode(errors='replace')}")
                count += 1
    print(f"Both parsers agreed on {count} inputs.")


if __name__ == "__main__":
    main()
