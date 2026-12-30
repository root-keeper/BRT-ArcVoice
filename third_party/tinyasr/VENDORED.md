# Vendored `tinyasr`

- **Upstream repository:** https://github.com/dkaraush/tinyasr
- **Pinned commit:** `c2e03f26` (full hash prefix `c2e03f2`)
- **API version:** `10`
- **License:** `Apache-2.0` (preserved verbatim in `LICENSE`)
- **Contents:** Only pure-Rust `src/`, C headers `include/`, `Cargo.toml`, `LICENSE`, and `README.md` (~832 KiB). The upstream `models/` directory (~3.3 GB of pre-committed model weights), `web/`, and benchmark artifacts are intentionally excluded.
- **Local modifications:** `Cargo.toml` sets `crate-type = ["rlib"]` and drops `[profile.release]` (ignored in non-root crates) to avoid Cargo warnings.
- **Future plan:** Replace with a crates.io dependency once upstream publishes `tinyasr 0.2.0` (API v10+).
