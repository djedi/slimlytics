"""Bind the prebuilt payload to its git tree, independent of ZIP permissions."""
import hashlib
import json
from pathlib import Path
import re
import sys


def digest(root: Path, tree: str, *, stored=False) -> str:
    if not re.fullmatch('[0-9a-f]{40}', tree) or root.is_symlink():
        raise ValueError('invalid release root or tree')
    hashes = {}
    for path in root.rglob('*'):
        name = path.relative_to(root).as_posix()
        if stored and name == 'TESTED' and path.is_file() and not path.is_symlink():
            continue
        if path.is_symlink() or name.split('/')[0] not in ('frontend', 'backend', 'scalar-assets.json'):
            raise ValueError(f'unexpected release member: {name}')
        if path.is_dir():
            continue
        if not path.is_file():
            raise ValueError(f'not a file: {name}')
        with path.open('rb') as stream:
            hasher = hashlib.sha256()
            for chunk in iter(lambda: stream.read(1024 * 1024), b''):
                hasher.update(chunk)
        hashes[name] = hasher.hexdigest()
    required = {'backend/slimlytics-backend', 'frontend/build/index.js', 'frontend/Dockerfile',
                'backend/Dockerfile', 'frontend/package.json', 'frontend/package-lock.json', 'scalar-assets.json'}
    if not required.issubset(hashes) or not any(k.startswith('backend/migrations/') for k in hashes):
        raise ValueError('release incomplete')
    return hashlib.sha256(json.dumps([tree, hashes], sort_keys=True).encode()).hexdigest()


if __name__ == '__main__':
    print(digest(Path(sys.argv[1]), sys.argv[2]))
