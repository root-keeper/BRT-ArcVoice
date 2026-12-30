// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Build script: adds a dev-only rpath when `gtk4-layer-shell` comes from a non-system sysroot.

use std::env;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");
    println!("cargo:rerun-if-env-changed=PKG_CONFIG_LIBDIR");

    if env::var_os("CARGO_FEATURE_LAYER_SHELL").is_none() {
        return;
    }

    let Ok(output) = Command::new("pkg-config")
        .args(["--variable=libdir", "gtk4-layer-shell-0"])
        .output()
    else {
        return;
    };

    if !output.status.success() {
        return;
    }

    let libdir = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if libdir.is_empty()
        || libdir.starts_with("/usr/lib")
        || libdir.starts_with("/lib")
    {
        return;
    }

    // Only emit an rpath for local dev cache sysroots (e.g., Snapper-safe ~/.cache/...).
    // Distro builds linking against /usr/lib* emit zero custom rpath.
    println!("cargo:rustc-link-arg=-Wl,-rpath,{libdir}");
}
