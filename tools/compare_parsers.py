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
                # Removing delimiters may concatenate names into a different
                # valid identifier. The checker must catch the new name or arity.
                if (example.stem in {"order", "checkout"} and expected == 0
                        and operation.startswith("drop pair")):
                    result = subprocess.run([compiler, "check", filename],
                                            capture_output=True, timeout=10)
                    if result.returncode != 1 or not any(
                            code in result.stderr for code in (b"E0204", b"E0205")):
                        raise SystemExit(f"{example.name}: unexpected result for {operation}")
                count += 1
    print(f"Both parsers agreed on {count} inputs.")


if __name__ == "__main__":
    main()
