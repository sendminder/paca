"""Regression cases for the proposed syntax, independent of the future compiler."""
import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from tools.check_syntax import ROOT, SyntaxIssue, check, expand_ebnf, predictive_table, tokens


PLAN = ROOT / "docs/DEVELOPMENT_PLAN.md"
DOCUMENTS = (ROOT / "README.md", ROOT / "syntax/README.md", PLAN)


def function(statement):
    return ("func sample() {\n    " + statement + "\n}\n").encode()


class SyntaxTests(unittest.TestCase):
    def reject(self, data, code="E0101"):
        with self.assertRaises(SyntaxIssue) as raised:
            check(data)
        info = raised.exception.details
        self.assertEqual(info["code"], code)
        self.assertTrue(0 <= info["start"] <= info["end"] <= len(data))
        return info

    def test_examples(self):
        files = list((ROOT / "examples").glob("*.paca"))
        self.assertTrue(files)
        for path in files:
            with self.subTest(example=path.name):
                check(path.read_bytes(), style=True)

    def test_documentation(self):
        for filename in DOCUMENTS:
            text = filename.read_text(encoding="utf-8")
            blocks = re.findall(r"^```paca\n(.*?)^```", text, re.S | re.M)
            self.assertTrue(blocks, filename)
            for index, block in enumerate(blocks):
                with self.subTest(document=filename, index=index):
                    check(block.encode(), style=True)

    def test_documentation_links(self):
        for document in (*DOCUMENTS, ROOT / "sdk/web/README.md",
                         ROOT / "docs/STATUS.md", ROOT / "docs/VERIFICATION.md",
                         ROOT / "benchmarks/edits/README.md", ROOT / "benchmarks/http/README.md"):
            text = document.read_text(encoding="utf-8")
            for link in re.findall(r"\]\(([^)]+)\)", text):
                if link.startswith(("https://", "http://", "#")):
                    continue
                with self.subTest(document=document.name, link=link):
                    self.assertTrue((document.parent / link.split("#")[0]).exists())

    def test_manual_matches_examples_and_diagnostic(self):
        manual = PLAN.read_text(encoding="utf-8")
        for name in ["hello", "catalog"]:
            self.assertIn((ROOT / f"examples/{name}.paca").read_text(encoding="utf-8"), manual)
        order = (ROOT / "examples/order.paca").read_text(encoding="utf-8")
        for part in order.strip().split("\n\n"):
            self.assertIn(part, manual)
        bad = re.search(r"^func main\(\) \{ print\(42\) \}$", manual, re.M)[0].encode()
        diagnostic = json.loads(re.search(r"```json\n(.*?)\n```", manual, re.S)[1])
        self.assertEqual(bad[diagnostic["start"]:diagnostic["end"]], b"42")

    def test_parentheses_required(self):
        for code in ["func test { call() }", "func test() { call }",
                     "func test() { if x { call() } }",
                     "func test() { match x { case None { call() } } }"]:
            with self.subTest(code=code):
                self.assertIn("(", self.reject(code.encode())["expectedTokens"])

    def test_required_parentheses_in_reference_examples(self):
        # Keep token boundaries. Deleting both delimiters without spaces can
        # turn print(f(x)) into a syntactically valid call to printf(x).
        for filename in ("hello", "order", "catalog", "checkout"):
            data = (ROOT / f"examples/{filename}.paca").read_bytes()
            opens = []
            for kind, start, end in tokens(data.decode()):
                if kind not in ('"("', '")"'):
                    continue
                with self.subTest(filename=filename, offset=start):
                    self.reject(data[:start] + data[end:])
                    if kind == '"("':
                        opens.append(start)
                    else:
                        left = opens.pop()
                        self.reject(data[:left] + b" " + data[left + 1:start] + b" " + data[end:])

    def test_match_families(self):
        check(function("match (code) { case Status.On { start() }\ncase Status.Off { stop() } }"))
        for pattern in ("None", "Some(name)", "ErrOrderError.InvalidQuantity"):
            with self.subTest(pattern=pattern):
                info = self.reject(function("match (result) { case Ok(_) { go() }\ncase "
                                            + pattern + " { stop() } }"))
                self.assertEqual(info["expectedTokens"], ["Err", "Ok"])

    def test_parentheses_and_multiline(self):
        check(function("if (ready()) { run() } else { wait() }"))
        check(function("match (find(id)) { case Ok(value) { return value } }"))
        check(function("let item = Item(\n id: 1,\n name: title()\n)"))
        check(function("if (\n a and // one line\n (b or c)\n) { run() }"))
        check(function("return (count)"))  # Redundant parentheses are a style decision.
        self.reject(function("if () { run() }"))
        self.reject(function("if (ready() { run() }"))
        self.reject(function("call(1,)"))

    def test_optional_parentheses_style(self):
        for stmt, wrapper in [
            ("if ((ready)) { run() }", "(ready)"),
            ("match ((name)) { case None { run() } }", "(name)"),
            ("return (count)", "(count)"),
            ("let count = (size(items))", "(size(items))"),
            ('return ("파카")', '("파카")'),
        ]:
            with self.subTest(stmt=stmt):
                data = function(stmt)
                check(data)
                with self.assertRaises(SyntaxIssue) as raised:
                    check(data, style=True)
                info = raised.exception.details
                self.assertEqual(info["code"], "S0101")
                self.assertEqual(data[info["start"]:info["end"]].decode(), wrapper)

    def test_preserves_required_grouping(self):
        for stmt in ["return (a and b) or c", "if ((a or b) and c) { run() }",
                     "return not (a == b)", "let ready = (\n a and b\n)",
                     "match (find(id)) { case Ok(item) { return item } }",
                     'print("((hello))")', "return foo(bar(x))"]:
            with self.subTest(stmt=stmt):
                check(function(stmt), style=True)

    def test_mixed_boolean_conditions(self):
        for expr in ["a and b and c", "a or b or c", "a and (b or c)",
                     "(a and b) or c", "not (a == b)", "a < b and b < c"]:
            with self.subTest(expr=expr):
                check(function("return " + expr))
        for left, right in [("and", "or"), ("or", "and")]:
            code = function(f"if (a {left} b {right} c) {{ run() }}")
            info = self.reject(code)
            self.assertEqual(code[info["start"]:info["end"]].decode(), right)
            self.assertIn("괄호", info["message"])
            self.assertSetEqual(set(info["expectedTokens"]), {left, ")"})
        self.reject(function("return a < b < c"))

    def test_lexical_boundaries(self):
        check(function(r'print("파카 🦙 // () { } \" \\ \n \t")'))
        check(function("let format = true\n // if ( \n print(\"//\")"))
        self.reject(b"\xff", "E0001")
        self.reject(function(r'print("bad\z")'), "E0002")
        self.reject(function('print("unfinished)'), "E0002")
        self.reject(b"funcmain() { call() }")
        self.reject(function("call() call()"))
        self.reject(function("call();"))

    def test_syntax_and_types_are_separate(self):
        check(function("print(42)"))
        check(function("let count = checkQuantity(quantity)"))
        check(function("let count = try checkQuantity(quantity)"))
        check(function("return try checkQuantity(quantity)"))
        for stmt in ["return fail Error.Missing", "let count = checkQuantity(quantity)?",
                     "return try value", "return Item(7)", "return getItem(id: 7)"]:
            with self.subTest(stmt=stmt):
                self.reject(function(stmt))

    def test_services(self):
        source = (ROOT / "examples/catalog.paca").read_text(encoding="utf-8")
        rest = re.sub(r"^    grpc .*\n| grpc [A-Z_]+$", "", source, flags=re.M)
        check(rest.encode())
        self.reject(source.replace("tag 1", "= 1").encode())
        self.reject(source.replace("calls getItem", "calls getItem()").encode())

    def test_ambiguous_grammar_is_detected(self):
        for definition in ['file = "a" | "a" "b" ;', 'file = [ "a" ] "a" ;']:
            with self.assertRaisesRegex(ValueError, "ambiguous"):
                predictive_table(expand_ebnf(definition))

    def test_cli_ranges_use_original_utf8_bytes(self):
        prefix = "// 파카 🦙\r\nfunc demo() {\r\n    if ".encode()
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.paca"
            path.write_bytes(prefix + b"ready { run() }\r\n}\r\n")
            result = subprocess.run(
                [sys.executable, "-B", str(ROOT / "tools/check_syntax.py"),
                 "--format", "json", str(path)], capture_output=True, cwd=tmp
            )
            self.assertEqual((result.returncode, result.stdout), (1, b""))
            issue = json.loads(result.stderr)
            self.assertEqual((issue["line"], issue["column"]), (3, 8))
            self.assertEqual((issue["start"], issue["end"]), (len(prefix), len(prefix) + 5))
            self.assertEqual(issue["expectedTokens"], ["("])


if __name__ == "__main__":
    unittest.main()
