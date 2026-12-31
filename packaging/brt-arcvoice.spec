Name:           brt-arcvoice
Version:        4.1.0
Release:        1%{?dist}
Summary:        Local Wayland speech-to-text for Intel Arc GPU (OpenVINO) and CPU (TinyASR)
License:        GPL-3.0-or-later
URL:            https://github.com/root-keeper/BRT-ArcVoice
ExclusiveArch:  x86_64

# Built binary is staged directly by Containerfile.fedora / rpmbuild -bb.
Requires:       gtk4 >= 4.14
Requires:       libadwaita >= 1.5
Requires:       gtk4-layer-shell
Requires:       pipewire-utils
Requires:       pulseaudio-utils
Requires:       wl-clipboard
Recommends:     ffmpeg-free
Recommends:     intel-compute-runtime

%description
BRT ArcVoice v4 is a native Rust + GTK4/libadwaita local speech-to-text
application for Linux Wayland desktops (KDE Plasma 6, GNOME, Hyprland, Sway).
Supports Intel Arc GPU models via on-demand OpenVINO (Whisper Large-v3 Turbo,
Whisper Large-v3, GigaAM-v3 E2E) and out-of-the-box CPU recognition and live
streaming via Telegram TinyASR. No model weights or OpenVINO libraries are
bundled in this package.

%install
rm -rf %{buildroot}
install -Dm755 %{_sourcedir}/arc-voice %{buildroot}%{_bindir}/arc-voice
ln -s arc-voice %{buildroot}%{_bindir}/arc-voice-toggle
install -Dm644 %{_sourcedir}/org.byret.ArcVoice.desktop \
  %{buildroot}%{_datadir}/applications/org.byret.ArcVoice.desktop
install -Dm644 %{_sourcedir}/org.byret.ArcVoice.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/org.byret.ArcVoice.metainfo.xml
install -Dm644 %{_sourcedir}/icon_ready.png \
  %{buildroot}%{_datadir}/icons/hicolor/64x64/apps/org.byret.ArcVoice.png
install -Dm644 %{_sourcedir}/LICENSE \
  %{buildroot}%{_datadir}/licenses/%{name}/LICENSE
install -Dm644 %{_sourcedir}/tinyasr-LICENSE \
  %{buildroot}%{_datadir}/licenses/%{name}/tinyasr-LICENSE
install -Dm644 %{_sourcedir}/NOTICE \
  %{buildroot}%{_datadir}/doc/%{name}/NOTICE
install -Dm644 %{_sourcedir}/THIRD-PARTY.txt \
  %{buildroot}%{_datadir}/doc/%{name}/THIRD-PARTY.txt

%files
%{_bindir}/arc-voice
%{_bindir}/arc-voice-toggle
%{_datadir}/applications/org.byret.ArcVoice.desktop
%{_datadir}/metainfo/org.byret.ArcVoice.metainfo.xml
%{_datadir}/icons/hicolor/64x64/apps/org.byret.ArcVoice.png
%license %{_datadir}/licenses/%{name}/LICENSE
%license %{_datadir}/licenses/%{name}/tinyasr-LICENSE
%doc %{_datadir}/doc/%{name}/NOTICE
%doc %{_datadir}/doc/%{name}/THIRD-PARTY.txt

%changelog
* Thu Dec 31 2026 ByReT (FqU) - 4.1.0-1
- Improve model setup, runtime installation, streaming and desktop integration.

* Wed Dec 30 2026 ByReT (FqU) - 4.0.0-1
- Initial v4 Rust + GTK4/Relm4 release for Linux Wayland
