// SPDX-License-Identifier: GPL-3.0-or-later

use std::{fs, path::Path};

pub fn whisper(dir: &Path, layers: u8) {
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("config.json"),
        format!(r#"{{"decoder_layers":{layers}}}"#),
    )
    .unwrap();
    for file in [
        "generation_config.json",
        "preprocessor_config.json",
        "tokenizer_config.json",
    ] {
        fs::write(dir.join(file), "{}").unwrap();
    }
    for stem in ["encoder_model", "decoder_model", "tokenizer", "detokenizer"] {
        for ext in ["xml", "bin"] {
            fs::write(dir.join(format!("openvino_{stem}.{ext}")), b"x").unwrap();
        }
    }
}

pub fn gigaam(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    for stem in ["encoder", "decoder", "joint"] {
        for ext in ["xml", "bin"] {
            fs::write(dir.join(format!("v3_e2e_rnnt_{stem}.{ext}")), b"x").unwrap();
        }
    }
    fs::write(dir.join("tokenizer.model"), b"x").unwrap();
}
