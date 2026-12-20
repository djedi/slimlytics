#!/usr/bin/env python3
"""Known-good release records and rollback compatibility for scripts/deploy-production.sh.

A known-good record pins a deployed revision to the exact SQLx migrations it shipped
(version + SHA-384 checksum, which is what SQLx stores in _sqlx_migrations.checksum).
Rollback to that revision is only compatible when the live database's applied migrations are
exactly that set: SQLx refuses to start when the database has a migration the binary does not
know, and Slimlytics never reverts data or migration history.

Commands (exit 0 = ok, 3 = refused/unknown, 2 = usage):
  record           --revision SHA --migrations DIR      print a known-good record (JSON)
  verify-snapshot  --record FILE --revision SHA --listing FILE
                   check a source snapshot (sha384sum listing of migrations/*.sql) against its record
  decide           --record FILE --applied FILE
                   applied is psql -At -F<TAB> output: version, success (t/f), checksum hex
"""

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

SCHEMA = 'slimlytics-known-good-v1'
REVISION = re.compile(r'^[0-9a-f]{40}$')
MIGRATION_NAME = re.compile(r'^([0-9]+)_[A-Za-z0-9_]+\.sql$')
CHECKSUM = re.compile(r'^[0-9a-f]{96}$')


class Refused(Exception):
    pass


def migrations_from_dir(directory):
    found = {}
    for path in sorted(Path(directory).iterdir()):
        if path.suffix != '.sql':
            continue
        match = MIGRATION_NAME.match(path.name)
        if not match:
            raise Refused(f'unrecognised migration file name: {path.name}')
        version = int(match.group(1))
        if version in found:
            raise Refused(f'duplicate migration version {version}')
        found[version] = hashlib.sha384(path.read_bytes()).hexdigest()
    return found


def load_record(path):
    try:
        record = json.loads(Path(path).read_text())
    except (OSError, ValueError) as error:
        raise Refused(f'known-good record unreadable: {error}') from None
    if not isinstance(record, dict) or record.get('schema') != SCHEMA:
        raise Refused('known-good record has an unknown format')
    revision = record.get('revision')
    if not isinstance(revision, str) or not REVISION.match(revision):
        raise Refused('known-good record has no valid revision')
    migrations = {}
    entries = record.get('migrations')
    if not isinstance(entries, list):
        raise Refused('known-good record has no migration list')
    for entry in entries:
        version = entry.get('version') if isinstance(entry, dict) else None
        checksum = entry.get('sha384') if isinstance(entry, dict) else None
        if not isinstance(version, int) or isinstance(version, bool) or not isinstance(checksum, str) or not CHECKSUM.match(checksum):
            raise Refused('known-good record has a malformed migration entry')
        if version in migrations:
            raise Refused(f'known-good record repeats migration {version}')
        migrations[version] = checksum
    if not migrations or type(record.get('schemaHead')) is not int or record['schemaHead'] != max(migrations):
        raise Refused('unknown or inconsistent schema head')
    return revision, migrations


def compare(expected, actual, actual_label):
    for version in sorted(set(actual) - set(expected)):
        raise Refused(f'{actual_label} has migration {version}, which is not in the known-good release')
    for version in sorted(set(expected) - set(actual)):
        raise Refused(f'{actual_label} lacks migration {version} from the known-good release (unknown schema)')
    for version in sorted(expected):
        if expected[version] != actual[version]:
            raise Refused(f'{actual_label} migration {version} checksum differs from the known-good release')


def cmd_record(args):
    if not REVISION.match(args.revision):
        raise Refused('revision must be a full 40-character commit id')
    migrations = migrations_from_dir(args.migrations)
    record = {
        'schema': SCHEMA,
        'revision': args.revision,
        'schemaHead': max(migrations) if migrations else 0,
        'migrations': [{'version': v, 'sha384': c} for v, c in sorted(migrations.items())],
    }
    if args.artifacts:
        record['artifacts'] = args.artifacts
    sys.stdout.write(json.dumps(record, indent=2, sort_keys=True) + '\n')


def cmd_verify_snapshot(args):
    revision, expected = load_record(args.record)
    if revision != args.revision:
        raise Refused(f'snapshot revision {args.revision or "(none)"} does not match known-good record {revision}')
    listed = {}
    for line in Path(args.listing).read_text().splitlines():
        match = re.match(r'^([0-9a-f]{96})  migrations/(.+)$', line)
        name = MIGRATION_NAME.match(match.group(2)) if match else None
        if not name:
            raise Refused('snapshot migration listing is malformed')
        version = int(name.group(1))
        if version in listed:
            raise Refused(f'snapshot repeats migration {version}')
        listed[version] = match.group(1)
    compare(expected, listed, 'snapshot')
    print(f'snapshot matches known-good release {revision}')


def cmd_decide(args):
    revision, expected = load_record(args.record)
    try:
        lines = Path(args.applied).read_text().splitlines()
    except OSError as error:
        raise Refused(f'applied migrations unreadable: {error}') from None
    applied = {}
    for line in lines:
        parts = line.split('\t')
        if len(parts) != 3 or not parts[0].isdigit() or parts[1] not in ('t', 'f') or not CHECKSUM.match(parts[2]):
            raise Refused('could not read the live schema history (unknown schema)')
        version = int(parts[0])
        if parts[1] != 't':
            raise Refused(f'database migration {version} is recorded as failed or partial')
        if version in applied:
            raise Refused('duplicate live migration version')
        applied[version] = parts[2]
    if not applied:
        raise Refused('live schema history is empty (unknown schema)')
    compare(expected, applied, 'database')
    print(f'compatible: database schema matches known-good release {revision}')


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest='command', required=True)
    record = sub.add_parser('record')
    record.add_argument('--artifacts', nargs=3)
    record.add_argument('--revision', required=True)
    record.add_argument('--migrations', required=True)
    verify = sub.add_parser('verify-snapshot')
    verify.add_argument('--record', required=True)
    verify.add_argument('--revision', required=True)
    verify.add_argument('--listing', required=True)
    decide = sub.add_parser('decide')
    decide.add_argument('--record', required=True)
    decide.add_argument('--applied', required=True)
    args = parser.parse_args(argv)
    handlers = {'record': cmd_record, 'verify-snapshot': cmd_verify_snapshot, 'decide': cmd_decide}
    try:
        handlers[args.command](args)
    except Refused as error:
        print(f'refused: {error}', file=sys.stderr)
        return 3
    except OSError as error:
        print(f'refused: {error}', file=sys.stderr)
        return 3
    return 0


if __name__ == '__main__':
    sys.exit(main())
