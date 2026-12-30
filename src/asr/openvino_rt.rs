// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! On-demand OpenVINO + GenAI C/C++ runtime discovery, `dlopen` preloading, and cold-compile isolation.

use crate::config::XdgPaths;
use anyhow::{Context, Result};
use std::env;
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

/// Check whether `dir` contains the required OpenVINO Core and GenAI C API shared libraries.
pub fn is_valid_lib_dir(dir: &Path) -> bool {
    let has_c = find_library_file(dir, "libopenvino_c.so").is_some();
    let has_genai_c = find_library_file(dir, "libopenvino_genai_c.so").is_some();
    has_c && has_genai_c
}

/// Resolve OpenVINO runtime layout from `root`, supporting both official Intel archives and flat trimmed layouts.
pub fn resolve_runtime_layout(root: &Path) -> Option<OpenVinoRuntimePaths> {
    if !root.is_dir() {
        return None;
    }

    // Layout 1: official Intel archive (<root>/runtime/lib/intel64 + <root>/runtime/3rdparty/tbb/lib).
    let intel_lib = root.join("runtime/lib/intel64");
    if is_valid_lib_dir(&intel_lib) {
        let tbb = root.join("runtime/3rdparty/tbb/lib");
        let tbb_dir = tbb.is_dir().then_some(tbb);
        return Some(OpenVinoRuntimePaths {
            root: root.to_path_buf(),
            lib_dir: intel_lib,
            tbb_dir,
        });
    }

    // Layout 2: flat trimmed archive (<root>/lib).
    let flat_lib = root.join("lib");
    if is_valid_lib_dir(&flat_lib) {
        return Some(OpenVinoRuntimePaths {
            root: root.to_path_buf(),
            lib_dir: flat_lib,
            tbb_dir: None,
        });
    }

    // Layout 3: libraries placed directly in <root>.
    if is_valid_lib_dir(root) {
        return Some(OpenVinoRuntimePaths {
            root: root.to_path_buf(),
            lib_dir: root.to_path_buf(),
            tbb_dir: None,
        });
    }

    None
}

/// Discover an installed OpenVINO runtime using explicit override, `ARCVOICE_RUNTIME_DIR`, or managed storage.
pub fn discover_runtime(custom_dir: Option<&Path>, xdg: &XdgPaths) -> Option<OpenVinoRuntimePaths> {
    if let Some(dir) = custom_dir {
        if let Some(layout) = resolve_runtime_layout(dir) {
            return Some(layout);
        }
    }

    if let Some(layout) = resolve_runtime_layout(&xdg.runtime_dir_managed) {
        return Some(layout);
    }

    if let Ok(entries) = fs::read_dir(&xdg.runtime_dir_managed) {
        let mut candidates: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_dir())
            .collect();
        candidates.sort();
        candidates.reverse();
        for cand in candidates {
            if let Some(layout) = resolve_runtime_layout(&cand) {
                return Some(layout);
            }
        }
    }

    None
}

/// Find a shared library by exact name or versioned SONAME prefix inside `dir`.
fn find_library_file(dir: &Path, exact_name: &str) -> Option<PathBuf> {
    let direct = dir.join(exact_name);
    if direct.exists() {
        return Some(direct);
    }

    let entries = fs::read_dir(dir).ok()?;
    let prefix = format!("{exact_name}.");
    let mut matches: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .collect();
    matches.sort();
    // Prefer the shortest versioned symlink (e.g. `.so.2651` over `.so.2026.5.1`).
    matches.into_iter().min_by_key(|p| {
        p.file_name()
            .map_or(usize::MAX, |n| n.as_bytes().len())
    })
}

/// Preload OpenVINO + GenAI `.so` libraries in dependency order with `RTLD_NOW | RTLD_GLOBAL`
/// and configure process env vars so `openvino-finder` works even when `LD_LIBRARY_PATH` was unset.
pub fn ensure_runtime_loaded(paths: &OpenVinoRuntimePaths) -> Result<()> {
    let res = PRELOAD_STATE.get_or_init(|| preload_once(paths).map_err(|e| format!("{e:#}")));
    match res {
        Ok(_) => Ok(()),
        Err(msg) => anyhow::bail!("OpenVINO runtime load failed: {msg}"),
    }
}

fn preload_once(paths: &OpenVinoRuntimePaths) -> Result<PreloadedHandles> {
    // Build LD_LIBRARY_PATH including lib_dir and optional tbb_dir so any transitive loader lookup succeeds.
    let mut search_dirs = vec![paths.lib_dir.clone()];
    if let Some(tbb) = &paths.tbb_dir {
        search_dirs.push(tbb.clone());
    }
    if let Some(existing) = env::var_os("LD_LIBRARY_PATH") {
        for part in env::split_paths(&existing) {
            if !search_dirs.iter().any(|d| d == &part) {
                search_dirs.push(part);
            }
        }
    }
    let joined = env::join_paths(&search_dirs).context("join LD_LIBRARY_PATH")?;

    // SAFETY: called once inside OnceLock before spawning OpenVINO worker lookups.
    unsafe {
        env::set_var("LD_LIBRARY_PATH", &joined);
        env::set_var("OPENVINO_INSTALL_DIR", &paths.root);
    }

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
        log::debug!("preloaded OpenVINO library {}", lib_path.display());
    }

    log::info!(
        "OpenVINO runtime loaded from {} ({} libraries)",
        paths.lib_dir.display(),
        handles.len()
    );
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
