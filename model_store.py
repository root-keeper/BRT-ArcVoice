"""Checksum-verified HF snapshots. Imports are read-only and never become managed files."""
import hashlib
import json
import os
import time
from pathlib import Path
from urllib.request import Request, urlopen

BASE = Path(__file__).resolve().parent
CATALOG = json.loads((BASE / "snapshots.json").read_text())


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


def locate(key, external=""):
    legacy = BASE / "models" / ("qwen3-asr-1.7b-int8-ov" if key == "qwen3"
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


def verify_file(path, size, digest, event=None):
    if path.stat().st_size != size:
        raise ValueError(f"Size mismatch: {path.name}")
    # Hub metadata uses Git blob IDs for regular files and SHA256 for LFS.
    h = hashlib.sha256() if len(digest) == 64 else hashlib.sha1(f"blob {size}\0".encode())
    with path.open("rb") as src:
        while chunk := src.read(2**20):
            check_cancel(event)
            h.update(chunk)
    if h.hexdigest() != digest:
        raise ValueError(f"Checksum mismatch: {path.name}")


def verify(key, path, event=None):
    spec = CATALOG[key]
    expected = "whisper" if key == "whisper" else "qwen3_asr"
    if json.loads((path / "config.json").read_text()).get("model_type") != expected:
        raise ValueError(f"Expected {expected}")
    files = spec["files"]
    if "legacy" in spec and (path / "openvino_encoder_model.bin").stat().st_size == spec["legacy"]["openvino_encoder_model.bin"][0]:
        files = spec["legacy"]
    for name, info in files.items():
        if name != "README.md":
            verify_file(path / name, *info, event)


def download(key, event, progress):
    spec = CATALOG[key]
    dest = managed(key)
    stage = dest.with_suffix(".partial")
    stage.mkdir(parents=True, exist_ok=True)
    if dest.exists() or stage.is_symlink():
        raise FileExistsError(dest)
    total = sum(size for size, _ in spec["files"].values())
    started = time.monotonic()
    received = done = 0
    for name, (size, digest) in spec["files"].items():
        check_cancel(event)
        target = stage / name
        if target.is_symlink():
            raise ValueError(target)
        offset = target.stat().st_size if target.exists() else 0
        if offset < size:
            url = f"https://huggingface.co/{spec['repo']}/resolve/{spec['revision']}/{name}"
            headers = {"Range": f"bytes={offset}-"} if offset else {}
            with urlopen(Request(url, headers=headers), timeout=20) as response:
                if response.status == 200:
                    offset = 0
                elif not response.headers.get("Content-Range", "").startswith(f"bytes {offset}-"):
                    raise ValueError("Invalid Content-Range")
                with target.open("ab" if offset else "wb") as out:
                    while chunk := response.read(2**20):
                        check_cancel(event)
                        offset += len(chunk)
                        if offset > size:
                            raise ValueError(name)
                        out.write(chunk)
                        received += len(chunk)
                        progress(int(100 * (done + offset) / total),
                                 received / 2**20 / (time.monotonic() - started))
        if offset < size:
            raise OSError("Incomplete download")
        try:
            verify_file(target, size, digest, event)
        except ValueError:
            target.unlink()
            raise
        done += size
    check_cancel(event)
    (stage / ".arcvoice").write_text(snapshot_id(key))
    stage.rename(dest)
    return dest


def owned(key):
    path = managed(key)
    marker = path / ".arcvoice"
    return (not path.is_symlink() and marker.is_file() and not marker.is_symlink()
            and marker.read_text() == snapshot_id(key))


def remove(key):
    path = managed(key)
    if not owned(key):
        raise ValueError(path)
    for name in [*CATALOG[key]["files"], ".arcvoice"]:
        (path / name).unlink(missing_ok=True)
    if not any(path.iterdir()):
        path.rmdir()
