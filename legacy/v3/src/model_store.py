# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
"""Checksum-verified HF snapshots. Imports are read-only and never become managed files."""
from contextlib import contextmanager
import errno
import fcntl
import hashlib
import http.client
import json
import os
import re
import shutil
import socket
import stat
import threading
import time
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen

BASE = Path(__file__).resolve().parent
CATALOG = json.loads((BASE / "snapshots.json").read_text(encoding="utf-8"))
CHUNK_SIZE = 2**20
_MAX_MARKER_BYTES = 256
_CONTENT_RANGE_RE = re.compile(r"^bytes (\d+)-(\d+)/(\d+|\*)$")

_active_ops_lock = threading.Lock()
_active_ops: set[str] = set()
_active_transfers_lock = threading.Lock()
_active_transfers: dict[int, set[object]] = {}


def xdg(name, fallback):
    path = Path(os.getenv("XDG_" + name + "_HOME") or ".")
    return (path if path.is_absolute() else Path.home() / fallback) / "arcvoice"


DATA = xdg("DATA", ".local/share") / "models"
CONFIG = xdg("CONFIG", ".config")
CACHE = xdg("CACHE", ".cache")


def snapshot_id(key):
    spec = CATALOG[key]
    return spec.get("snapshot", spec["revision"])


def managed(key):
    return DATA / (key + "-" + snapshot_id(key))


def partial_path(key):
    return managed(key).with_suffix(".partial")


def _safe_member_name(name):
    if (
        not isinstance(name, str)
        or not name
        or name in (".", "..", ".arcvoice")
        or "/" in name
        or "\\" in name
        or "\0" in name
        or Path(name).is_absolute()
    ):
        raise ValueError(f"Invalid manifest filename: {name!r}")
    return name


def _ensure_inside_data(path):
    if path.is_symlink():
        raise ValueError(f"Refusing symlink: {path}")
    base = DATA.resolve()
    resolved = path.resolve(strict=False)
    if resolved == base or not resolved.is_relative_to(base):
        raise ValueError(f"Path escapes managed directory: {path}")


def _open_owned_dir(path):
    _ensure_inside_data(path)
    return os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)


def _read_marker(dir_fd):
    try:
        fd = os.open(".arcvoice", os.O_RDONLY | os.O_NOFOLLOW, dir_fd=dir_fd)
    except OSError:
        return None
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode) or st.st_size > _MAX_MARKER_BYTES:
            return None
        data = os.read(fd, _MAX_MARKER_BYTES + 1)
        if len(data) > _MAX_MARKER_BYTES:
            return None
        return data.decode("utf-8")
    except (OSError, UnicodeDecodeError):
        return None
    finally:
        os.close(fd)


def write_marker(stage, key):
    dir_fd = _open_owned_dir(stage)
    try:
        try:
            st = os.lstat(".arcvoice", dir_fd=dir_fd)
        except FileNotFoundError:
            pass
        else:
            if not stat.S_ISREG(st.st_mode):
                raise ValueError(f"Unsafe ownership marker: {stage / '.arcvoice'}")
            os.unlink(".arcvoice", dir_fd=dir_fd)
        fd = os.open(
            ".arcvoice",
            os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
            0o644,
            dir_fd=dir_fd,
        )
        try:
            data = snapshot_id(key).encode("utf-8")
            view = memoryview(data)
            while view:
                written = os.write(fd, view)
                view = view[written:]
        finally:
            os.close(fd)
    finally:
        os.close(dir_fd)


def _lock_path(key):
    return DATA / f".{key}-{snapshot_id(key)}.lock"


@contextmanager
def _operation_lock(key):
    with _active_ops_lock:
        if key in _active_ops:
            raise BlockingIOError("Model operation already in progress")
        _active_ops.add(key)
    lock_fd = None
    try:
        DATA.mkdir(parents=True, exist_ok=True)
        lp = _lock_path(key)
        _ensure_inside_data(lp)
        lock_fd = os.open(lp, os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600)
        try:
            fcntl.flock(lock_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as exc:
            raise BlockingIOError("Model operation already in progress") from exc
        yield
    finally:
        if lock_fd is not None:
            try:
                fcntl.flock(lock_fd, fcntl.LOCK_UN)
            except OSError:
                pass
            os.close(lock_fd)
        with _active_ops_lock:
            _active_ops.discard(key)


def _register_transfer(event, response):
    if event is None:
        return
    with _active_transfers_lock:
        _active_transfers.setdefault(id(event), set()).add(response)


def _unregister_transfer(event, response):
    if event is None:
        return
    with _active_transfers_lock:
        items = _active_transfers.get(id(event))
        if items is not None:
            items.discard(response)
            if not items:
                _active_transfers.pop(id(event), None)


def cancel_transfer(event):
    if event is None:
        return
    event.set()
    with _active_transfers_lock:
        responses = list(_active_transfers.get(id(event), ()))
    for resp in responses:
        try:
            fp = getattr(resp, "fp", None)
            raw = getattr(fp, "raw", None)
            sock = getattr(raw, "_sock", None)
            if sock is not None:
                try:
                    sock.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
        except Exception:
            pass
        try:
            resp.close()
        except Exception:
            pass


def locate(key, external=""):
    legacy_root = BASE.parent if BASE.name == "src" else BASE
    legacy = legacy_root / "models" / ("qwen3-asr-1.7b-int8-ov" if key == "qwen3"
                                       else "whisper-large-v3-turbo-fp16-ov")
    candidates = [Path(external), managed(key), DATA / legacy.name, legacy]
    if "legacy_revision" in CATALOG[key]:
        candidates.append(DATA / (key + "-" + CATALOG[key]["legacy_revision"]))
    for path in candidates:
        if path.is_absolute() and (path / "config.json").is_file():
            return path
    return managed(key)


def check_cancel(event):
    if event and event.is_set():
        raise InterruptedError()


def _select_manifest(key, path):
    spec = CATALOG[key]
    files = spec["files"]
    if "legacy" in spec:
        encoder = path / "openvino_encoder_model.bin"
        if encoder.is_file() and encoder.stat().st_size == spec["legacy"]["openvino_encoder_model.bin"][0]:
            files = spec["legacy"]
    return files


def has_manifest_files(key, path):
    try:
        if not path.is_dir():
            return False
        if not (path / "config.json").is_file():
            return False
        files = _select_manifest(key, path)
        for name, (size, _digest) in files.items():
            if name == "README.md":
                continue
            item = path / _safe_member_name(name)
            if not item.is_file() or item.stat().st_size != size:
                return False
        return True
    except (OSError, ValueError):
        return False


def has_partial(key):
    try:
        path = partial_path(key)
        _ensure_inside_data(path)
        return path.is_dir() and not path.is_symlink()
    except (OSError, ValueError):
        return False


def verify_file(path, size, digest, event=None):
    st = path.stat()
    if not stat.S_ISREG(st.st_mode):
        raise ValueError(f"Not a regular file: {path.name}")
    if st.st_size != size:
        raise ValueError(f"Size mismatch: {path.name}")
    # Hub metadata uses Git blob IDs for regular files and SHA256 for LFS.
    h = hashlib.sha256() if len(digest) == 64 else hashlib.sha1(f"blob {size}\0".encode())
    with path.open("rb") as src:
        while chunk := src.read(CHUNK_SIZE):
            check_cancel(event)
            h.update(chunk)
    if h.hexdigest() != digest:
        raise ValueError(f"Checksum mismatch: {path.name}")


def verify(key, path, event=None):
    expected = "whisper" if key == "whisper" else "qwen3_asr"
    if json.loads((path / "config.json").read_text(encoding="utf-8")).get("model_type") != expected:
        raise ValueError(f"Expected {expected}")
    files = _select_manifest(key, path)
    for name, info in files.items():
        if name != "README.md":
            verify_file(path / _safe_member_name(name), *info, event)


def _check_content_length(headers, expected):
    encoding = (headers.get("Content-Encoding") or "").strip().lower()
    if encoding and encoding != "identity":
        return
    raw_len = headers.get("Content-Length")
    if raw_len is None:
        return
    try:
        length = int(raw_len)
    except ValueError as exc:
        raise ValueError(f"Invalid Content-Length: {raw_len}") from exc
    if length != expected:
        raise ValueError(f"Unexpected Content-Length: {length} != {expected}")


def _validate_content_range(headers, offset, size):
    raw_range = headers.get("Content-Range", "")
    match = _CONTENT_RANGE_RE.match(raw_range.strip())
    if not match:
        raise ValueError("Invalid Content-Range")
    start, end, total_hdr = int(match.group(1)), int(match.group(2)), match.group(3)
    if start != offset or end < start or end >= size:
        raise ValueError("Invalid Content-Range")
    if total_hdr != "*" and int(total_hdr) != size:
        raise ValueError("Invalid Content-Range")
    _check_content_length(headers, end - start + 1)


def _open_partial_file(target, offset):
    parent_fd = _open_owned_dir(target.parent)
    try:
        flags = os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW | (os.O_APPEND if offset else os.O_TRUNC)
        fd = os.open(target.name, flags, 0o644, dir_fd=parent_fd)
    finally:
        os.close(parent_fd)
    return os.fdopen(fd, "ab" if offset else "wb")


def _fetch_file(url, target, name, size, offset, event, on_chunk):
    retried_416 = False
    while True:
        check_cancel(event)
        headers = {"Range": f"bytes={offset}-"} if offset else {}
        try:
            response = urlopen(Request(url, headers=headers), timeout=20)
        except HTTPError as exc:
            code = getattr(exc, "code", None)
            try:
                exc.close()
            except Exception:
                pass
            if code == 416 and offset > 0 and not retried_416:
                retried_416 = True
                target.unlink(missing_ok=True)
                offset = 0
                continue
            raise OSError(f"HTTP error {code} while downloading {name}") from exc
        except (URLError, TimeoutError, http.client.HTTPException) as exc:
            raise OSError(f"Network error while downloading {name}: {exc}") from exc

        _register_transfer(event, response)
        try:
            with response:
                status = getattr(response, "status", 200)
                resp_headers = getattr(response, "headers", {}) or {}
                if status == 200:
                    _check_content_length(resp_headers, size)
                    offset = 0
                elif status == 206:
                    _validate_content_range(resp_headers, offset, size)
                else:
                    raise ValueError(f"Unexpected HTTP status: {status}")

                with _open_partial_file(target, offset) as out:
                    while True:
                        check_cancel(event)
                        try:
                            chunk = response.read(CHUNK_SIZE)
                        except (http.client.IncompleteRead, http.client.HTTPException,
                                URLError, TimeoutError) as exc:
                            raise OSError(f"Incomplete download of {name}: {exc}") from exc
                        if not chunk:
                            break
                        check_cancel(event)
                        offset += len(chunk)
                        if offset > size:
                            out.close()
                            target.unlink(missing_ok=True)
                            raise ValueError(f"Download exceeded expected size: {name}")
                        out.write(chunk)
                        on_chunk(offset, len(chunk))
        except InterruptedError:
            raise
        except OSError as exc:
            if event and event.is_set():
                raise InterruptedError() from exc
            raise
        finally:
            _unregister_transfer(event, response)

        if offset < size:
            raise OSError(f"Incomplete download: {name} ({offset}/{size} bytes)")
        return


def _unlink_manifest_entries(path, names):
    dir_fd = _open_owned_dir(path)
    try:
        for name in names:
            _safe_member_name(name) if name != ".arcvoice" else None
            try:
                st = os.lstat(name, dir_fd=dir_fd)
            except FileNotFoundError:
                continue
            if not stat.S_ISREG(st.st_mode):
                raise ValueError(f"Refusing to remove non-regular file: {path / name}")
            os.unlink(name, dir_fd=dir_fd)
    finally:
        os.close(dir_fd)


def download(key, event, progress):
    spec = CATALOG[key]
    files = spec["files"]
    for name in files:
        _safe_member_name(name)

    with _operation_lock(key):
        dest = managed(key)
        stage = partial_path(key)
        _ensure_inside_data(dest)
        _ensure_inside_data(stage)

        repair_mode = False
        intact_files: set[str] = set()
        if dest.exists():
            if not dest.is_dir():
                raise FileExistsError(dest)
            if not any(dest.iterdir()):
                dest.rmdir()
            elif owned(key):
                try:
                    verify(key, dest, event)
                except InterruptedError:
                    raise
                except (OSError, ValueError):
                    repair_mode = True
                else:
                    raise FileExistsError(dest)
            else:
                raise FileExistsError(dest)

        if repair_mode:
            for name, (size, digest) in files.items():
                check_cancel(event)
                existing = dest / name
                if existing.is_file() and not existing.is_symlink():
                    try:
                        verify_file(existing, size, digest, event)
                    except (OSError, ValueError):
                        continue
                    intact_files.add(name)

        stage.mkdir(parents=True, exist_ok=True)
        _ensure_inside_data(stage)
        if not stage.is_dir():
            raise ValueError(f"Partial path is not a directory: {stage}")

        total = max(sum(size for size, _ in files.values()), 1)
        remaining = 0
        for name, (size, _digest) in files.items():
            if name in intact_files:
                continue
            target = stage / name
            if target.is_symlink() or target.is_dir():
                raise ValueError(f"Unsafe partial target: {target}")
            offset = target.stat().st_size if target.exists() else 0
            if offset > size:
                offset = 0
            remaining += size - offset

        usage = shutil.disk_usage(stage)
        required = remaining + 4096
        if usage.free < required:
            raise OSError(
                errno.ENOSPC,
                f"Not enough disk space: need {required / 2**20:.1f} MiB, available {usage.free / 2**20:.1f} MiB",
            )

        started = time.monotonic()
        received = 0
        done = 0
        staged_files: list[str] = []

        for name, (size, digest) in files.items():
            check_cancel(event)
            target = stage / name
            if target.is_symlink() or target.is_dir():
                raise ValueError(f"Unsafe partial target: {target}")

            if name in intact_files:
                if target.exists():
                    _unlink_manifest_entries(stage, [name])
                done += size
                continue

            offset = target.stat().st_size if target.exists() else 0
            if offset > size:
                target.unlink()
                offset = 0

            verified = False
            if offset == size:
                try:
                    verify_file(target, size, digest, event)
                    verified = True
                except ValueError:
                    target.unlink()
                    offset = 0

            if not verified:
                url = f"https://huggingface.co/{spec['repo']}/resolve/{spec['revision']}/{name}"
                retried_full = False
                while True:
                    resumed_from = offset

                    def on_chunk(cur_offset, chunk_len, _done=done):
                        nonlocal received
                        received += chunk_len
                        elapsed = max(time.monotonic() - started, 1e-6)
                        progress(int(100 * (_done + cur_offset) / total), received / 2**20 / elapsed)

                    _fetch_file(url, target, name, size, offset, event, on_chunk)
                    try:
                        verify_file(target, size, digest, event)
                        break
                    except ValueError:
                        target.unlink(missing_ok=True)
                        if resumed_from > 0 and not retried_full:
                            retried_full = True
                            offset = 0
                            continue
                        raise

            staged_files.append(name)
            done += size

        check_cancel(event)
        if repair_mode:
            dest_fd = _open_owned_dir(dest)
            os.close(dest_fd)
            for name in staged_files:
                os.replace(stage / name, dest / name)
            write_marker(dest, key)
            if not any(stage.iterdir()):
                stage.rmdir()
            return dest

        write_marker(stage, key)
        stage.rename(dest)
        return dest


def owned(key):
    try:
        path = managed(key)
        dir_fd = _open_owned_dir(path)
    except (OSError, ValueError):
        return False
    try:
        marker = _read_marker(dir_fd)
        return marker == snapshot_id(key)
    finally:
        os.close(dir_fd)


def remove(key):
    with _operation_lock(key):
        path = managed(key)
        if not owned(key):
            raise ValueError(path)
        _unlink_manifest_entries(path, [*CATALOG[key]["files"], ".arcvoice"])
        if not any(path.iterdir()):
            path.rmdir()


def remove_partial(key):
    if not DATA.exists():
        return
    with _operation_lock(key):
        stage = partial_path(key)
        _ensure_inside_data(stage)
        if not stage.exists():
            return
        if not stage.is_dir():
            raise ValueError(f"Partial path is not a directory: {stage}")
        _unlink_manifest_entries(stage, [*CATALOG[key]["files"], ".arcvoice"])
        if not any(stage.iterdir()):
            stage.rmdir()
