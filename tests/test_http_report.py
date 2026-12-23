"""The benchmark report must expose generator losses and reject partial runs."""
from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from benchmarks.http import report


class HttpReportTests(unittest.TestCase):
    def setUp(self):
        self.rows = [dict(size=size, language=lang, repeat=1, target=4, offered=4,
                          ok=2, errors=1, dropped=1, seconds=1, success_per_second=2,
                          p50_ms=0.123456, p95_ms=0.245, p99_ms=0.245, started_p99_ms=0.2,
                          dispatch_p99_ms=0.05, server_cpu_seconds=0.01,
                          latency_us={"123": 1, "245": 1})
                     for _, size in report.CASES for lang in report.LANGUAGES]

    def load(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "run.jsonl"
            path.write_text("\n".join(map(json.dumps, [{"repeats": 1, "seconds": 1}, *self.rows])))
            return report.load(path)[1]

    def test_archived_tables_match_validated_samples(self):
        folder = Path(report.__file__).parent / "results"
        document = (folder / "README.md").read_text(encoding="utf-8")
        for path in folder.glob("*.jsonl"):
            with self.subTest(archive=path.name), redirect_stdout(StringIO()) as out:
                meta, rows = report.load(path)
                report.summary(rows)
                self.assertIn(f"작업 {meta['workers']}개", document)
                self.assertIn(out.getvalue(), document)

    def test_losses_are_separate(self):
        with redirect_stdout(StringIO()) as out:
            report.summary(self.load())
        self.assertEqual(out.getvalue().count("| 2/4 | 1 | 1 |"), 6)

    def test_partial_or_duplicate_runs(self):
        last = self.rows.pop()
        with self.assertRaisesRegex(ValueError, "missing"):
            self.load()
        self.rows += [last, last]
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.load()

    def test_bad_accounting_and_inaccurate_percentiles(self):
        for changes in (dict(dropped=0), dict(p99_ms=0.6), dict(latency_us={"123": 1}),
                        dict(success_per_second=4), dict(target=10), dict(errors=-1)):
            with self.subTest(changes=changes):
                old = self.rows[0]
                self.rows[0] = dict(old, **changes)
                with self.assertRaises(ValueError):
                    self.load()
                self.rows[0] = old

    def test_different_rates(self):
        self.rows[1].update(target=5, offered=5, dropped=2)
        with self.assertRaisesRegex(ValueError, "rate changed"):
            self.load()


if __name__ == "__main__":
    unittest.main()
