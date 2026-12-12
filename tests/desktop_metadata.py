"""Opt-in check for Desktop turn metadata using an isolated synthetic backup."""
import argparse
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import uuid
from contextlib import closing

from current_runtime import Server, fixture


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--codex-bin', type=Path, required=True)
    parser.add_argument('--migrate-bin', type=Path, required=True)
    parser.add_argument('--previous-bin', type=Path, help='Seed an existing target using current.8')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='desktop-metadata-') as temporary:
        check(Path(temporary), args.codex_bin.resolve(), args.migrate_bin.resolve(), args.previous_bin)


def check(root, runtime, migrate, previous=None):
    source, target = root / 'source', root / 'target'
    old, new = root / 'old-project', root / 'new-project'
    extra, mapped = root / 'old-assets', root / 'new-assets'
    thread, path, _ = fixture(source, old, label='Desktop metadata')
    rows = [json.loads(line) for line in path.read_text(encoding='utf-8').splitlines()]
    header = rows[0]['payload']
    header.update(session_id=thread, account_scoped=False,
                  cli_version=subprocess.check_output([str(runtime), '--version'], text=True).split()[-1],
                  runtime_workspace_roots=[str(old), str(extra)])
    client_turn = str(uuid.uuid4())
    rows[1]['payload']['client_turn_id'] = client_turn
    entries = [
        {'access': 'read', 'path': {'type': 'special', 'value': {'kind': 'root'}}},
        {'access': 'write', 'path': {'type': 'path', 'path': str(old)}},
        {'access': 'read', 'path': {'type': 'path', 'path': str(old / '.git')}},
        {'access': 'write', 'path': {'type': 'path', 'path': str(extra)}},
    ]
    context = {
        'turn_id': rows[1]['payload']['turn_id'], 'cwd': str(old),
        'approval_policy': 'on-request', 'model': 'synthetic',
        'sandbox_policy': {'type': 'workspace-write', 'writable_roots': [str(old), str(extra)],
                           'network_access': False, 'exclude_tmpdir_env_var': False,
                           'exclude_slash_tmp': False},
        'permission_profile': {'type': 'managed', 'network': 'restricted',
                               'file_system': {'type': 'restricted', 'entries': entries}},
        'file_system_sandbox_policy': {'kind': 'restricted', 'entries': entries},
    }
    rows.insert(2, {'type': 'turn_context', 'payload': context, 'timestamp': rows[0]['timestamp']})
    for i, row in enumerate(rows):
        row['ordinal'] = i
    path.write_text(''.join(json.dumps(row) + '\n' for row in rows), encoding='utf-8', newline='\n')
    original = path.read_bytes()
    env = dict(os.environ, CODEX_SQLITE_HOME=str(target), CODEX_MIGRATE_CODEX_BIN=str(runtime),
               CODEX_MIGRATE_LOG_DIR=str(root / 'logs'))
    for key in ('CODEX_HOME', 'OPENAI_API_KEY', 'CODEX_API_KEY'):
        env.pop(key, None)

    def run(*arguments, program=migrate):
        result = subprocess.run([str(program), *map(str, arguments)], env=env,
                                capture_output=True, text=True, encoding='utf-8', timeout=150)
        assert result.returncode == 0, result.stderr
        return result.stdout

    backup = json.loads(run('export', source, '--thread', thread, '--output-parent', root / 'backup'))['output']
    args = ['import', backup, '--codex-home', target, '--target', 'desktop',
            '--map', f'{old}={new}', '--map', f'{extra}={mapped}']
    run(*args, '--dry-run')
    assert not target.exists() and not new.exists() and not mapped.exists()
    if previous:
        run(*args, program=previous.resolve())
        stale = next((target / 'sessions').rglob('*.jsonl'))
        before = [json.loads(line) for line in stale.read_text(encoding='utf-8').splitlines()]
        previous_turn = next(row['payload'] for row in before if row['type'] == 'turn_context')
        assert Path(previous_turn['cwd']) == new
        assert previous_turn['permission_profile']['file_system']['entries'] == entries
        assert previous_turn['file_system_sandbox_policy']['entries'] == entries
    for _ in range(2):
        run(*args)
        assert path.read_bytes() == original and not (new / '.git').exists()
        with closing(sqlite3.connect(target / 'state_5.sqlite')) as db:
            record, = db.execute('SELECT rollout_path FROM threads WHERE id=?', (thread,)).fetchone()
            assert db.execute('SELECT count(*) FROM threads').fetchone()[0] == 1
            assert db.execute('SELECT count(*) FROM projects').fetchone()[0] == 1
        data = [json.loads(line) for line in Path(record).read_text(encoding='utf-8').splitlines()]
        turn = next(row['payload'] for row in data if row['type'] == 'turn_context')
        assert data[1]['payload']['client_turn_id'] == client_turn
        for policy in (turn['permission_profile']['file_system'], turn['file_system_sandbox_policy']):
            actual = policy['entries']
            assert actual[0] == entries[0]
            assert [x['access'] for x in actual] == [x['access'] for x in entries]
            for entry, expected in zip(actual[1:], (new, new / '.git', mapped), strict=True):
                assert Path(entry['path']['path']) == expected, (entry['path']['path'], str(expected))
        server = Server(runtime, target)
        try:
            assert len(server.call('thread/items/list', {'threadId': thread})['data']) == 2
            turns = server.call('thread/turns/list', {'threadId': thread, 'itemsView': 'full'})['data']
            assert len(turns) == 1
            with closing(sqlite3.connect(target / 'thread_history_1.sqlite')) as db:
                columns = {row[1] for row in db.execute('PRAGMA table_info(thread_turns)')}
                if 'client_turn_id' in columns:
                    projected, = db.execute(
                        'SELECT client_turn_id FROM thread_turns WHERE thread_id=?', (thread,)
                    ).fetchone()
                    assert projected == client_turn, 'client_turn_id was not projected'
        finally:
            server.close()
    print('PASS Desktop metadata, selected export, preview, import, repeat import and native readback')


if __name__ == '__main__':
    main()
