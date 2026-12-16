"""Generate package notices from locked Linux dependencies, entirely offline."""
from collections import defaultdict
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
EXTRA = ROOT / 'scripts/licenses'
TARGET = 'x86_64-unknown-linux-gnu'


def cargo(*args):
    return subprocess.check_output(['cargo', *args, '--locked', '--offline'], text=True, cwd=ROOT)


def notices():
    own = (ROOT / 'LICENSE').read_text()
    out = [own, 'Third-party notices\n\nRust sources, including unmodified MPL components, can be obtained '
           'using the versioned download URLs below. Versions are pinned in Cargo.lock.']
    blocks = defaultdict(set)

    def add(package, directory, fallback=None):
        files = sorted(path for path in directory.iterdir() if path.is_file() and
                       path.name.lower().startswith(('license', 'licence', 'copying', 'notice', 'copyright')))
        if not files and fallback:
            files = [fallback]
        if not files:
            raise ValueError(f'No notice for {package}')
        for path in files:
            blocks[path.read_text().strip()].add(package)

    deps = {tuple(line.split()[:2]) for line in cargo('tree', '-p', 'vortallum', '-e', 'normal',
            '--prefix', 'none', '--target', TARGET).splitlines()}
    packages = json.loads(cargo('metadata', '--format-version', '1', '--filter-platform', TARGET))['packages']
    dirs = {p['name']: Path(p['manifest_path']).parent for p in packages}
    for p in sorted(packages, key=lambda x: (x['name'], x['version'])):
        name, version = p['name'], p['version']
        if not p['source'] or (name, 'v' + version) not in deps:
            continue
        label = f'crate {name}@{version}'
        out.append(f"{label} ({p['license']}) https://crates.io/api/v1/crates/{name}/{version}/download")
        # A few crate archives omit the license shipped in their source tree.
        fallback = {'alloc-stdlib': EXTRA / 'alloc-stdlib', 'dlopen2': EXTRA / 'dlopen2',
                    'dlopen2_derive': EXTRA / 'dlopen2', 'selectors': dirs['cssparser'] / 'LICENSE'}
        add(label, Path(p['manifest_path']).parent, fallback.get(name))

    for path, p in json.loads((ROOT / 'package-lock.json').read_text())['packages'].items():
        if not path or p.get('dev'):
            continue
        name = path.split('node_modules/')[-1]
        label = f"npm {name}@{p['version']}"
        out.append(f"{label} ({p.get('license', 'see below')}) {p['resolved']}")
        if name in ('locate-character', 'is-reference'):
            # These tarballs declare MIT and the author but omit a license file.
            metadata = json.loads((ROOT / path / 'package.json').read_text())
            if metadata['license'] != 'MIT' or metadata['author'] != 'Rich Harris':
                raise ValueError(label)
            blocks['MIT License\n\nCopyright (c) Rich Harris\n\n' + own.split('\n\n', 2)[2].strip()].add(label)
        else:
            add(label, ROOT / path)
    for body, names in blocks.items():
        out.extend(['\n' + '=' * 70, ', '.join(sorted(names)), body])
    return '\n'.join(out) + '\n'


if __name__ == '__main__':
    print(notices())
