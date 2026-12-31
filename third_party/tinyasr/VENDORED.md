# Vendored `tinyasr`

- **Upstream repository:** https://github.com/dkaraush/tinyasr
- **Pinned commit:** `c2e03f26` (full hash prefix `c2e03f2`)
- **API version:** `10`
- **License:** `Apache-2.0` (preserved verbatim in `LICENSE`)
- **Contents:** Only pure-Rust `src/`, C headers `include/`, `Cargo.toml`, `LICENSE`, and `README.md` (~832 KiB). The upstream `models/` directory (~3.3 GB of pre-committed model weights), `web/`, and benchmark artifacts are intentionally excluded.
- **Local modifications:** `Cargo.toml` sets `crate-type = ["rlib"]` and drops `[profile.release]` (ignored in non-root crates) to avoid Cargo warnings.
- ArcVoice adds an opt-in append-only mode in `src/session.rs` to trim idle audio, bound turns without viable cuts and skip retaining committed words for a final replacement. Batch and the default upstream streaming behavior are unchanged.
- In `src/model.rs` the NUL-terminated language string is stored only with the `c-api` feature, its sole consumer.
- **Future plan:** Replace with a crates.io dependency once upstream publishes `tinyasr 0.2.0` (API v10+).
