// SPDX-License-Identifier: GPL-3.0-or-later

//! Adapt the pinned single-utterance GigaAM IR in memory. The exporter omitted
//! attention masking for batch size one. Length still masks the convolution
//! blocks, but padding without an attention mask can change the transcript.

use anyhow::{Context, Result, ensure};
use openvino::{Dimension, PartialShape};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd};
use std::path::Path;

pub(super) const MAX_FRAMES: usize = 2500;
const XML: &str = "v3_e2e_rnnt_encoder.xml";

/// Patch only a byte-identical copy of the validated graph. No heuristic
/// rewrites of custom exports or untrusted XML are allowed.
fn masked_xml(xml: &str) -> Result<Option<String>> {
    let manifest = crate::store::gigaam_v3_manifest();
    let spec = manifest
        .files
        .iter()
        .find(|f| f.name == XML)
        .context("missing encoder manifest")?;
    if xml.len() != spec.size as usize || hex::encode(Sha256::digest(xml.as_bytes())) != spec.digest
    {
        return Ok(None);
    }
    // /Less produces [1, encoded_frames] of valid key positions, broadcast
    // across heads and queries. The scalar zero at SDPA port 3 is a no-op.
    let mut result = String::with_capacity(xml.len() + 1024);
    let mut attention = false;
    let mut ids = Vec::new();
    let mut ports = 0;
    let mut edges = 0;
    for line in xml.split_inclusive('\n') {
        if line.contains("<layer ") {
            attention = line.contains("type=\"ScaledDotProductAttention\"");
            if attention {
                let (_, tail) = line.split_once("id=\"").context("missing attention id")?;
                ids.push(tail.split_once('"').context("invalid attention id")?.0);
            }
        }
        if attention && line.contains("<port id=\"3\" precision=\"FP32\" />") {
            result.push_str(
                "\t\t\t\t<port id=\"3\" precision=\"BOOL\"><dim>-1</dim><dim>-1</dim></port>\n",
            );
            ports += 1;
        } else if line.contains("to-port=\"3\"")
            && let Some((_, tail)) = line.split_once("to-layer=\"")
            && tail
                .split_once('"')
                .is_some_and(|(id, _)| ids.contains(&id))
        {
            // In the pinned IR only, node 203 is /Less. Preserve the existing
            // projections and all scaling constants on the fifth port.
            result.push_str("\t\t<edge from-layer=\"203\" from-port=\"2\" to-layer=\"");
            result.push_str(tail);
            edges += 1;
        } else {
            result.push_str(line);
        }
    }
    ensure!(
        ids.len() == 16 && ports == 16 && edges == 16,
        "incomplete GigaAM attention mask"
    );
    Ok(Some(result))
}

fn read_masked(core: &mut openvino::Core, xml: &str, weights: &Path) -> Result<openvino::Model> {
    // Keep weights file-backed for OpenVINO's size-optimized cache. A memfd
    // avoids a writable model directory or a second on-disk weight copy.
    // SAFETY: the name is NUL terminated. File owns the new descriptor below.
    let fd = unsafe { libc::memfd_create(c"arcvoice-gigaam.xml".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: memfd_create returned a new, exclusively owned descriptor.
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(xml.as_bytes())?;
    let mut model = core.read_model_from_file(
        &format!("/proc/self/fd/{}", file.as_raw_fd()),
        &weights.to_string_lossy(),
    )?;
    let features = PartialShape::new(
        3,
        &[
            Dimension::new(1, 1),
            Dimension::new(64, 64),
            Dimension::new(1, MAX_FRAMES as i64),
        ],
    )?;
    let lengths = PartialShape::new_static(1, &[1])?;
    model.reshape_by_port_indexes(&[(0, &features), (1, &lengths)])?;
    Ok(model)
}

pub(super) fn encoder(core: &mut openvino::Core, dir: &Path) -> Result<(openvino::Model, bool)> {
    let source = dir.join(XML);
    let weights = source.with_extension("bin");
    if source.metadata()?.len() <= 4 * 1024 * 1024
        && let Some(xml) = masked_xml(&fs::read_to_string(&source)?)?
    {
        match read_masked(core, &xml, &weights) {
            Ok(model) => return Ok((model, true)),
            Err(_) => log::warn!("Masked encoder unavailable, using exact GigaAM input lengths"),
        }
    }
    Ok((
        core.read_model_from_file(&source.to_string_lossy(), &weights.to_string_lossy())?,
        false,
    ))
}
