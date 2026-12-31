# SPDX-License-Identifier: GPL-3.0-or-later
"""Run with python3 -m unittest discover -s packaging."""
import hashlib
import io
import tarfile
import unittest

import source_archive as source


class SourceArchiveTests(unittest.TestCase):
    def test_build_inputs_only_and_reproducible_metadata(self):
        archive = source.archive()
        self.assertEqual(source.archive(), archive)
        with tarfile.open(fileobj=io.BytesIO(archive), mode='r:gz') as tar:
            paths = set()
            prefix = f"BRT-ArcVoice-{source.VERSION}/"
            for member in tar:
                self.assertTrue(member.isfile() and member.name.startswith(prefix))
                self.assertEqual(member.mtime, 0)
                path = member.name[len(prefix):]
                self.assertEqual(tar.extractfile(member).read(), (source.ROOT / path).read_bytes())
                paths.add(path)
            for item in ('Cargo.lock', 'Cargo.toml', 'LICENSE', 'NOTICE', 'src/main.rs',
                         'third_party/tinyasr/LICENSE', 'packaging/THIRD-PARTY.txt',
                         'packaging/org.byret.ArcVoice.desktop', 'tests/regression_import.rs'):
                self.assertIn(item, paths)
            self.assertNotIn('packaging/PKGBUILD', paths)
            self.assertFalse(any(name.startswith(('legacy/', '.git/', 'target/')) for name in paths))

    def test_pinning_rejects_modified_or_unpinned_inputs(self):
        data = source.archive()
        recipe = (source.ROOT / 'packaging/PKGBUILD').read_text()
        pinned = source.pin(recipe, data)
        self.assertIn(hashlib.sha256(data).hexdigest(), pinned)
        source.verify(pinned, data)
        with self.assertRaises(ValueError):
            source.verify(pinned, data + b'!')
        with self.assertRaises(ValueError):
            source.verify(pinned.replace(hashlib.sha256(data).hexdigest(), 'SKIP'), data)
        with self.assertRaises(ValueError):
            source.verify(pinned.replace('pkgver=', 'other='), data)


if __name__ == '__main__':
    unittest.main()
