"""Check the Paca syntax draft using only Python's standard library.

This is a grammar check, not a compiler. It never runs the input program.
"""
import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TOKENS = {"NAME", "TYPE", "STRING", "INT", "NL"}
EOF = "EOF"


def expand_ebnf(source):
    """Expand alternate, grouped, optional and repeated expressions to BNF."""
    words = iter(re.findall(r'"[^"\n]+"|\w+|\S', source))
    rules = {}
    close = {"(": ")", "[": "]", "{": "}"}

    def group(name, end):
        if name in rules:
            raise ValueError(f"duplicate production {name}")
        alternatives = rules[name] = [[]]
        for word in words:
            if word == end:
                return
            if word == "|":
                alternatives.append([])
            elif word in close:
                nested = f"#{len(rules)}"
                group(nested, close[word])
                if word == "{":
                    for option in rules[nested]:
                        option.append(nested)
                if word != "(":
                    rules[nested].append([])
                alternatives[-1].append(nested)
            elif word.startswith('"') or word.isidentifier():
                alternatives[-1].append(word)
            else:
                raise ValueError(f"invalid grammar symbol {word} in {name}")
        raise ValueError(f"missing {end} for {name}")

    for name in words:
        if next(words, None) != "=":
            raise ValueError(f"expected = after {name}")
        group(name, ";")
    return rules


def predictive_table(rules):
    """Reject grammar choices that cannot be resolved by one token of lookahead."""
    terminals = TOKENS | {symbol for alternatives in rules.values()
                          for rhs in alternatives for symbol in rhs if symbol.startswith('"')}
    first = {s: {s} for s in terminals | {EOF}}
    first.update({name: set() for name in rules})
    follow = {name: set() for name in rules}
    follow["file"].add(EOF)

    def starters(sequence, when_empty):
        choices = set()
        for symbol in sequence:
            choices.update(first[symbol] - {None})
            if None not in first[symbol]:
                return choices
        return choices | when_empty

    def size():
        return sum(map(len, first.values())) + sum(map(len, follow.values()))

    while True:
        before = size()
        for name, alternatives in rules.items():
            for rhs in alternatives:
                first[name].update(starters(rhs, {None}))
                for index, symbol in enumerate(rhs):
                    if symbol in rules:
                        follow[symbol].update(starters(rhs[index + 1:], follow[name]))
        if size() == before:
            break

    table = {}
    for name, alternatives in rules.items():
        row = table[name] = {}
        for rhs in alternatives:
            for token in starters(rhs, follow[name]):
                if token in row:
                    raise ValueError(f"ambiguous grammar at {name} with {token}")
                row[token] = rhs
        if not row:
            raise ValueError(f"no valid input for {name}")
    return table, {s[1:-1] for s in terminals if s.startswith('"')}, first


GRAMMAR = (ROOT / "syntax/paca.ebnf").read_text(encoding="utf-8")
TABLE, LITERALS, FIRST = predictive_table(expand_ebnf(GRAMMAR))
SYMBOLS = "|".join(re.escape(s) for s in sorted(LITERALS, key=lambda s: (-len(s), s))
                   if not s.isidentifier())
LEX = re.compile(
    r'(?P<skip>[ \t]+|//[^\r\n]*)|(?P<NL>\r\n|\n)'
    r'|(?P<STRING>"(?:[^"\\\x00-\x1f\x7f-\x9f]|\\["\\nrt])*")'
    r'|(?P<INT>[0-9]+)|(?P<word>[a-zA-Z_][a-zA-Z_0-9]*)'
    rf'|(?P<symbol>{SYMBOLS})|(?P<bad>[\s\S])'
)


class SyntaxIssue(Exception):
    def __init__(self, code, start, end, message, expected=()):
        super().__init__(message)
        self.details = dict(schema=1, severity="error", code=code, start=start,
                            end=end, message=message, expectedTokens=sorted(expected))


def tokens(source):
    """Keep source byte positions across UTF-8, comments and CRLF."""
    offset = depth = 0
    previous = pending = None
    for match in LEX.finditer(source):
        text, kind = match.group(), match.lastgroup
        start = offset
        offset += len(text.encode("utf-8"))
        if kind == "skip":
            continue
        if kind == "NL":
            if not depth and previous not in (None, "{") and not pending:
                pending = ("NL", start, offset)
            continue
        if pending and text != "}":
            yield pending
        pending = None
        previous = text
        if text in LITERALS:
            kind = f'"{text}"'
        elif kind == "word":
            if re.fullmatch(r"[a-z][a-zA-Z0-9]*", text):
                kind = "NAME"
            elif re.fullmatch(r"[A-Z][a-zA-Z0-9_]*", text):
                kind = "TYPE"
            else:
                raise SyntaxIssue("E0101", start, offset, "이름의 첫 글자와 밑줄 위치를 확인하세요.")
        elif kind == "bad":
            if text == '"':
                raise SyntaxIssue("E0002", start, offset, "문자열의 끝과 이스케이프를 확인하세요.")
            raise SyntaxIssue("E0101", start, offset, f"사용할 수 없는 문자 {text!r}")
        if text == "(":
            depth += 1
        elif text == ")":
            depth = max(0, depth - 1)
        yield kind, start, offset
    yield EOF, offset, offset


def label(symbol):
    return symbol.strip('"')


def expected_tokens(symbol, stack):
    """Use this call site's suffix instead of the union of all FOLLOW sets."""
    choices = set()
    for item in (symbol, *reversed(stack)):
        choices.update(label(t) for t in FIRST[item] if t is not None)
        if None not in FIRST[item]:
            break
    return sorted(choices)


def explain(previous, actual, choices):
    if previous == "case" and choices == ["Err", "Ok"]:
        return "이 match에서는 case Ok(value) 또는 case Err(ErrorType.Variant)로 분기하세요."
    if previous == "case" and choices == ["None", "Some"]:
        return "이 match에서는 case Some(value) 또는 case None으로 분기하세요."
    if previous in ("if", "match") and choices == ["("]:
        target = "조건" if previous == "if" else "분기할 값"
        return f"{previous} 뒤의 {target}을 소괄호로 감싸세요."
    if previous == "," and actual == ")":
        return "마지막 인자 뒤의 쉼표를 지우세요."
    if previous == "return" and actual == "fail":
        return "실패로 끝낼 때는 return을 빼고 fail만 쓰세요."
    if actual in ("and", "or") and ("or" if actual == "and" else "and") in choices:
        return "and와 or가 섞인 식은 먼저 판단할 조건을 괄호로 묶으세요."
    if actual in ("{", "}", EOF) and ")" in choices:
        return "닫는 소괄호 ')'가 필요합니다."
    if len(choices) == 1:
        return f"이 위치에 '{choices[0]}' 토큰이 필요합니다."
    return "이 위치에 올 수 있는 토큰은 " + ", ".join(repr(x) for x in choices) + "입니다."


def check_parentheses(source, data):
    """Report only full, redundant wrappers after the syntax has been checked."""
    stream = list(tokens(source))
    opens = []
    for index, (kind, _, end) in enumerate(stream):
        if kind == '"("':
            opens.append(index)
        if kind != '")"':
            continue
        opening = opens.pop()
        start = stream[opening][1]
        before = stream[opening - 1][0]
        after = stream[index + 1][0]
        doubled = before == '"("' and after == '")"'
        whole_value = before in ('"return"', '"="') and after in ("NL", '"}"')
        # A multiline initializer needs its outer parentheses to continue the line.
        if doubled or (whole_value and data.find(b"\n", start, end) < 0):
            raise SyntaxIssue("S0101", start, end, "표시한 식 양끝의 소괄호 한 쌍을 생략할 수 있습니다.")


def check(data, *, style=False):
    try:
        source = data.decode("utf-8")
    except UnicodeDecodeError as error:
        raise SyntaxIssue("E0001", error.start, error.end, "UTF-8 파일이 필요합니다.") from error
    stack = [EOF, "file"]
    previous = None
    for actual, start, end in tokens(source):
        while True:
            symbol = stack.pop()
            if symbol == actual:
                previous = label(actual)
                break
            row = TABLE.get(symbol)
            if row is not None and actual in row:
                stack.extend(reversed(row[actual]))
                continue
            choices = expected_tokens(symbol, stack)
            message = explain(previous, label(actual), choices)
            raise SyntaxIssue("E0101", start, end, message, choices)
    if style:
        check_parentheses(source, data)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("files", nargs="+", type=Path)
    cli.add_argument("--format", choices=("text", "json"), default="text")
    cli.add_argument("--style", action="store_true", help="불필요하게 겹친 소괄호도 검사합니다.")
    args = cli.parse_args()
    status = 0
    for path in args.files:
        try:
            data = path.read_bytes()
            check(data, style=args.style)
        except (SyntaxIssue, OSError) as error:
            if isinstance(error, SyntaxIssue):
                details = error.details
                prefix = data[:details["start"]].decode("utf-8")
                details.update(line=prefix.count("\n") + 1, column=len(prefix.rsplit("\n", 1)[-1]) + 1)
                status = max(status, 1)
            else:
                details = dict(schema=1, severity="error", code="IO", message=str(error))
                status = 2
            if args.format == "json":
                print(json.dumps(dict(path=str(path), **details), ensure_ascii=False), file=sys.stderr)
            else:
                span = f":{details['line']}:{details['column']}" if "line" in details else ""
                print(f"{path}{span} {details['code']} {details['message']}", file=sys.stderr)
    return status


if __name__ == "__main__":
    sys.exit(main())
