"""Build a Mint amd64 package or activate a trusted local copy without root."""
import argparse
import gzip
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
APP = "vortallum"
LIB = "lib/vortallum"
BIN = "bin/vortallum"
DESKTOP = "share/applications/io.github.rainmanvays.vortallum.desktop"
ICON = "share/icons/hicolor/128x128/apps/vortallum.png"
DOC = "share/doc/vortallum"
FILES = {BIN, DESKTOP, ICON, f"{LIB}/vortallum", f"{LIB}/VERSION",
         f"{DOC}/copyright", f"{DOC}/changelog.gz"}
LAUNCHER = """#!/bin/sh
set -eu
bin=$(readlink -f -- "$0")
VORTALLUM_ROOT=$(dirname -- "$(dirname -- "$bin")")/lib/vortallum
export VORTALLUM_ROOT
exec "$VORTALLUM_ROOT/vortallum" "$@"
"""


def desktop(prefix):
    exe = str(prefix / BIN)
    if any(ord(c) < 32 for c in exe):
        raise ValueError("Invalid launcher path")
    # Desktop Entry values have separate string and Exec quoting passes.
    quoted = re.sub(r'([\\"$`])', r'\\\1', exe).replace('\\', '\\\\').replace('%', '%%')
    return f"""[Desktop Entry]
Type=Application
Name=vortaLLum
Comment=Local GGUF models and project assistant
Comment[ru]=Локальные модели GGUF и помощник для работы с проектами
Exec="{quoted}"
Icon=vortallum
Terminal=false
StartupNotify=true
Categories=Development;
"""


def sha256(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def deb_version(value):
    # A Debian tilde sorts before the final release.
    core, sep, metadata = value.partition("+")
    return core.replace("-", "~", 1) + sep + metadata


def command(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def put(root, rel, content, mode=0o644):
    path = root / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(content if isinstance(content, bytes) else content.encode())
    path.chmod(mode)


def build(release):
    # Keep install/rollback independent of the source tree and toolchain.
    import version, notices
    value = version.synchronize(False)
    if release:
        version.check_release(value)
    if command("dpkg", "--print-architecture") != "amd64":
        raise ValueError("This package targets Linux Mint amd64")
    out = ROOT / "target/packages"
    out.mkdir(parents=True, exist_ok=True)
    exe = ROOT / "target/release/vortallum"
    with tempfile.TemporaryDirectory(dir=out) as name:
        work = Path(name)
        stage = work / "debian/vortallum"
        usr = stage / "usr"
        put(usr, LIB + "/vortallum", exe.read_bytes(), 0o755)
        binary = usr / LIB / APP
        if command(binary, "--version", cwd=work, env={"HOME": name, "PATH": "/usr/bin:/bin"},
                   timeout=10) != f"{APP} {value}":
            raise ValueError("Rebuild target/release/vortallum for version " + value)
        put(usr, LIB + "/VERSION", value + "\n")
        put(usr, BIN, LAUNCHER, 0o755)
        put(usr, DESKTOP, desktop(Path("/usr")))
        put(usr, ICON, (ROOT / "src-tauri/icons/icon.png").read_bytes())
        put(usr, DOC + "/copyright", notices.notices())
        put(usr, DOC + "/changelog.gz", gzip.compress((ROOT / "CHANGELOG.md").read_bytes(), mtime=0))
        put(work, "debian/control", "Source: vortallum\n\nPackage: vortallum\nArchitecture: amd64\n")
        (stage / "DEBIAN").mkdir()
        deps = command("dpkg-shlibdeps", "-O", binary.relative_to(work), cwd=work)
        if not deps.startswith("shlibs:Depends="):
            raise ValueError("No dynamic dependencies")
        size = sum((usr / entry).stat().st_size for entry in FILES)
        put(stage, "DEBIAN/control", f"""Package: vortallum
Version: {deb_version(value)}
Architecture: amd64
Section: utils
Priority: optional
Maintainer: RainManVays <RainManVays@users.noreply.github.com>
Installed-Size: {(size + 1023) // 1024}
Depends: {deps.split('=', 1)[1]}, coreutils, zenity
Recommends: bubblewrap
Suggests: curl, python3
Description: Desktop assistant for local GGUF models
 Local chat, tools and offline demo. Supply model servers and weights separately.
""")
        epoch = int(os.environ.get("SOURCE_DATE_EPOCH", int(exe.stat().st_mtime)))
        for item in [stage, *stage.rglob("*")]:
            if item.is_dir():
                item.chmod(0o755)
            os.utime(item, (epoch, epoch))
        package = out / f"vortallum_{value}_amd64.deb"
        subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "--build", stage, work / "build.deb"],
                       env=dict(os.environ, SOURCE_DATE_EPOCH=str(epoch)), check=True)
        (work / "build.deb").replace(package)
        checksum = sha256(package)
        put(out, package.name + ".sha256", f"{checksum}  {package.name}\n")
        print(f"{package}\n{checksum}\n{package.stat().st_size} bytes packaged, {size} bytes installed")
        return package


def unpack(package, dest):
    """Extract the allowlisted regular files only. Run no maintainer scripts."""
    checksum = sha256(package)
    if Path(str(package) + ".sha256").read_text().strip() != f"{checksum}  {package.name}":
        raise ValueError("Package SHA-256 mismatch")
    control = command("dpkg-deb", "-f", package, "Package", "Architecture", "Version")
    fields = dict(line.split(": ", 1) for line in control.splitlines())
    if fields.get("Package") != APP or fields.get("Architecture") != "amd64":
        raise ValueError("Unexpected package or architecture")
    remaining = set(FILES)
    with subprocess.Popen(["dpkg-deb", "--fsys-tarfile", package], stdout=subprocess.PIPE) as proc:
        with tarfile.open(fileobj=proc.stdout, mode="r|") as archive:
            for entry in archive:
                if entry.isdir():
                    continue
                path = entry.name.removeprefix("./").removeprefix("usr/")
                if not entry.isreg() or path not in remaining or not 0 < entry.size <= 64 << 20:
                    raise ValueError("Unexpected file in package")
                remaining.remove(path)
                mode = 0o755 if path in {BIN, f"{LIB}/vortallum"} else 0o644
                put(dest, path, archive.extractfile(entry).read(), mode)
        proc.stdout.read()
        if proc.wait() or remaining:
            raise ValueError("Incomplete package")
    value = (dest / LIB / "VERSION").read_text().strip()
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+[-+.A-Za-z0-9]*", value) or fields.get("Version") != deb_version(value):
        raise ValueError("Package version mismatch")
    return f"{value}-{checksum[:16]}"


def target(link):
    if not link.is_symlink():
        if link.exists():
            raise ValueError(f"Existing file at {link}")
        return None
    path = link.readlink()
    if path.parent != Path("releases") or not (link.parent / path / BIN).is_file():
        raise ValueError(f"Invalid release link at {link}")
    return path


def activate(prefix, package=None):
    """Switch one current-release link. Leave user data in the XDG directories."""
    prefix = prefix.expanduser().resolve()
    store = prefix / LIB
    current, previous = store / "current", store / "previous"
    active, prior = target(current), target(previous)
    if not package and not prior:
        raise ValueError("No previous installation")
    links = {prefix / path: current / path for path in (BIN, DESKTOP, ICON)}
    for link, dest in links.items():
        if link.is_symlink():
            if link.readlink() != dest:
                raise ValueError(f"Existing symlink at {link}")
        elif link.exists():
            raise ValueError(f"Existing file at {link}")
    (store / "releases").mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=store) as tmp:
        temp = Path(tmp)
        if package:
            folder = temp / "files"
            release = Path("releases") / unpack(package.resolve(), folder)
            put(folder, DESKTOP, desktop(prefix))
            if not (store / release).exists():
                folder.rename(store / release)
            else:
                for name in FILES:
                    if sha256(folder / name) != sha256(store / release / name):
                        raise ValueError("Modified installation at " + str(store / release))
        else:
            release = prior
        for link, dest in links.items():
            if not link.is_symlink():
                link.parent.mkdir(parents=True, exist_ok=True)
                link.symlink_to(dest)
        if active and active != release:
            (temp / "previous").symlink_to(active)
            (temp / "previous").replace(previous)
        (temp / "current").symlink_to(release)
        (temp / "current").replace(current)
    print(f"{prefix / BIN} → {release.name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("build").add_argument("--release", action="store_true")
    for action in ("install", "rollback"):
        sub = commands.add_parser(action)
        sub.add_argument("--prefix", type=Path, default=Path.home() / ".local")
        if action == "install":
            sub.add_argument("package", type=Path)
    args = parser.parse_args()
    try:
        if args.action == "build":
            build(args.release)
        else:
            activate(args.prefix, getattr(args, "package", None))
    except (ValueError, OSError, subprocess.SubprocessError, tarfile.TarError) as error:
        sys.exit(f"Packaging failed: {error}")


if __name__ == "__main__":
    main()
