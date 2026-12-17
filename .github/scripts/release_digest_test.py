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

    def test_missing(self):
        (self.root / 'frontend/build/index.js').unlink()
        with self.assertRaises(ValueError):
            digest(self.root, self.tree)


if __name__ == '__main__':
    unittest.main()
