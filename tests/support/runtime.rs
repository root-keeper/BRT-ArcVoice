// SPDX-License-Identifier: GPL-3.0-or-later
//! Structural fixtures only. Hardware tests load the actual shared objects.

use std::{fs, path::Path};

pub const LIBS: &[&str] = &[
    "libopenvino.so.2651",
    "libopenvino_c.so.2651",
    "libopenvino_genai.so.2651",
    "libopenvino_genai_c.so.2651",
    "libopenvino_intel_gpu_plugin.so",
    "libopenvino_ir_frontend.so.2651",
    "libopenvino_gguf_frontend.so.2651",
    "libopenvino_tokenizers.so",
];

pub fn elf() -> [u8; 64] {
    let mut data = [0; 64];
    data[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    data[16..20].copy_from_slice(&[3, 0, 62, 0]);
    data
}

pub fn write_runtime(lib: &Path, tbb: &Path) {
    fs::create_dir_all(lib).unwrap();
    fs::create_dir_all(tbb).unwrap();
    for file in LIBS {
        fs::write(lib.join(file), elf()).unwrap();
    }
    fs::write(tbb.join("libtbb.so.12"), elf()).unwrap();
}
