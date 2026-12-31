// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! On-demand OpenVINO + GenAI C/C++ runtime discovery, `dlopen` preloading, and cold-compile isolation.

use crate::config::{AppConfig, XdgPaths};
use anyhow::{Context, Result};
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Resolved directory layout for an OpenVINO GenAI C/C++ runtime installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenVinoRuntimePaths {
    pub root: PathBuf,
    pub lib_dir: PathBuf,
    pub tbb_dir: Option<PathBuf>,
}

/// Stored `dlopen` handles kept alive for the lifetime of the process.
struct PreloadedHandles(#[allow(dead_code)] Vec<usize>);

static PRELOAD_STATE: OnceLock<std::result::Result<PreloadedHandles, String>> = OnceLock::new();

/// Required by the GenAI C API, IR reader, tokenizer and Intel GPU path in both distributions.
const LIBRARIES: &[&str] = &[
    "libopenvino_c.so",
    "libopenvino_genai_c.so",
    "libopenvino.so",
    "libopenvino_genai.so",
    "libopenvino_ir_frontend.so",
    "libopenvino_gguf_frontend.so",
    "libopenvino_tokenizers.so",
    "libopenvino_intel_gpu_plugin.so",
];

pub fn is_valid_lib_dir(dir: &Path) -> bool {
    dir.is_dir()
        && LIBRARIES
            .iter()
            .all(|name| find_library_file(dir, name).is_some())
}

fn directory_below(root: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = root.to_path_buf();
    for part in Path::new(relative) {
        path.push(part);
        if !path.symlink_metadata().ok()?.is_dir() {
            return None;
        }
    }
    Some(path)
}

fn direct_layout(root: &Path) -> Option<OpenVinoRuntimePaths> {
    for subdir in ["runtime/lib/intel64", "lib", ""] {
        let Some(lib_dir) = directory_below(root, subdir) else {
            continue;
        };
        if !is_valid_lib_dir(&lib_dir) {
            continue;
        }
        let tbb_dir = if subdir == "runtime/lib/intel64" {
            directory_below(root, "runtime/3rdparty/tbb/lib")
        } else {
            None
        };
        if find_library_file(tbb_dir.as_deref().unwrap_or(&lib_dir), "libtbb.so.12").is_some() {
            return Some(OpenVinoRuntimePaths {
                root: root.to_owned(),
                lib_dir,
                tbb_dir,
            });
        }
    }
    None
}

/// Only descend through OpenVINO wrappers or one unambiguous directory, never
/// through staging areas or directory links. A user-selected root may be a link.
fn search_layout(root: &Path, depth: u8, budget: &mut usize) -> Option<OpenVinoRuntimePaths> {
    *budget = budget.checked_sub(1)?;
    if let Some(paths) = direct_layout(root) {
        return Some(paths);
    }
    if depth == 0 {
        return None;
    }
    let mut dirs = Vec::new();
    for (i, entry) in fs::read_dir(root).ok()?.enumerate() {
        if i >= 128 {
            return None;
        }
        let entry = entry.ok()?;
        if !entry.file_type().ok()?.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with('.') && !name.ends_with(".partial") && !name.ends_with(".extracting") {
            dirs.push(entry.path());
        }
    }
    if dirs.len() != 1 {
        dirs.retain(|p| {
            p.file_name()
                .is_some_and(|n| n.as_bytes().starts_with(b"openvino"))
        });
    }
    dirs.sort_unstable();
    dirs.into_iter()
        .rev()
        .find_map(|dir| search_layout(&dir, depth - 1, budget))
}

/// Accept direct libraries, Intel and compact layouts and up to two version/archive wrappers.
pub fn resolve_runtime_layout(root: &Path) -> Option<OpenVinoRuntimePaths> {
    if !root.is_absolute() || !root.is_dir() {
        return None;
    }
    let mut budget = 32;
    search_layout(root, 2, &mut budget)
}

/// Managed installs follow the selected storage, independently of local imports.
pub fn runtime_storage(cfg: &AppConfig, xdg: &XdgPaths) -> PathBuf {
    cfg.custom_models_dir
        .as_ref()
        .map(|root| root.join("runtime"))
        .unwrap_or_else(|| xdg.runtime_dir_managed.clone())
}

pub struct RuntimeSelection {
    pub runtime: Option<OpenVinoRuntimePaths>,
    pub stale_preference: bool,
}

fn probe(path: &Path, source: &str) -> Option<OpenVinoRuntimePaths> {
    let result = resolve_runtime_layout(path);
    let status = if result.is_some() {
        "complete"
    } else if !path.is_absolute() {
        "relative path rejected"
    } else if !path.is_dir() {
        "missing or inaccessible"
    } else {
        "incomplete, check GenAI, Core, TBB and Intel GPU libraries"
    };
    log::info!("OpenVINO runtime probe source={source} status={status}");
    result
}

/// A removable drive can return later. Preserve its preference until explicitly reset.
pub fn select_runtime(cfg: &AppConfig, xdg: &XdgPaths) -> RuntimeSelection {
    if let Some(path) = cfg.custom_runtime_dir.as_deref() {
        if let Some(runtime) = probe(path, "custom") {
            return RuntimeSelection {
                runtime: Some(runtime),
                stale_preference: false,
            };
        }
        log::warn!("Saved OpenVINO folder unavailable or incomplete, checking managed storage");
    }
    let storage = runtime_storage(cfg, xdg);
    let runtime = probe(
        &storage,
        if cfg.custom_models_dir.is_some() {
            "storage"
        } else {
            "managed"
        },
    )
    .or_else(|| {
        if storage != xdg.runtime_dir_managed {
            discover_runtime(None, xdg)
        } else {
            None
        }
    });
    RuntimeSelection {
        runtime,
        stale_preference: cfg.custom_runtime_dir.is_some(),
    }
}

/// Explicit command-line and worker paths must never select a different runtime.
pub fn require_runtime(
    explicit: Option<&Path>,
    cfg: &AppConfig,
    xdg: &XdgPaths,
) -> Result<OpenVinoRuntimePaths> {
    if let Some(path) = explicit {
        return resolve_runtime_layout(path).with_context(|| format!(
            "Invalid --runtime-dir {}. Select an absolute folder with a complete OpenVINO GenAI runtime.", path.display()
        ));
    }
    let selection = select_runtime(cfg, xdg);
    if selection.stale_preference {
        eprintln!("Saved OpenVINO folder unavailable. Checking managed storage.");
    }
    selection
        .runtime
        .context("OpenVINO runtime unavailable. Install it in Models or pass --runtime-dir.")
}

pub fn discover_runtime(custom_dir: Option<&Path>, xdg: &XdgPaths) -> Option<OpenVinoRuntimePaths> {
    let dir = custom_dir.unwrap_or(&xdg.runtime_dir_managed);
    probe(
        dir,
        if custom_dir.is_some() {
            "explicit"
        } else {
            "managed"
        },
    )
}

/// Avoid executing code during discovery. Require a local regular ELF64 x86-64
/// shared object, including when a SONAME refers to a versioned sibling.
fn is_library(path: &Path) -> bool {
    use std::io::Read;
    let Ok(meta) = path.symlink_metadata() else {
        return false;
    };
    if meta.is_symlink() {
        let Ok(resolved) = path.canonicalize() else {
            return false;
        };
        if path.parent().and_then(|p| p.canonicalize().ok()).as_deref() != resolved.parent()
            || !resolved.is_file()
        {
            return false;
        }
    } else if !meta.is_file() || meta.len() < 64 {
        return false;
    }
    let mut header = [0; 64];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && &header[..7] == b"\x7fELF\x02\x01\x01"
        && header[16..20] == [3, 0, 62, 0]
}

fn find_library_file(dir: &Path, exact_name: &str) -> Option<PathBuf> {
    let direct = dir.join(exact_name);
    if direct.symlink_metadata().is_ok() {
        return is_library(&direct).then_some(direct);
    }
    let prefix = format!("{exact_name}.");
    let mut matches = Vec::new();
    for (i, entry) in fs::read_dir(dir).ok()?.enumerate() {
        if i >= 256 {
            return None;
        }
        let entry = entry.ok()?;
        let name = entry.file_name();
        if name
            .to_str()
            .and_then(|s| s.strip_prefix(&prefix))
            .is_some_and(|suffix| {
                suffix
                    .split('.')
                    .all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
            })
            && is_library(&entry.path())
        {
            matches.push(entry.path());
        }
    }
    matches.sort_unstable();
    matches.into_iter().min_by_key(|p| p.as_os_str().len())
}

/// Preload OpenVINO + GenAI `.so` libraries in dependency order with `RTLD_NOW | RTLD_GLOBAL`
/// and bind both C APIs to the selected files without mutating process-wide environment variables.
pub fn ensure_runtime_loaded(paths: &OpenVinoRuntimePaths) -> Result<()> {
    let res = PRELOAD_STATE.get_or_init(|| preload_once(paths).map_err(|e| format!("{e:#}")));
    match res {
        Ok(_) => Ok(()),
        Err(msg) => anyhow::bail!("OpenVINO runtime load failed: {msg}"),
    }
}

fn preload_once(paths: &OpenVinoRuntimePaths) -> Result<PreloadedHandles> {
    // Topological dependency order matching `readelf -d` findings from Phase 0.
    // Necessary because official Intel `.so` archives ship without RUNPATH=$ORIGIN.
    let load_order: &[(&str, bool)] = &[
        ("libtbb.so.12", false),
        ("libopenvino.so", true),
        ("libopenvino_c.so", true),
        ("libopenvino_ir_frontend.so", false),
        ("libopenvino_gguf_frontend.so", false),
        ("libopenvino_tokenizers.so", false),
        ("libopenvino_genai.so", true),
        ("libopenvino_genai_c.so", true),
    ];

    let mut handles = Vec::new();
    for &(lib_name, required) in load_order {
        let mut found = find_library_file(&paths.lib_dir, lib_name);
        if found.is_none() {
            if let Some(tbb_dir) = &paths.tbb_dir {
                found = find_library_file(tbb_dir, lib_name);
            }
        }
        let Some(lib_path) = found else {
            if required {
                anyhow::bail!(
                    "required OpenVINO library {lib_name} not found in {}",
                    paths.lib_dir.display()
                );
            }
            continue;
        };

        let c_path = CString::new(lib_path.as_os_str().as_bytes())
            .with_context(|| format!("invalid library path {}", lib_path.display()))?;
        // SAFETY: dlopen with valid NUL-terminated path and RTLD_NOW | RTLD_GLOBAL.
        let handle = unsafe { libc::dlopen(c_path.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
        if handle.is_null() {
            // SAFETY: dlerror returns a static/thread-local C string after a failed dlopen.
            let err_msg = unsafe {
                let ptr = libc::dlerror();
                if ptr.is_null() {
                    "unknown dlopen error".to_string()
                } else {
                    std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned()
                }
            };
            anyhow::bail!("dlopen({}) failed: {err_msg}", lib_path.display());
        }
        handles.push(handle as usize);
    }

    let api = |name| {
        find_library_file(&paths.lib_dir, name)
            .with_context(|| format!("missing OpenVINO API {name}"))
    };
    openvino_sys::library::load_from(api("libopenvino_c.so")?).map_err(anyhow::Error::msg)?;
    openvino_genai::load_from(api("libopenvino_genai_c.so")?).map_err(anyhow::Error::msg)?;

    log::info!("OpenVINO runtime loaded ({} libraries)", handles.len());
    Ok(PreloadedHandles(handles))
}

/// Run an isolated headless `--precompile` subprocess to populate a model's GPU shader cache
/// without exposing the live UI process to cold GPU compilation transitions.
pub fn run_precompile_subprocess(
    exe_path: &Path,
    model_id: &str,
    model_dir: &Path,
    cache_dir: &Path,
    runtime_dir: &Path,
) -> Result<()> {
    fs::create_dir_all(cache_dir)
        .with_context(|| format!("create cache dir {}", cache_dir.display()))?;

    let status = Command::new(exe_path)
        .args(["--precompile", model_id, "--model-dir"])
        .arg(model_dir)
        .arg("--cache-dir")
        .arg(cache_dir)
        .arg("--runtime-dir")
        .arg(runtime_dir)
        .stdout(std::process::Stdio::null())
        .status()
        .with_context(|| format!("spawn precompile subprocess {}", exe_path.display()))?;

    if !status.success() {
        anyhow::bail!("precompile subprocess failed for {model_id} with status {status}");
    }
    Ok(())
}
