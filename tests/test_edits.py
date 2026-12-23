"""Exercise prompt preparation without installing a compiler or web SDK."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from benchmarks.edits.grade import changes, prepare, variants
from benchmarks.edits.tasks import PROMPTS, cases, fixture
from tools.check_syntax import SyntaxIssue, check


class EditingTasks(unittest.TestCase):
    def test_starters_do_not_include_grader_tests_or_overwrite_answers(self):
        with TemporaryDirectory() as tmp:
            dest = Path(tmp) / "edits"
            prepare(dest)
            for name in PROMPTS:
                self.assertEqual({p.name for p in (dest / name).iterdir()}, {"TASK.md", "answer.paca"})
                source = (dest / name / "answer.paca").read_text(encoding="utf-8")
                self.assertEqual(source, fixture(name)[0])
                self.assertNotIn("testEditCase", source)
            answer = dest / "order" / "answer.paca"
            answer.write_text("keep my answer", encoding="utf-8")
            with self.assertRaises(FileExistsError):
                prepare(dest)
            self.assertEqual(answer.read_text(), "keep my answer")

    def test_only_the_mixed_checkout_expression_starts_with_invalid_syntax(self):
        for name, count in (("checkout", 8), ("catalog", 6), ("order", 13)):
            starter, solution = fixture(name)
            if name == "checkout":
                with self.assertRaises(SyntaxIssue):
                    check(starter.encode())
            else:
                check(starter.encode())
            checks = cases(name)
            self.assertEqual(len(checks), count)
            check((solution + "\n" + "\n".join(checks.values())).encode())
            labels = [label for label, _, _ in variants(name)]
            self.assertEqual(len(set(labels)), len(labels))

    def test_count_replaced_lines_once_per_side(self):
        self.assertEqual(changes(b"same\r\nold\r\n", b"same\nnew\n"), {"removed": 1, "added": 1})
        self.assertEqual(changes(b"one\n", b"one\ntwo\n"), {"removed": 0, "added": 1})
