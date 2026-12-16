"""Offline release checks. No Git writes or dependency resolution."""
import json
from pathlib import Path
import shutil
import tempfile
import tomllib
import unittest
from unittest.mock import patch

from scripts import version


class VersionTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        members = tomllib.loads(version.read("Cargo.toml"))["workspace"]["members"]
        for path in ["package.json", "package-lock.json", "src-tauri/tauri.conf.json",
                     "Cargo.toml", "Cargo.lock", *(f"{m}/Cargo.toml" for m in members)]:
            dest = self.root / path
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(version.ROOT / path, dest)
        root = patch.object(version, "ROOT", self.root)
        root.start()
        self.addCleanup(root.stop)

    def set_version(self, value, path="package.json"):
        doc = json.loads(version.read(path))
        doc["version"] = value
        (self.root / path).write_text(json.dumps(doc), encoding="utf-8")

    def test_check_and_sync_only_first_party_versions(self):
        original = json.loads(version.read("package.json"))["version"]
        self.assertEqual(version.synchronize(False), original)
        npm = json.loads(version.read("package-lock.json"))
        cargo = tomllib.loads(version.read("Cargo.lock"))
        for target in ["2.3.4-beta.1", "2.3.4-rc.1", "2.3.4"]:
            with self.subTest(target=target):
                self.set_version(target)
                with self.assertRaisesRegex(ValueError, "version:sync"):
                    version.synchronize(False)
                self.assertEqual(version.synchronize(True), target)
                self.assertEqual(version.synchronize(False), target)
                self.assertEqual(tomllib.loads(version.read("Cargo.toml"))
                                 ["workspace"]["package"]["version"], target)
                npm["version"] = npm["packages"][""]["version"] = target
                self.assertEqual(json.loads(version.read("package-lock.json")), npm)
                for pkg in cargo["package"]:
                    if "source" not in pkg:
                        pkg["version"] = target
                self.assertEqual(tomllib.loads(version.read("Cargo.lock")), cargo)

    def test_invalid_versions_are_rejected_before_writing(self):
        before = version.read("Cargo.lock")
        for value in ["v2.0.0", "2.0", "2.00.0", "2.0.0-rc.01", "2.0.0-", "2.0.0+",
                      "2.0.0-a..b", "2.0.0\n", None]:
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "SemVer"):
                self.set_version(value)
                version.synchronize(True)
        self.assertEqual(version.read("Cargo.lock"), before)

    def test_tauri_must_use_package_json(self):
        self.set_version("1.2.3", "src-tauri/tauri.conf.json")
        with self.assertRaisesRegex(ValueError, "tauri.conf.json"):
            version.synchronize(False)

    def test_rust_crates_must_inherit_workspace_version(self):
        path = "src-tauri/Cargo.toml"
        altered = version.read(path).replace("version.workspace = true", 'version = "1.2.3"')
        (self.root / path).write_text(altered, encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "version.workspace"):
            version.synchronize(False)

    @patch.object(version, "git")
    def test_release_requires_exact_tag_on_clean_head(self, git):
        git.side_effect = [["v2.3.4", "v2.3.4-rc.1"], []]
        version.check_release("2.3.4-rc.1")
        self.assertEqual(git.call_args_list[0].args, ("tag", "--points-at", "HEAD"))
        for tags in [[], ["2.3.4"], ["v2.3.4-rc.1"]]:
            git.side_effect = [tags]
            with self.assertRaisesRegex(ValueError, "v2.3.4 on HEAD"):
                version.check_release("2.3.4")
        git.side_effect = [["v2.3.4"], [" M package.json"]]
        with self.assertRaisesRegex(ValueError, "clean"):
            version.check_release("2.3.4")
