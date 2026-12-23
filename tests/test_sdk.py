"""Test SDK packaging with synthetic Cargo metadata and no external tools."""
import csv
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from tools import package_web_sdk, sdk_manifest


class SdkTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        local = dict(name="paca_web", version="1.0", source=None, id="local")
        self.packages = {"local": local}
        self.rows = []
        lock = ""
        for major in ("1", "2"):
            version = f"{major}.0.0"
            info = dict(name="shared", id=major, version=version,
                        source=sdk_manifest.SOURCE, targets=[dict(kind=["lib"])], license="MIT")
            self.packages[major] = info
            checksum = major * 64
            self.rows.append(sdk_manifest.row(info, checksum))
            lock += (f'[[package]]\nname = "shared"\nversion = "{version}"\n'
                     f'source = "{sdk_manifest.SOURCE}"\nchecksum = "{checksum}"\n\n')
        (self.root / "Cargo.lock").write_text(lock, encoding="utf-8")

    def inventory(self, rows):
        with (self.root / "COMPONENTS.csv").open("w", newline="", encoding="utf-8") as dest:
            csv.writer(dest).writerows([sdk_manifest.HEADER, *rows])
        with patch.object(sdk_manifest, "SDK", self.root), \
                patch.object(sdk_manifest, "metadata", return_value=self.packages):
            return package_web_sdk.inventory()

    def test_versions_and_unbundled_packages_remain_distinct(self):
        sdk, components = self.inventory(self.rows)
        package_web_sdk.write_inventory(self.root, sdk["version"], "host", "1.0", "target",
                                        components, {"2": "libshared.rlib"})
        rows = [s.split("\t") for s in (self.root / "SDK.tsv").read_text().splitlines()]
        self.assertEqual(rows[0], ["paca-web-sdk-v1", "1.0", "host", "target", "1.0", "2"])
        self.assertEqual(rows[1:], [[*self.rows[0][:-1], "-"], [*self.rows[1][:-1], "libshared.rlib"]])
        with self.assertRaises(SystemExit):
            package_web_sdk.write_inventory(self.root, "1.0", "bad\thost", "1.0", "target", components, {})

    def test_inventory_must_match_graph_and_lock(self):
        for bad in (self.rows[:1], self.rows * 2, self.rows + [[]]):
            with self.assertRaises(SystemExit):
                self.inventory(bad)
        for column, value in enumerate(("unknown", "3", "Apache-2.0", "True", "True", "2"*64, "local")):
            rows = [list(r) for r in self.rows]
            rows[0][column] = value
            with self.subTest(column=column), self.assertRaises(SystemExit):
                self.inventory(rows)
