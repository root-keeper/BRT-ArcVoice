// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "support/runtime.rs"]
mod runtime;

use arc_voice::asr::openvino_rt::{discover_runtime, resolve_runtime_layout};
use arc_voice::config::XdgPaths;
use arc_voice::store::extract_archive_safe;
use flate2::{Compression, write::GzEncoder};
use std::fs;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::Path;
use tempfile::tempdir;

fn archive(path: &Path, build: impl FnOnce(&mut tar::Builder<Vec<u8>>)) {
    let mut tar = tar::Builder::new(Vec::new());
    build(&mut tar);
    let bytes = tar.into_inner().unwrap();
    let data = if path.extension().unwrap() == "gz" {
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(&bytes).unwrap();
        gz.finish().unwrap()
    } else {
        zstd::encode_all(bytes.as_slice(), 1).unwrap()
    };
    fs::write(path, data).unwrap();
}

fn entry(tar: &mut tar::Builder<Vec<u8>>, name: &str, data: &[u8]) {
    let mut hdr = tar::Header::new_gnu();
    hdr.set_mode(0o644);
    hdr.set_size(data.len() as u64);
    hdr.set_cksum();
    tar.append_data(&mut hdr, name, data).unwrap();
}

fn link(tar: &mut tar::Builder<Vec<u8>>, name: &str, target: &str, kind: tar::EntryType) {
    let mut hdr = tar::Header::new_gnu();
    hdr.set_entry_type(kind);
    hdr.set_size(0);
    hdr.set_mode(0o777);
    hdr.set_cksum();
    tar.append_link(&mut hdr, name, target).unwrap();
}

fn build_archive(path: &Path, intel: bool) -> &'static str {
    let wrapper = if intel {
        "openvino_genai_ubuntu24_2026.5.1.0_x86_64"
    } else {
        "openvino-genai-2026.5.1.0-linux-x86_64-trimmed"
    };
    let lib = if intel { "runtime/lib/intel64" } else { "lib" };
    let tbb = if intel {
        "runtime/3rdparty/tbb/lib"
    } else {
        "lib"
    };
    archive(path, |tar| {
        link(
            tar,
            &format!("{wrapper}/{lib}/libopenvino_c.so"),
            "libopenvino_c.so.2651",
            tar::EntryType::Symlink,
        );
        for file in runtime::LIBS {
            entry(tar, &format!("{wrapper}/{lib}/{file}"), &runtime::elf());
        }
        entry(
            tar,
            &format!("{wrapper}/{tbb}/libtbb.so.12"),
            &runtime::elf(),
        );
    });
    wrapper
}

#[test]
fn nested_official_and_compact_runtime_roundtrip() {
    for intel in [false, true] {
        let tmp = tempdir().unwrap();
        let mut xdg = XdgPaths::discover();
        xdg.runtime_dir_managed = tmp.path().join("Среда выполнения");
        let archive = tmp
            .path()
            .join(if intel { "rt.tar.gz" } else { "rt.tar.zst" });
        let wrapper = build_archive(&archive, intel);
        let outer = xdg.runtime_dir_managed.join("openvino-2026.5.1.0");
        extract_archive_safe(&archive, &outer).unwrap();
        let inner = outer.join(wrapper);
        let layout = discover_runtime(None, &xdg).expect("detect two wrappers");
        assert_eq!(layout.root, inner);
        for selected in [&xdg.runtime_dir_managed, &outer, &inner] {
            assert_eq!(resolve_runtime_layout(selected).as_ref(), Some(&layout));
        }
        assert_eq!(layout.tbb_dir.is_some(), intel);
        assert!(layout.lib_dir.join("libopenvino_c.so").is_file());
    }
}

#[test]
fn discovery_rejects_staging_unbounded_descent_and_external_children() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("runtime");
    for name in [
        ".extracting",
        "openvino-2026.partial",
        "openvino-a/openvino-b/openvino-c",
    ] {
        let lib = root.join(name).join("lib");
        runtime::write_runtime(&lib, &lib);
    }
    let external = tmp.path().join("external");
    runtime::write_runtime(&external, &external);
    symlink(&external, root.join("openvino-external")).unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.runtime_dir_managed = root.clone();
    assert!(discover_runtime(None, &xdg).is_none());
    symlink(&external, root.join("lib")).unwrap();
    assert!(resolve_runtime_layout(&root).is_none());
    assert!(resolve_runtime_layout(&root.join("openvino-external")).is_some());
}

#[test]
fn runtime_requires_gpu_and_core_dependencies_and_real_library_files() {
    let tmp = tempdir().unwrap();
    let lib = tmp.path().join("lib");
    runtime::write_runtime(&lib, &lib);
    let gpu = lib.join("libopenvino_intel_gpu_plugin.so");
    fs::remove_file(&gpu).unwrap();
    assert!(resolve_runtime_layout(tmp.path()).is_none());
    fs::write(&gpu, b"").unwrap();
    assert!(resolve_runtime_layout(tmp.path()).is_none());
    fs::write(&gpu, runtime::elf()).unwrap();
    assert!(resolve_runtime_layout(tmp.path()).is_some());
    fs::remove_file(lib.join("libopenvino.so.2651")).unwrap();
    assert!(resolve_runtime_layout(tmp.path()).is_none());
}

#[test]
fn hard_links_are_archive_relative_and_extraction_is_atomic() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("runtime.tar.gz");
    let dest = tmp.path().join("out");
    archive(&path, |tar| {
        entry(tar, "payload", b"ok");
        link(tar, "lib/link", "payload", tar::EntryType::Link);
    });
    extract_archive_safe(&path, &dest).unwrap();
    assert_eq!(fs::read(dest.join("lib/link")).unwrap(), b"ok");
    extract_archive_safe(&path, &dest).unwrap();
    archive(&path, |tar| {
        entry(tar, "payload", b"changed");
        link(tar, "lib/link", "../escape", tar::EntryType::Link);
    });
    assert!(extract_archive_safe(&path, &dest).is_err());
    assert_eq!(fs::read(dest.join("payload")).unwrap(), b"ok");
    let missing = tmp.path().join("missing");
    assert!(extract_archive_safe(&path, &missing).is_err());
    assert!(!missing.exists());
}

#[test]
fn invalid_archives_never_publish_or_follow_preexisting_links() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("runtime.tar.gz");
    let dest = tmp.path().join("out");
    archive(&path, |tar| {
        entry(tar, "payload", b"first");
        link(tar, "bad", "/tmp", tar::EntryType::Symlink);
    });
    assert!(extract_archive_safe(&path, &dest).is_err());
    assert!(!dest.exists());
    let other = tmp.path().join("original");
    fs::create_dir(&other).unwrap();
    symlink(&other, &dest).unwrap();
    archive(&path, |tar| entry(tar, "payload", b"modified"));
    assert!(extract_archive_safe(&path, &dest).is_err());
    assert!(!other.join("payload").exists());
    fs::remove_file(&dest).unwrap();
    let mut corrupt = fs::read(&path).unwrap();
    corrupt.truncate(corrupt.len() - 6);
    fs::write(&path, corrupt).unwrap();
    assert!(extract_archive_safe(&path, &dest).is_err());
    assert!(!dest.exists());
}

#[test]
#[ignore = "requires a trusted local OpenVINO archive and runtime"]
fn real_archive_detection_and_loading_preserve_host_environment() {
    let path = std::env::var_os("TEST_OV_ARCHIVE").expect("set TEST_OV_ARCHIVE");
    let tmp = tempdir().unwrap();
    let dest = tmp.path().join("openvino-2026.5.1.0");
    extract_archive_safe(Path::new(&path), &dest).unwrap();
    let inner = fs::read_dir(&dest).unwrap().next().unwrap().unwrap().path();
    let rt = resolve_runtime_layout(&inner).unwrap();
    let before = ["OPENVINO_INSTALL_DIR", "LD_LIBRARY_PATH"].map(std::env::var_os);
    arc_voice::asr::openvino_rt::ensure_runtime_loaded(&rt).unwrap();
    assert_eq!(
        before,
        ["OPENVINO_INSTALL_DIR", "LD_LIBRARY_PATH"].map(std::env::var_os)
    );
    let core = openvino::Core::new().unwrap();
    assert!(
        core.available_devices()
            .unwrap()
            .iter()
            .any(|d| d.to_string().starts_with("GPU"))
    );
    assert_eq!(resolve_runtime_layout(tmp.path()).unwrap(), rt);
}

#[test]
fn stale_saved_runtime_recovers_after_managed_install_and_restart() {
    use arc_voice::{config::AppConfig, controller::resolve_startup_plan};
    let temp = tempdir().unwrap();
    let mut xdg = XdgPaths::discover();
    xdg.config_dir = temp.path().join("config");
    xdg.models_dir = temp.path().join("models");
    xdg.runtime_dir_managed = temp.path().join("runtime");
    let external = temp.path().join("old");
    fs::create_dir(&external).unwrap();
    fs::write(external.join("user"), b"keep").unwrap();
    let cfg = AppConfig {
        custom_runtime_dir: Some(external.join("missing")),
        ..Default::default()
    };
    cfg.save_to_file(&xdg.config_file()).unwrap();
    assert!(resolve_startup_plan(&cfg, &xdg).runtime.is_none());
    let root = xdg.runtime_dir_managed.join("openvino-2026.5.1.0");
    let lib = root.join("lib");
    runtime::write_runtime(&lib, &lib);
    for prefs in [cfg, AppConfig::load_from_file(&xdg.config_file())] {
        assert_eq!(
            resolve_startup_plan(&prefs, &xdg).runtime.unwrap().root,
            root
        );
    }
    assert_eq!(fs::read(external.join("user")).unwrap(), b"keep");
    assert!(!external.join("missing").exists());
    let restored = external.join("missing/lib");
    runtime::write_runtime(&restored, &restored);
    let prefs = AppConfig::load_from_file(&xdg.config_file());
    assert_eq!(
        resolve_startup_plan(&prefs, &xdg).runtime.unwrap().lib_dir,
        restored
    );
}

#[test]
fn explicit_invalid_cli_runtime_reports_the_offending_flag() {
    let tmp = tempdir().unwrap();
    let audio = tmp.path().join("silence.wav");
    let mut writer = hound::WavWriter::create(
        &audio,
        hound::WavSpec {
            channels: 1,
            sample_rate: 16000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..16000 {
        writer.write_sample(0i16).unwrap();
    }
    writer.finalize().unwrap();
    let lib = tmp.path().join("arcvoice/runtime/lib");
    runtime::write_runtime(&lib, &lib);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_arc-voice"))
        .env_remove("ARCVOICE_RUNTIME_DIR")
        .env("XDG_DATA_HOME", tmp.path())
        .env("XDG_CONFIG_HOME", tmp.path())
        .args(["--transcribe", "gigaam-v3"])
        .arg(audio)
        .arg("--runtime-dir")
        .arg(tmp.path().join("missing"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("--runtime-dir") && error.contains("missing"),
        "{error}"
    );
}
