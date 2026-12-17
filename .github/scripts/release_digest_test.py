import tempfile
import unittest
from pathlib import Path
from release_digest import digest


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.tree = 'a' * 40
        for name in ('backend/slimlytics-backend', 'backend/migrations/a.sql', 'backend/Dockerfile',
                     'frontend/Dockerfile', 'frontend/package.json', 'frontend/package-lock.json',
                     'frontend/build/index.js', 'scalar-assets.json'):
            file = self.root / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(name)

    def test_tree_and_content(self):
        before = digest(self.root, self.tree)
        self.assertNotEqual(before, digest(self.root, 'b' * 40))
        (self.root / 'backend/slimlytics-backend').write_text('different')
        self.assertNotEqual(before, digest(self.root, self.tree))

    def test_reject_marker(self):
        (self.root / 'TESTED').touch()
        with self.assertRaises(ValueError):
            digest(self.root, self.tree)

    def test_reject_link(self):
        (self.root / 'frontend/link').symlink_to('../scalar-assets.json')
        with self.assertRaises(ValueError):
            digest(self.root, self.tree)

    def test_concurrent_publish_and_prune(self):
        import concurrent.futures
        import os
        from release_store import snapshot
        with tempfile.TemporaryDirectory() as tmp:
            store = Path(tmp) / 'store'
            store.mkdir()
            for i in range(25):
                old = store / f'{i:040x}'
                old.mkdir()
                os.utime(old, (100, 100))
            expected = digest(self.root, self.tree)
            with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
                futures = [pool.submit(snapshot, store, self.tree, Path(tmp) / str(i),
                                       self.root, expected) for i in range(4)]
                for f in futures:
                    self.assertEqual(f.result(timeout=15), expected)
            self.assertEqual(len([p for p in store.iterdir() if p.is_dir()]), 20)
            (store / self.tree / 'TESTED').write_text(expected)
            (self.root / 'frontend/build/index.js').write_text('new build timestamp')
            self.assertEqual(snapshot(store, self.tree, Path(tmp) / 'again', self.root,
                                      digest(self.root, self.tree)), expected)
            self.assertFalse((Path(tmp) / 'again/TESTED').exists())
            with self.assertRaises(ValueError):
                snapshot(store, self.tree, Path(tmp) / 'bad', self.root, expected)

    def test_missing(self):
        (self.root / 'frontend/build/index.js').unlink()
        with self.assertRaises(ValueError):
            digest(self.root, self.tree)


if __name__ == '__main__':
    unittest.main()
