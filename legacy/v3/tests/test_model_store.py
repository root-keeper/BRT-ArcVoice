# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
import errno
import fcntl
import hashlib
import http.client
import io
import os
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.error import HTTPError, URLError

SRC_DIR = Path(__file__).resolve().parent.parent / "src"
if str(SRC_DIR) not in sys.path:
    sys.path.insert(0, str(SRC_DIR))

import model_store as store


class _FakeResponse(io.BytesIO):
    def __init__(self, data, status=200, headers=None):
        super().__init__(data)
        self.status = status
        self.headers = headers or {}


class _DroppingResponse:
    def __init__(self, first_chunk, status=200, headers=None):
        self._chunks = [first_chunk]
        self.status = status
        self.headers = headers or {}
        self.closed = False

    def __enter__(self):
        return self

    def __exit__(self, *args):
        self.close()

    def read(self, _n):
        if self._chunks:
            return self._chunks.pop(0)
        raise http.client.IncompleteRead(b"", 100)

    def close(self):
        self.closed = True


class _RaisingOnReadResponse:
    def __init__(self, exc, status=200, headers=None):
        self._exc = exc
        self.status = status
        self.headers = headers or {}

    def __enter__(self):
        return self

    def __exit__(self, *args):
        pass

    def read(self, _n):
        raise self._exc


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

    # --- Existing 5 tests (preserved verbatim in intent and assertions) ---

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
        self.assertEqual(spec["revision"], "a99850c0b1778aa3bc8172d389f17ad4a22a9fef")
        self.assertEqual(spec["snapshot"], "fp16-int8-bb0740b326c4a687")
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

    # --- New hardening & recovery tests ---

    def test_repair_corrupted_installed_model_preserves_user_files(self):
        dest = store.managed("test")
        dest.mkdir()
        good_cfg = b'{"model_type":"qwen3_asr"}'
        spec = dict(
            repo="test/model",
            revision="123",
            files={
                "config.json": [len(good_cfg), hashlib.sha256(good_cfg).hexdigest()],
                "weights.bin": [len(self.data), hashlib.sha256(self.data).hexdigest()],
            },
        )
        with patch.dict(store.CATALOG, {"test": spec}):
            (dest / "config.json").write_bytes(good_cfg)
            (dest / "weights.bin").write_bytes(b"x" * len(self.data))
            (dest / "user-note.txt").write_text("keep me")
            (dest / ".arcvoice").write_text(store.snapshot_id("test"))

            requested = []

            def respond(request, timeout):
                requested.append(request.full_url)
                return _FakeResponse(self.data, status=200, headers={"Content-Length": str(len(self.data))})

            with patch.object(store, "urlopen", side_effect=respond):
                result = store.download("test", self.event, lambda *_: None)

            self.assertEqual(result, dest)
            self.assertEqual(len(requested), 1)
            self.assertTrue(requested[0].endswith("/weights.bin"))
            self.assertEqual((dest / "weights.bin").read_bytes(), self.data)
            self.assertEqual((dest / "user-note.txt").read_text(), "keep me")
            self.assertTrue(store.owned("test"))
            self.assertFalse(store.partial_path("test").exists())

    def test_repair_missing_manifest_file(self):
        dest = store.managed("test")
        dest.mkdir()
        (dest / ".arcvoice").write_text(store.snapshot_id("test"))
        self.assertFalse(store.has_manifest_files("test", dest))

        def respond(request, timeout):
            return _FakeResponse(self.data, status=200, headers={"Content-Length": str(len(self.data))})

        with patch.object(store, "urlopen", side_effect=respond):
            store.download("test", self.event, lambda *_: None)
        self.assertEqual((dest / "weights.bin").read_bytes(), self.data)

    def test_http_200_ignores_range_and_resets_partial(self):
        stage = store.partial_path("test")
        stage.mkdir()
        (stage / "weights.bin").write_bytes(b"z" * 100)

        def respond(request, timeout):
            self.assertEqual(request.get_header("Range"), "bytes=100-")
            return _FakeResponse(self.data, status=200, headers={"Content-Length": str(len(self.data))})

        with patch.object(store, "urlopen", side_effect=respond):
            path = store.download("test", self.event, lambda *_: None)
        self.assertEqual((path / "weights.bin").read_bytes(), self.data)

    def test_http_206_invalid_content_range_rejected(self):
        stage = store.partial_path("test")
        stage.mkdir()
        (stage / "weights.bin").write_bytes(self.data[:100])
        bad_headers = [
            {},
            {"Content-Range": "items 100-200/999"},
            {"Content-Range": f"bytes 50-{len(self.data)-1}/{len(self.data)}"},
            {"Content-Range": f"bytes 100-99/{len(self.data)}"},
            {"Content-Range": f"bytes 100-{len(self.data)}/{len(self.data)}"},
            {"Content-Range": f"bytes 100-{len(self.data)-1}/{len(self.data)+10}"},
            {"Content-Range": f"bytes 100-{len(self.data)-1}/{len(self.data)}", "Content-Length": "10"},
        ]
        for headers in bad_headers:
            with patch.object(store, "urlopen", return_value=_FakeResponse(self.data[100:], status=206, headers=headers)):
                with self.assertRaisesRegex(ValueError, "Content-Range|Content-Length"):
                    store.download("test", self.event, lambda *_: None)

    def test_http_unexpected_status_rejected(self):
        with patch.object(store, "urlopen", return_value=_FakeResponse(b"", status=204)):
            with self.assertRaisesRegex(ValueError, "Unexpected HTTP status"):
                store.download("test", self.event, lambda *_: None)

    def test_http_200_wrong_content_length_rejected(self):
        with patch.object(store, "urlopen", return_value=_FakeResponse(self.data, status=200, headers={"Content-Length": "123"})):
            with self.assertRaisesRegex(ValueError, "Content-Length"):
                store.download("test", self.event, lambda *_: None)

    def test_http_416_resets_partial_and_retries(self):
        stage = store.partial_path("test")
        stage.mkdir()
        (stage / "weights.bin").write_bytes(b"b" * 500)
        calls = []

        def respond(request, timeout):
            calls.append(request.get_header("Range"))
            if len(calls) == 1:
                raise HTTPError(request.full_url, 416, "Range Not Satisfiable", {}, io.BytesIO(b""))
            return _FakeResponse(self.data, status=200, headers={"Content-Length": str(len(self.data))})

        with patch.object(store, "urlopen", side_effect=respond):
            path = store.download("test", self.event, lambda *_: None)
        self.assertEqual(calls, ["bytes=500-", None])
        self.assertEqual((path / "weights.bin").read_bytes(), self.data)

    def test_connection_drop_keeps_partial_and_resumes(self):
        first = self.data[:512]
        with patch.object(store, "urlopen", return_value=_DroppingResponse(first, status=200)):
            with self.assertRaisesRegex(OSError, "Incomplete download"):
                store.download("test", self.event, lambda *_: None)
        self.assertEqual((store.partial_path("test") / "weights.bin").read_bytes(), first)

        def resume(request, timeout):
            self.assertEqual(request.get_header("Range"), "bytes=512-")
            return _FakeResponse(
                self.data[512:],
                status=206,
                headers={"Content-Range": f"bytes 512-{len(self.data)-1}/{len(self.data)}"},
            )

        with patch.object(store, "urlopen", side_effect=resume):
            path = store.download("test", self.event, lambda *_: None)
        self.assertEqual((path / "weights.bin").read_bytes(), self.data)

    def test_timeout_and_urlerror(self):
        with patch.object(store, "urlopen", side_effect=TimeoutError("timed out")):
            with self.assertRaisesRegex(OSError, "Network error"):
                store.download("test", self.event, lambda *_: None)
        with patch.object(store, "urlopen", side_effect=URLError("dns failure")):
            with self.assertRaisesRegex(OSError, "Network error"):
                store.download("test", self.event, lambda *_: None)

    def test_insufficient_disk_space_preflight_and_midwrite(self):
        FakeUsage = type("FakeUsage", (), {"total": 1000, "used": 999, "free": 10})
        with patch.object(store.shutil, "disk_usage", return_value=FakeUsage()):
            with self.assertRaises(OSError) as ctx:
                store.download("test", self.event, lambda *_: None)
            self.assertEqual(ctx.exception.errno, errno.ENOSPC)

        with patch.object(store, "urlopen", return_value=_RaisingOnReadResponse(OSError(errno.ENOSPC, "No space left on device"))):
            with self.assertRaises(OSError) as ctx:
                store.download("test", self.event, lambda *_: None)
            self.assertEqual(ctx.exception.errno, errno.ENOSPC)

    def test_oversized_and_corrupted_partial_auto_recovery(self):
        stage = store.partial_path("test")
        stage.mkdir()
        # Oversized partial
        (stage / "weights.bin").write_bytes(b"x" * (len(self.data) + 50))

        def respond_full(request, timeout):
            self.assertFalse(request.has_header("Range"))
            return _FakeResponse(self.data, status=200)

        with patch.object(store, "urlopen", side_effect=respond_full):
            path = store.download("test", self.event, lambda *_: None)
        self.assertEqual((path / "weights.bin").read_bytes(), self.data)

        # Clean up and test exact-size corrupted partial
        store.remove("test")
        stage.mkdir()
        (stage / "weights.bin").write_bytes(b"b" * len(self.data))
        with patch.object(store, "urlopen", side_effect=respond_full):
            path = store.download("test", self.event, lambda *_: None)
        self.assertEqual((path / "weights.bin").read_bytes(), self.data)

        # Test corrupted resumed prefix triggers single full retry
        store.remove("test")
        stage.mkdir()
        (stage / "weights.bin").write_bytes(b"b" * 100)
        calls = []

        def respond_retry(request, timeout):
            rng = request.get_header("Range")
            calls.append(rng)
            if rng:
                return _FakeResponse(
                    self.data[100:],
                    status=206,
                    headers={"Content-Range": f"bytes 100-{len(self.data)-1}/{len(self.data)}"},
                )
            return _FakeResponse(self.data, status=200)

        with patch.object(store, "urlopen", side_effect=respond_retry):
            path = store.download("test", self.event, lambda *_: None)
        self.assertEqual(calls, ["bytes=100-", None])
        self.assertEqual((path / "weights.bin").read_bytes(), self.data)

    def test_concurrent_download_rejected_in_process_and_cross_process(self):
        entered = threading.Event()
        release = threading.Event()

        def slow_respond(request, timeout):
            entered.set()
            release.wait(timeout=5)
            return _FakeResponse(self.data, status=200)

        errors = []
        t1 = threading.Thread(target=lambda: store.download("test", self.event, lambda *_: None))
        with patch.object(store, "urlopen", side_effect=slow_respond):
            t1.start()
            self.assertTrue(entered.wait(timeout=5))
            try:
                with self.assertRaises(BlockingIOError):
                    store.download("test", threading.Event(), lambda *_: None)
            finally:
                release.set()
                t1.join(timeout=5)
        self.assertFalse(errors)

        # Cross-process flock rejection
        lock_file = store._lock_path("test")
        proc = subprocess.Popen(
            [
                sys.executable,
                "-c",
                "import fcntl, os, sys; "
                f"fd = os.open({str(lock_file)!r}, os.O_CREAT | os.O_RDWR, 0o600); "
                "fcntl.flock(fd, fcntl.LOCK_EX); "
                "print('locked', flush=True); "
                "sys.stdin.readline()",
            ],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        try:
            self.assertEqual(proc.stdout.readline().strip(), "locked")
            with self.assertRaises(BlockingIOError):
                store.download("test", threading.Event(), lambda *_: None)
        finally:
            if proc.stdin:
                proc.stdin.write("\n")
                proc.stdin.flush()
                proc.stdin.close()
            if proc.stdout:
                proc.stdout.close()
            proc.wait(timeout=5)

    def test_symlink_and_path_traversal_protections(self):
        # Symlinked partial dir
        external = self.root / "external"
        external.mkdir()
        store.partial_path("test").symlink_to(external)
        with self.assertRaises(ValueError):
            store.download("test", self.event, lambda *_: None)
        store.partial_path("test").unlink()

        # Dangling symlink partial dir
        store.partial_path("test").symlink_to(self.root / "does-not-exist")
        with self.assertRaises(ValueError):
            store.download("test", self.event, lambda *_: None)
        store.partial_path("test").unlink()

        # Symlinked target file inside partial dir
        stage = store.partial_path("test")
        stage.mkdir()
        outside = self.root / "outside.bin"
        outside.write_bytes(b"secret")
        (stage / "weights.bin").symlink_to(outside)
        with self.assertRaises(ValueError):
            store.download("test", self.event, lambda *_: None)
        self.assertEqual(outside.read_bytes(), b"secret")
        (stage / "weights.bin").unlink()
        stage.rmdir()

        # Path traversal in manifest filename
        for bad_name in ("../escape.bin", "sub/file.bin", ".arcvoice", "", "."):
            bad_spec = dict(repo="test/model", revision="123", files={bad_name: [1, "0" * 64]})
            with patch.dict(store.CATALOG, {"test": bad_spec}):
                with self.assertRaises(ValueError):
                    store.download("test", self.event, lambda *_: None)

    def test_ownership_marker_safety(self):
        dest = store.managed("test")
        # Regular file instead of dir
        dest.write_text("not a dir")
        self.assertFalse(store.owned("test"))
        dest.unlink()

        dest.mkdir()
        # Symlinked .arcvoice
        secret = self.root / "secret"
        secret.write_text(store.snapshot_id("test"))
        (dest / ".arcvoice").symlink_to(secret)
        self.assertFalse(store.owned("test"))
        (dest / ".arcvoice").unlink()

        # Directory named .arcvoice
        (dest / ".arcvoice").mkdir()
        self.assertFalse(store.owned("test"))
        (dest / ".arcvoice").rmdir()

        # Invalid UTF-8
        (dest / ".arcvoice").write_bytes(b"\xff\xfe\x00")
        self.assertFalse(store.owned("test"))

        # Oversized marker
        (dest / ".arcvoice").write_text("a" * 300)
        self.assertFalse(store.owned("test"))

        # Wrong snapshot ID
        (dest / ".arcvoice").write_text("wrong-id")
        self.assertFalse(store.owned("test"))

        # Valid marker
        store.write_marker(dest, "test")
        self.assertTrue(store.owned("test"))

    def test_remove_partial_cleans_manifest_without_manual_rmdir(self):
        stage = store.partial_path("test")
        stage.mkdir()
        (stage / "weights.bin").write_bytes(b"partial")
        self.assertTrue(store.has_partial("test"))
        store.remove_partial("test")
        self.assertFalse(stage.exists())
        self.assertFalse(store.has_partial("test"))

    def test_empty_managed_dir_recovers_on_download(self):
        dest = store.managed("test")
        dest.mkdir()
        with patch.object(store, "urlopen", return_value=_FakeResponse(self.data, status=200)):
            path = store.download("test", self.event, lambda *_: None)
        self.assertEqual((path / "weights.bin").read_bytes(), self.data)
