import hashlib
import io
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

import model_store as store


class StoreTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.data = b"a" * (2**20 + 37)
        self.event = threading.Event()
        spec = dict(repo="test/model", revision="123", files={
            "weights.bin": [len(self.data), hashlib.sha256(self.data).hexdigest()]
        })
        self.enterContext(patch.object(store, "DATA", self.root))
        self.enterContext(patch.dict(store.CATALOG, {"test": spec}))

    def test_resume_and_remove_only_manifest_files(self):
        def respond(request, timeout):
            offset = 2**20 if request.has_header("Range") else 0
            if offset:
                self.assertEqual(request.get_header("Range"), f"bytes={offset}-")
            response = io.BytesIO(self.data[offset:])
            response.status = 206 if offset else 200
            response.headers = {"Content-Range": f"bytes {offset}-{len(self.data)-1}/{len(self.data)}"}
            return response

        with patch.object(store, "urlopen", side_effect=respond):
            with self.assertRaises(InterruptedError):
                store.download("test", self.event, lambda *_: self.event.set())
            self.assertFalse(store.managed("test").exists())
            self.event.clear()
            path = store.download("test", self.event, lambda *_: None)
        self.assertEqual((path / "weights.bin").read_bytes(), self.data)
        (path / "user-file").touch()
        store.remove("test")
        self.assertEqual(list(path.iterdir()), [path / "user-file"])

    def test_unmanaged_and_symlink_are_protected(self):
        external = self.root / "external"
        external.mkdir()
        (external / ".arcvoice").write_text("123")
        store.managed("test").symlink_to(external)
        with self.assertRaises(ValueError):
            store.remove("test")
        self.assertTrue((external / ".arcvoice").exists())

    def test_corruption_and_wrong_architecture(self):
        path = self.root / "config.json"
        path.write_text('{"model_type":"whisper"}')
        with self.assertRaisesRegex(ValueError, "qwen3_asr"):
            store.verify("qwen3", self.root)
        with self.assertRaisesRegex(ValueError, "Checksum"):
            store.verify_file(path, path.stat().st_size, "0" * 64)

    def test_qwen_source_and_revision_pin(self):
        spec = store.CATALOG["qwen3"]
        self.assertEqual(spec["repo"], "FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8")
        self.assertEqual(len(spec["files"]), 17)
        for size, digest in spec["files"].values():
            self.assertGreater(size, 0)
            self.assertRegex(digest, r"^[0-9a-f]{64}$")
        path = store.managed("qwen3")
        path.mkdir()
        (path / ".arcvoice").write_text(store.snapshot_id("qwen3"))
        with patch.dict(spec, revision="a" * 40):
            self.assertEqual(store.managed("qwen3"), path)
            self.assertTrue(store.owned("qwen3"))

    def test_old_qwen_download_remains_discoverable(self):
        old = self.root / ("qwen3-" + store.CATALOG["qwen3"]["legacy_revision"])
        old.mkdir()
        (old / "config.json").touch()
        with patch.object(store, "BASE", self.root):
            self.assertEqual(store.locate("qwen3"), old)
            self.assertFalse(store.owned("qwen3"))
