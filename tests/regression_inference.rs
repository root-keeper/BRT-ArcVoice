// SPDX-License-Identifier: GPL-3.0-or-later

//! Opt-in tests for local audio fixtures, without audio capture or desktop interaction.

use arc_voice::asr::{
    AsrBackend, ModelKind, StreamEvent, TranscribeRequest, openvino_rt::resolve_runtime_layout,
    whisper_backend::WhisperOpenVinoBackend,
};
use arc_voice::audio::{file_decode::decode_audio_file, vad::SileroVad};
use arc_voice::config::LanguageChoice;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn asset(name: &str) -> PathBuf {
    let path = PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name}")));
    assert!(path.is_absolute(), "expected an absolute path for {name}");
    path
}

fn live(backend: &mut dyn AsrBackend, pcm: &[f32], req: &TranscribeRequest) -> (String, f32) {
    let start = Instant::now();
    let mut stream = backend.start_stream(req).unwrap();
    let mut commits = Vec::new();
    let mut partial = None;
    for (index, chunk) in pcm.chunks(1600).enumerate() {
        for event in stream.push(chunk).unwrap() {
            match event {
                StreamEvent::Partial(text) if !text.is_empty() => {
                    partial.get_or_insert(((index + 1) * 100, start.elapsed()));
                }
                StreamEvent::Commit(text) => commits.push(text),
                _ => {}
            }
        }
    }
    let finish = Instant::now();
    for event in stream.finish().unwrap() {
        if let StreamEvent::Commit(text) = event {
            commits.push(text);
        }
    }
    let rtf = start.elapsed().as_secs_f32() * 16000.0 / pcm.len() as f32;
    println!(
        "Live RTF {rtf:.4}, first partial (input ms, compute) {partial:?}, finish {:?}, {} commits",
        finish.elapsed(),
        commits.len()
    );
    (commits.join(" "), rtf)
}

#[test]
#[ignore = "requires Intel Arc, Whisper Turbo, a trusted runtime and VAD"]
fn whisper_silence_and_quiet_speech() {
    let req = TranscribeRequest {
        language: LanguageChoice::Russian,
        ..Default::default()
    };
    let rt = resolve_runtime_layout(&asset("TEST_ASR_RUNTIME")).unwrap();
    let mut model = WhisperOpenVinoBackend::load(
        ModelKind::WhisperLargeV3Turbo,
        &asset("TEST_TURBO_MODEL"),
        &asset("TEST_ASR_CACHE").join("whisper-turbo"),
        &rt,
    )
    .unwrap();
    let speech = decode_audio_file(&asset("TEST_ASR_RU"))
        .unwrap()
        .iter()
        .map(|x| x * 0.1)
        .collect::<Vec<_>>();
    let silence = vec![0.0; 32000];
    for vad in [
        None,
        Some(Arc::new(
            SileroVad::from_file(&asset("TEST_ASR_VAD")).unwrap(),
        )),
    ] {
        model.set_vad(vad);
        assert!(
            model
                .transcribe_batch(&silence, &req)
                .unwrap()
                .text
                .is_empty()
        );
        assert_eq!(live(&mut model, &silence, &req).0, "");
        for text in [
            model.transcribe_batch(&speech, &req).unwrap().text,
            live(&mut model, &speech, &req).0,
        ] {
            assert!(
                text.contains("похвал") && text.contains("лукоморья"),
                "{text}"
            );
        }
    }
}
