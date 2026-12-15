# BRT ArcVoice 3.0.0

Linux packages for the ArcVoice V3 tree at `8748fdd`. This draft is not a published release. The project license is undecided and is intentionally omitted from the packages.

## Packages

- `brt-arcvoice_3.0.0_debian-13_amd64.deb` — Debian 13 Trixie
- `brt-arcvoice_3.0.0_debian-14_amd64.deb` — Debian testing Forky snapshot used by BRT-Build (Debian 14 is not stable)
- `brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm` — Fedora 45
- `brt-arcvoice-3.0.0-linux-x86_64.tar.gz` — portable tree; extract and run `./arc-voice`

SHA-256:

```
d74c306fc4eaf5e8625cd3d21d0a744342e1bbc8434e6ba98c928c7a9f23b312  brt-arcvoice-3.0.0-linux-x86_64.tar.gz
720c2146528ecf3ad011046228aa735e02216b7b6417ff67d4659a29000a0ebb  brt-arcvoice_3.0.0_debian-13_amd64.deb
0a0eae662d39ed063f96313d47d2711c4d1ea52c87ee1328295628a03548ee95  brt-arcvoice_3.0.0_debian-14_amd64.deb
4b97f59d3dc31c1e974b0b577785a6cf2174e6c91a467d1e6b7e4edd6213c0cd  brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm
```

Each package bundles CPython 3.14.10, PySide6 and OpenVINO Runtime/GenAI from `uv.lock`. It does not bundle model weights, GPU drivers, user settings or tokens. Intel OpenCL and the kernel driver stay on the operating system.

After installation the commands are `arc-voice` and `arc-voice-toggle`. Shortcut registration and autostart are opt-in:

```
/usr/lib/brt-arcvoice/kde-setup.sh
```

Installation does not run `install_linux.sh`.

## Limits

A clean package build is not evidence of GPU inference. The application has no CPU fallback. Qwen weights are not in these archives; the published revision pin is still pending. Fedora removal deletes the packaged files and can leave empty directories under `/usr/lib/brt-arcvoice`, because the packager records files rather than directory entries. User data under the XDG `arcvoice` directories is kept.

There is no Windows V3 package. The Windows scripts in the repository are historical and are not this release.

See `packaging/TEST_REPORT.md` and `packaging/HOST-REQUIREMENTS.txt`.
