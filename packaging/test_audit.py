# SPDX-License-Identifier: GPL-3.0-or-later
"""Release audits should fail closed for absent tools and incomplete inputs."""
import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import audit_packages as audit


class AuditTests(unittest.TestCase):
    def test_incomplete_or_modified_set_cannot_pass(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            sums = root / 'SHA256SUMS.txt'
            for name in audit.expected_names():
                (root / name).write_bytes(b'fixture')
            digest = hashlib.sha256(b'fixture').hexdigest()
            lines = [f'{digest}  {name}\n' for name in sorted(audit.expected_names())]
            sums.write_text(''.join(lines))
            audit.verify_inventory(root)
            sums.write_text(''.join(lines[:-1]))
            with self.assertRaises(SystemExit):
                audit.verify_inventory(root)
            sums.write_text(''.join(lines * 2))
            with self.assertRaises(SystemExit):
                audit.verify_inventory(root)
            sums.write_text(''.join(lines))
            (root / 'PKGBUILD').write_bytes(b'changed')
            with self.assertRaises(SystemExit):
                audit.verify_inventory(root)
            (root / 'PKGBUILD').unlink()
            with self.assertRaises(SystemExit):
                audit.verify_inventory(root)

    def test_missing_rpm_tool_is_an_error(self):
        with patch('shutil.which', return_value=None):
            with self.assertRaises(SystemExit):
                audit.rpm_entries(Path('fixture.rpm'))

    def test_appimage_is_not_executed_during_audit(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work, 'fixture.AppImage')
            path.write_bytes(b'#!/bin/sh\nexit 0')
            with patch('subprocess.check_output') as execute:
                with self.assertRaises(SystemExit):
                    audit.appimage_entries(path)
                execute.assert_not_called()

    def test_unexpected_model_or_runtime_fails_with_all_notices_present(self):
        for name in ('data/whisper.bin', 'data/model.safetensors', 'lib/libopenvino.so', 'data/pack.tzf.gz'):
            with self.assertRaises(SystemExit):
                audit.check_entries('fixture', ['arc-voice', *audit.REQUIRED_DOC_MARKERS, name])
