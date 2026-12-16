"""Offline Linux package tests, isolated under the checkout's ignored .cache."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from scripts import package


@unittest.skipUnless(shutil.which("dpkg-deb"), "requires dpkg-deb")
class PackageTests(unittest.TestCase):
    def setUp(self):
        cache = package.ROOT / ".cache"
        cache.mkdir(exist_ok=True)
        tmp = tempfile.TemporaryDirectory(dir=cache)
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.prefix = self.base / "local prefix with spaces"

    def fixture(self, version, extra=False):
        root = self.base / version
        package.put(root, "DEBIAN/control", f"""Package: vortallum
Version: {package.deb_version(version)}
Maintainer: Test <test@example.invalid>
Description: Packaging fixture
Architecture: amd64
""")
        usr = root / "usr"
        for name in package.FILES:
            package.put(usr, name, "fixture")
        package.put(usr, package.BIN, package.LAUNCHER)
        package.put(usr, package.LIB + "/VERSION", version)
        package.put(usr, package.LIB + "/vortallum",
                    '#!/bin/sh\ncat "$VORTALLUM_ROOT/VERSION"\nprintf " %s" "$1"\n')
        if extra:
            package.put(usr, "bin/unrelated", "unexpected")
        path = self.base / f"vortallum_{version}_amd64.deb"
        package.command("dpkg-deb", "--build", root, path)
        package.put(self.base, path.name + ".sha256", f"{package.sha256(path)}  {path.name}\n")
        return path

    def test_local_upgrade_rollback_and_launch(self):
        exe = self.prefix / package.BIN
        desktop = self.prefix / package.DESKTOP
        for value in ("0.3.0", "0.4.0-rc.1"):
            package.activate(self.prefix, self.fixture(value))
            self.assertEqual(package.command(exe, "two words"), f"{value} two words")
            self.assertIn(f'Exec="{exe}"', desktop.read_text())
            self.assertTrue((self.prefix / package.ICON).is_file())
            if shutil.which("desktop-file-validate"):
                subprocess.run(["desktop-file-validate", desktop], check=True)
        package.activate(self.prefix)
        self.assertEqual(package.command(exe, "rollback"), "0.3.0 rollback")
        self.assertEqual(package.deb_version("0.4.0-rc.1"), "0.4.0~rc.1")

    def test_broken_update_preserves_release(self):
        path = self.fixture("0.3.0")
        package.activate(self.prefix, path)
        with self.assertRaisesRegex(ValueError, "No previous"):
            package.activate(self.prefix)
        path.write_bytes(b"damaged")
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            package.activate(self.prefix, path)
        with self.assertRaisesRegex(ValueError, "Unexpected file"):
            package.activate(self.prefix, self.fixture("0.4.0", extra=True))
        self.assertEqual(package.command(self.prefix / package.BIN, "ok"), "0.3.0 ok")

    def test_existing_unmanaged_file_is_preserved(self):
        package.put(self.prefix, package.BIN, "other")
        with self.assertRaisesRegex(ValueError, "Existing file"):
            package.activate(self.prefix, self.fixture("0.4.0"))
        self.assertEqual((self.prefix / package.BIN).read_text(), "other")
