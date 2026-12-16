"""Build a thin type-2 AppImage from the already checked Debian payload."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

import package

# Official x86_64 runtime at fedfad51acc2860b2916a1eef32ba4a500ff31ef.
SHA256 = '617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46'
APPRUN = '''#!/bin/sh
set -eu
exec "$(dirname -- "$0")/usr/bin/vortallum" "$@"
'''


def build(deb, runtime):
    if package.sha256(runtime) != SHA256:
        raise ValueError("Unexpected AppImage runtime digest")
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH", int(deb.stat().st_mtime)))
    env = os.environ.copy()
    env.pop("SOURCE_DATE_EPOCH", None)
    with tempfile.TemporaryDirectory(dir=deb.parent) as temp:
        base = Path(temp)
        appdir = base / "AppDir"
        usr = appdir / "usr"
        version = package.unpack(deb, usr).rsplit("-", 1)[0]
        package.put(appdir, "AppRun", APPRUN, 0o755)
        entry = (usr / package.DESKTOP).read_text().replace('Exec="/usr/bin/vortallum"', 'Exec=vortallum')
        package.put(appdir, "vortallum.desktop", entry)
        shutil.copyfile(usr / package.ICON, appdir / "vortallum.png")
        (appdir / ".DirIcon").symlink_to("vortallum.png")
        shutil.copyfile(Path(__file__).parent / "licenses/type2-runtime", usr / package.DOC / "runtime.LICENSE")
        fs = base / "payload.squashfs"
        subprocess.run(["mksquashfs", appdir, fs, "-noappend", "-all-root", "-no-xattrs",
                        "-comp", "zstd", "-processors", "4", "-mkfs-time", str(epoch),
                        "-all-time", str(epoch), "-no-progress", "-quiet"], check=True, env=env)
        output = base / f"vortaLLum-{version}-x86_64.AppImage"
        with output.open("xb") as dest:
            for file in (runtime, fs):
                with file.open("rb") as src:
                    shutil.copyfileobj(src, dest)
        output.chmod(0o755)
        if int(package.command(output, "--appimage-offset")) != runtime.stat().st_size:
            raise ValueError("Invalid AppImage offset")
        target = deb.parent / output.name
        output.replace(target)
        digest = package.sha256(target)
        package.put(target.parent, target.name + ".sha256", f"{digest}  {target.name}\n")
        print(f"{target}\n{digest}\n{target.stat().st_size} bytes packaged")
        return target


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("deb", type=Path)
    cli.add_argument("--runtime", required=True, type=Path)
    args = cli.parse_args()
    build(args.deb.resolve(), args.runtime)
