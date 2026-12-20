"""Tests for scripts/release_compat.py: known-good release records and rollback compatibility.

Run with: python3 -I scripts/release_compat_test.py -v
"""

import hashlib
import json
import os
import secrets
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().with_name('release_compat.py')


def run(*args, stdin=None):
    return subprocess.run(
        [sys.executable, '-I', str(SCRIPT), *args],
        input=stdin,
        capture_output=True,
        text=True,
        check=False,
    )


def random_revision():
    return secrets.token_hex(20)


class Fixture:
    def __init__(self, tmp):
        self.root = Path(tmp)
        self.migrations = self.root / 'migrations'
        self.migrations.mkdir()

    def add(self, version, name, body=None):
        body = body if body is not None else f'-- {secrets.token_hex(8)}\nSELECT {version};\n'
        path = self.migrations / f'{version:04d}_{name}.sql'
        path.write_text(body)
        return hashlib.sha384(body.encode()).hexdigest()

    def record(self, revision):
        result = run('record', '--revision', revision, '--migrations', str(self.migrations))
        assert result.returncode == 0, result.stderr
        path = self.root / f'{revision}.json'
        path.write_text(result.stdout)
        return path

    def applied(self, rows):
        path = self.root / f'applied-{secrets.token_hex(4)}.tsv'
        path.write_text(''.join(f'{v}\t{s}\t{c}\n' for v, s, c in rows))
        return path

    def listing(self):
        """sha384sum-style listing of the migrations directory, as the remote host prints it."""
        lines = []
        for path in sorted(self.migrations.glob('*.sql')):
            lines.append(f'{hashlib.sha384(path.read_bytes()).hexdigest()}  migrations/{path.name}\n')
        path = self.root / f'listing-{secrets.token_hex(4)}.txt'
        path.write_text(''.join(lines))
        return path


class RecordTests(unittest.TestCase):
    def test_record_lists_every_migration_with_sqlx_checksum(self):
        with tempfile.TemporaryDirectory() as tmp:
            fx = Fixture(tmp)
            first = fx.add(1, 'init')
            second = fx.add(2, 'sites')
            revision = random_revision()
            record = json.loads(fx.record(revision).read_text())
            self.assertEqual(record['schema'], 'slimlytics-known-good-v1')
            self.assertEqual(record['revision'], revision)
            self.assertEqual(record['schemaHead'], 2)
            self.assertEqual(
                record['migrations'],
                [{'version': 1, 'sha384': first}, {'version': 2, 'sha384': second}],
            )

    def test_record_rejects_malformed_revision_and_migration_names(self):
        with tempfile.TemporaryDirectory() as tmp:
            fx = Fixture(tmp)
            fx.add(1, 'init')
            self.assertNotEqual(run('record', '--revision', 'main', '--migrations', str(fx.migrations)).returncode, 0)
            (fx.migrations / 'oops.sql').write_text('SELECT 1;')
            self.assertNotEqual(
                run('record', '--revision', random_revision(), '--migrations', str(fx.migrations)).returncode, 0
            )

    def test_record_rejects_duplicate_versions(self):
        with tempfile.TemporaryDirectory() as tmp:
            fx = Fixture(tmp)
            fx.add(1, 'init')
            fx.add(1, 'again')
            self.assertNotEqual(
                run('record', '--revision', random_revision(), '--migrations', str(fx.migrations)).returncode, 0
            )


class VerifySnapshotTests(unittest.TestCase):
    def test_snapshot_matching_its_known_good_record_is_accepted(self):
        with tempfile.TemporaryDirectory() as tmp:
            fx = Fixture(tmp)
            fx.add(1, 'init')
            fx.add(2, 'sites')
            revision = random_revision()
            record = fx.record(revision)
            result = run('verify-snapshot', '--record', str(record), '--revision', revision, '--listing', str(fx.listing()))
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_snapshot_with_edited_migration_or_other_revision_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            fx = Fixture(tmp)
            fx.add(1, 'init')
            revision = random_revision()
            record = fx.record(revision)
            other = run('verify-snapshot', '--record', str(record), '--revision', random_revision(), '--listing', str(fx.listing()))
            self.assertEqual(other.returncode, 3)
            self.assertIn('revision', other.stderr)
            fx.add(1, 'init', body='SELECT 2;\n')
            edited = run('verify-snapshot', '--record', str(record), '--revision', revision, '--listing', str(fx.listing()))
            self.assertEqual(edited.returncode, 3)

    def test_missing_or_corrupt_record_is_unknown(self):
        with tempfile.TemporaryDirectory() as tmp:
            fx = Fixture(tmp)
            fx.add(1, 'init')
            empty = fx.root / 'empty.json'
            empty.write_text('')
            result = run('verify-snapshot', '--record', str(empty), '--revision', random_revision(), '--listing', str(fx.listing()))
            self.assertEqual(result.returncode, 3)


class DecideTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.fx = Fixture(self._tmp.name)
        self.c1 = self.fx.add(1, 'init')
        self.c2 = self.fx.add(2, 'sites')
        self.record = self.fx.record(random_revision())

    def tearDown(self):
        self._tmp.cleanup()

    def decide(self, rows):
        return run('decide', '--record', str(self.record), '--applied', str(self.fx.applied(rows)))

    def test_duplicate_history_and_invalid_head_are_unknown(self):
        self.assertEqual(self.decide([(1, 't', self.c1), (1, 't', self.c1), (2, 't', self.c2)]).returncode, 3)
        record = json.loads(self.record.read_text())
        record['schemaHead'] = 1
        self.record.write_text(json.dumps(record))
        self.assertEqual(self.decide([(1, 't', self.c1), (2, 't', self.c2)]).returncode, 3)

    def test_identical_schema_is_compatible(self):
        result = self.decide([(1, 't', self.c1), (2, 't', self.c2)])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('compatible', result.stdout)

    def test_schema_advanced_by_failed_release_is_refused(self):
        result = self.decide([(1, 't', self.c1), (2, 't', self.c2), (3, 't', 'ab' * 48)])
        self.assertEqual(result.returncode, 3)
        self.assertIn('3', result.stderr)
        self.assertIn('not in the known-good release', result.stderr)

    def test_partially_applied_or_failed_migration_is_refused(self):
        result = self.decide([(1, 't', self.c1), (2, 'f', self.c2)])
        self.assertEqual(result.returncode, 3)

    def test_changed_checksum_is_refused(self):
        result = self.decide([(1, 't', self.c1), (2, 't', 'cd' * 48)])
        self.assertEqual(result.returncode, 3)
        self.assertIn('checksum', result.stderr)

    def test_schema_behind_record_is_unknown(self):
        result = self.decide([(1, 't', self.c1)])
        self.assertEqual(result.returncode, 3)

    def test_empty_or_garbled_applied_list_is_unknown(self):
        self.assertEqual(self.decide([]).returncode, 3)
        garbled = self.fx.root / 'garbled.tsv'
        garbled.write_text('ERROR: relation "_sqlx_migrations" does not exist\n')
        result = run('decide', '--record', str(self.record), '--applied', str(garbled))
        self.assertEqual(result.returncode, 3)

    def test_missing_files_are_unknown_not_crashes(self):
        result = run('decide', '--record', os.devnull + '.missing', '--applied', os.devnull)
        self.assertEqual(result.returncode, 3)
        self.assertNotIn('Traceback', result.stderr)


if __name__ == '__main__':
    unittest.main()
