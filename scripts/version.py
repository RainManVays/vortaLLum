"""Synchronize first-party versions without fetching or resolving dependencies."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
NUMBER = r"(?:0|[1-9][0-9]*)"
IDENT = rf"(?:{NUMBER}|[0-9]*[A-Za-z-][A-Za-z0-9-]*)"
SEMVER = re.compile(
    rf"{NUMBER}\.{NUMBER}\.{NUMBER}"
    rf"(?:-{IDENT}(?:\.{IDENT})*)?"
    r"(?:\+[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*)?"
)


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def replace_version(text, prefix, version, path):
    # Only patch the version line following an exact section or package name.
    pattern = rf'(?m)^({prefix}version = )"[^"\n]*"$'
    updated, count = re.subn(pattern, rf'\g<1>"{version}"', text)
    if count != 1:
        raise ValueError(f"{path}: expected exactly one matching version line")
    return updated


def synchronize(write):
    manifest = json.loads(read("package.json"))
    version = manifest["version"]
    if not isinstance(version, str) or not SEMVER.fullmatch(version):
        raise ValueError(f"package.json: invalid SemVer {version!r}")
    if json.loads(read("src-tauri/tauri.conf.json"))["version"] != "../package.json":
        raise ValueError("src-tauri/tauri.conf.json must reference ../package.json")

    cargo = read("Cargo.toml")
    workspace = tomllib.loads(cargo)["workspace"]
    names = []
    for member in workspace["members"]:
        path = f"{member}/Cargo.toml"
        package = tomllib.loads(read(path))["package"]
        if package["version"] != {"workspace": True}:
            raise ValueError(f"{path} must inherit version.workspace = true")
        names.append(package["name"])
    if "src-tauri" not in workspace["members"]:
        raise ValueError("src-tauri must be a Cargo workspace member")

    npm = json.loads(read("package-lock.json"))
    lock = read("Cargo.lock")
    changed = {}
    if npm["version"] != version or npm["packages"][""]["version"] != version:
        npm["version"] = npm["packages"][""]["version"] = version
        changed["package-lock.json"] = json.dumps(npm, ensure_ascii=False, indent=2) + "\n"
    if workspace["package"]["version"] != version:
        changed["Cargo.toml"] = replace_version(
            cargo, r"\[workspace\.package\]\n(?:#[^\n]*\n)*", version, "Cargo.toml"
        )
    packages = tomllib.loads(lock)["package"]
    for name in names:
        local = [p for p in packages if p["name"] == name and "source" not in p]
        if len(local) != 1:
            raise ValueError(f"Cargo.lock: expected one local package {name}")
        if local[0]["version"] != version:
            prefix = rf'\[\[package\]\]\nname = "{re.escape(name)}"\n'
            lock = replace_version(lock, prefix, version, "Cargo.lock")
            changed["Cargo.lock"] = lock

    if changed and not write:
        raise ValueError(f"{', '.join(changed)} out of sync. Run npm run version:sync")
    for path, content in changed.items():
        (ROOT / path).write_text(content, encoding="utf-8")
    return version


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).splitlines()


def check_release(version):
    tag = f"v{version}"
    if tag not in git("tag", "--points-at", "HEAD"):
        raise ValueError(f"Expected Git tag {tag} on HEAD")
    if git("status", "--porcelain", "--untracked-files=normal"):
        raise ValueError("A release requires a clean working tree")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["sync", "check", "release"])
    command = parser.parse_args().command
    try:
        version = synchronize(command == "sync")
        if command == "release":
            check_release(version)
        print(f"vortaLLum {version} · {command} OK")
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        sys.exit(f"Version check failed: {error}")


if __name__ == "__main__":
    main()
