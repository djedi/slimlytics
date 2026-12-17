"""Publish once per tree and snapshot the winning release under a shared Mac lock."""
import errno
import fcntl
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile
import time

from release_digest import digest


def snapshot(store, tree, dest, source=None, expected=None):
    if not re.fullmatch('[0-9a-f]{40}', tree):
        raise ValueError('invalid tree')
    store.mkdir(parents=True, exist_ok=True)
    winner = store / tree
    with (store / '.store.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if source is not None:
            if digest(source, tree) != expected:
                raise ValueError('incoming digest mismatch')
            with tempfile.TemporaryDirectory(dir=store) as temp:
                stage = Path(temp) / 'payload'
                shutil.copytree(source, stage, symlinks=True)
                if digest(stage, tree) != expected:
                    raise ValueError('staged digest mismatch')
                (stage / 'backend/slimlytics-backend').chmod(0o755)
                try:
                    stage.rename(winner)
                except OSError as exc:
                    if exc.errno not in (errno.EEXIST, errno.ENOTEMPTY) or not winner.is_dir():
                        raise
                    print('Reusing immutable same-tree winner; smoke-test its bytes, not the losing upload.')
        if winner.is_symlink() or not winner.is_dir():
            raise ValueError('missing release')
        os.utime(winner)
        identity = digest(winner, tree, stored=True)
        shutil.copytree(winner, dest, symlinks=True)
        marker = dest / 'TESTED'
        if marker.exists():
            marker.unlink()
        if digest(dest, tree) != identity:
            raise ValueError('smoke input mismatch')
        print(f'Verified smoke payload {identity} for {tree}')
        entries = [d for d in store.iterdir() if re.fullmatch('[0-9a-f]{40}', d.name)
                   and d.is_dir() and not d.is_symlink()]
        for old in sorted(entries, key=lambda d: d.stat().st_mtime, reverse=True)[20:]:
            if old != winner and old.stat().st_mtime < time.time() - 172800:
                shutil.rmtree(old)
        return identity


if __name__ == '__main__':
    bundle = os.getenv('BUNDLE', '')
    expected = os.getenv('EXPECTED', '')
    if (bundle or expected) and not (bundle.isdigit() and re.fullmatch('[a-f0-9]{64}', expected)):
        sys.exit('incomplete artifact reference')
    identity = snapshot(Path.home() / os.environ['RELEASE_STORE'], os.environ['TREE'],
                        Path('.prebuilt'), Path(sys.argv[1]) if bundle else None, expected)
    with open(os.environ['GITHUB_OUTPUT'], 'a') as out:
        print(f'identity={identity}', file=out)
