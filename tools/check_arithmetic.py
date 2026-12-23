"""Compare checked Paca arithmetic with Python's arbitrary-precision integers."""
import argparse
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory


def expected(op, left, right, low, high):
    if op == "Neg":
        value = -left
    elif op == "Add":
        value = left + right
    elif op == "Sub":
        value = left - right
    elif op == "Mul":
        value = left * right
    elif op in ("Div", "Rem"):
        if right == 0 or (left, right) == (low, -1):
            return "None"
        # Python // rounds down. The Paca quotient truncates towards zero.
        quotient = abs(left) // abs(right)
        if (left < 0) != (right < 0):
            quotient = -quotient
        value = quotient if op == "Div" else left - right * quotient
    else:
        raise ValueError(op)
    return f"Some({value})" if low <= value <= high else "None"


def groups(bits):
    high = (1 << (bits - 1)) - 1
    low = -high - 1
    edge = 1 << (bits // 2)
    values = (low, low + 1, -edge, -7, -1, 0, 1, 3, edge, high - 1, high)
    for op in ("Add", "Sub", "Mul", "Div", "Rem", "Neg"):
        for index, left in enumerate(values):
            checks = []
            for right in ((None,) if op == "Neg" else values):
                args = "n" if right is None else f"n, {right}"
                want = expected(op, left, right, low, high)
                checks.append(f"checked{op}({args}) == {want}")
            name = f"test{op}I{bits}Case{index}"
            source = (f"func {name}() -> bool {{\n    let n: i{bits} = {left}\n"
                      f"    return {' and '.join(checks)}\n}}\n")
            yield source, len(checks)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    compiler = parser.parse_args().compiler.resolve(strict=True)
    cases = [group for bits in (32, 64) for group in groups(bits)]
    count = sum(size for _, size in cases)
    with TemporaryDirectory(prefix="paca math ") as tmp:
        source = Path(tmp) / "arithmetic.paca"
        source.write_text("\n".join(code for code, _ in cases), encoding="utf-8")
        for flags in ([], ["--release"]):
            result = subprocess.run([compiler, "test", source, *flags], cwd=tmp, timeout=90,
                                    text=True, capture_output=True)
            summary = f"{len(cases)} passed, 0 failed\n"
            if result.returncode or result.stderr or not result.stdout.endswith(summary):
                raise SystemExit(f"{result.stdout}\n{result.stderr}\nexpected {summary}")
            mode = "release" if flags else "debug"
            print(f"{mode}: {count} arithmetic cases matched Python.")


if __name__ == "__main__":
    main()
