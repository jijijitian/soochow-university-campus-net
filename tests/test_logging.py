import contextlib
import io
import logging
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

import auto_login as core


class RotationTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / 'test.log'
        cfg = core.Config()
        cfg.log_file = str(self.path)
        cfg.log_max_bytes = 100
        cfg.log_backup_count = 2
        with contextlib.redirect_stdout(io.StringIO()):
            core.setup_logging(cfg, False)
        self.addCleanup(self.close_handlers)

    def close_handlers(self):
        for handler in core.log.handlers[:]:
            core.log.removeHandler(handler)
            handler.close()

    def test_open_reader(self):
        core.log.info('旧记录' * 20)
        with self.path.open('rb'):
            core.log.info('本次登录成功')
        self.assertIn('本次登录成功', self.path.read_text('utf-8'))
        self.assertIn('旧记录', Path(str(self.path) + '.1').read_text('utf-8'))

    def test_backup_busy_then_recovers(self):
        core.log.info('original ' + 'a' * 100)
        with patch.object(Path, 'replace', side_effect=PermissionError), \
                contextlib.redirect_stderr(io.StringIO()):
            core.log.info('during lock')
        self.assertIn('during lock', self.path.read_text('utf-8'))
        core.log.info('after unlock')
        backup = Path(str(self.path) + '.1').read_text('utf-8')
        self.assertIn('original', backup)
        self.assertIn('during lock', backup)
        self.assertIn('after unlock', self.path.read_text('utf-8'))

    def test_installed_size(self):
        cfg = core.Config()
        cfg.log_file = str(self.path)
        with contextlib.redirect_stdout(io.StringIO()):
            core.setup_logging(cfg, False)
        original = b'x' * (1024 * 1024 - 7)
        self.path.write_bytes(original)
        with self.path.open('ab'):
            core.log.info('网络状态正常')
        self.assertEqual(Path(str(self.path) + '.1').read_bytes(), original)
        self.assertIn('网络状态正常', self.path.read_text('utf-8'))

    def test_retention(self):
        for i in range(5):
            core.log.info('entry-%d %s', i, 'x' * 100)
        for i, suffix in enumerate(['', '.1', '.2']):
            self.assertIn(f'entry-{4-i}', Path(str(self.path) + suffix).read_text('utf-8'))
        self.assertFalse(Path(str(self.path) + '.3').exists())

    def test_concurrent_writers(self):
        self.close_handlers()
        script = '''
import auto_login as core, sys
cfg = core.Config()
cfg.log_file = sys.argv[1]
cfg.log_max_bytes = 512
cfg.log_backup_count = 40
core.setup_logging(cfg, False)
for i in range(80):
    core.log.debug('record-%s-%s', sys.argv[2], i)
'''
        workers = [subprocess.Popen([sys.executable, '-c', script, str(self.path), str(i)],
                                    cwd=Path(core.__file__).parent) for i in range(3)]
        for worker in workers:
            self.assertEqual(worker.wait(timeout=20), 0)
        records = [line.split()[-1] for path in self.path.parent.glob('test.log*')
                   if path == self.path or path.suffix[1:].isdigit()
                   for line in path.read_text('utf-8').splitlines()]
        self.assertCountEqual(records, [f'record-{i}-{j}' for i in range(3) for j in range(80)])
