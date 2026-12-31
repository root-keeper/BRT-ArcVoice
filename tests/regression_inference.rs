// SPDX-License-Identifier: GPL-3.0-or-later

//! Opt-in tests for local audio fixtures, without audio capture or desktop interaction.

use arc_voice::asr::{
    AsrBackend, ModelKind, StreamEvent, TranscribeRequest, gigaam_backend::GigaAmOpenVinoBackend,
    openvino_rt::resolve_runtime_layout, whisper_backend::WhisperOpenVinoBackend,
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

#[test]
#[ignore = "requires Intel Arc, a trusted runtime and the reference Russian clip"]
fn gigaam_cold_stream_and_cache() {
    let root = asset("TEST_ASR_CACHE");
    let temp = tempfile::tempdir_in(root).unwrap();
    let cache = temp.path().join("gigaam-v3");
    let pcm = decode_audio_file(&asset("TEST_ASR_RU")).unwrap();
    let rt = resolve_runtime_layout(&asset("TEST_ASR_RUNTIME")).unwrap();
    let start = Instant::now();
    let mut model =
        GigaAmOpenVinoBackend::load(&asset("TEST_GIGA_MODEL"), &cache, None, &rt).unwrap();
    println!("Load {:?}", start.elapsed());
    let req = TranscribeRequest::default();
    let (cold, cold_rtf) = live(&mut model, &pcm, &req);
    let (warm, warm_rtf) = live(&mut model, &pcm, &req);
    assert_eq!(cold, warm);
    let reference = "Ничьих не требуя похвал, Счастлив уж я надеждой сладкой, Что дева с трепетом любви Посмотрит, может быть, украдкой На песни грешные мои. У лукоморья дуб зелёный.";
    assert_eq!(cold.to_lowercase(), reference.to_lowercase());
    assert_eq!(model.transcribe_batch(&pcm, &req).unwrap().text, reference);
    let peak = cache.read_dir().unwrap().count();
    println!("Temporary compiler files and graphs while loaded: {peak}");
    assert!(peak < 64, "per-window recompilation detected");
    for length in [16000, 80000] {
        assert!(
            !model
                .transcribe_batch(&pcm[..length], &req)
                .unwrap()
                .text
                .is_empty()
        );
    }
    let long = [pcm.as_slice(), &[0.0; 16000], pcm.as_slice()].concat();
    let repeated = model.transcribe_batch(&long, &req).unwrap().text;
    assert_eq!(repeated.matches("похвал").count(), 2, "{repeated}");
    drop(model);
    let files: Vec<_> = cache
        .read_dir()
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .collect();
    println!("{} files, {} bytes", files.len(), files.iter().sum::<u64>());
    assert!(cold_rtf < 0.9 && warm_rtf < 0.9);
    assert!(files.len() <= 20, "too many persistent cache files");
    let start = Instant::now();
    let mut model =
        GigaAmOpenVinoBackend::load(&asset("TEST_GIGA_MODEL"), &cache, None, &rt).unwrap();
    println!("Reload after pruning {:?}", start.elapsed());
    assert_eq!(model.transcribe_batch(&pcm, &req).unwrap().text, reference);
}

#[test]
#[ignore = "requires Intel Arc and both Whisper variants"]
fn compact_whisper_caches_reload_real_speech() {
    let rt = resolve_runtime_layout(&asset("TEST_ASR_RUNTIME")).unwrap();
    let audio = decode_audio_file(&asset("TEST_ASR_RU")).unwrap();
    for (model, key) in [
        (ModelKind::WhisperLargeV3Turbo, "TEST_TURBO_MODEL"),
        (ModelKind::WhisperLargeV3, "TEST_LARGE_MODEL"),
    ] {
        let cache = asset("TEST_ASR_CACHE").join(model.id());
        for attempt in 1..=2 {
            let start = Instant::now();
            let mut backend =
                WhisperOpenVinoBackend::load(model.clone(), &asset(key), &cache, &rt).unwrap();
            let loaded = start.elapsed();
            let result = backend
                .transcribe_batch(&audio, &TranscribeRequest::default())
                .unwrap();
            assert!(result.text.contains("похвал") && result.text.contains("лукоморья"));
            drop(backend);
            let bytes: u64 = cache
                .read_dir()
                .unwrap()
                .map(|e| e.unwrap().metadata().unwrap().len())
                .sum();
            println!(
                "{} attempt {attempt} load {loaded:?}, cache {bytes} bytes",
                model.id()
            );
            assert!(bytes > 0 && bytes < 512 * 1024 * 1024);
        }
    }
}

fn rss_kib() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status
        .lines()
        .find(|line| line.starts_with("VmRSS:"))
        .unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

#[test]
#[ignore = "requires an en-ru-uk TinyASR pack and Russian fixture, run without concurrent tests"]
fn tinyasr_long_silence_releases_pcm_and_preserves_speech() {
    let dir = asset("TEST_TINY_MODEL");
    let mut model = arc_voice::asr::tinyasr_backend::TinyAsrBackend::load(
        "en-ru-uk",
        &dir.join("en-ru-uk.tzf"),
        &dir.join("silero_vad.onnx"),
        Some(&dir.join("tinylid.bin")),
        Some(&dir.join("tinypar.tpar")),
        3,
    )
    .unwrap();
    let req = TranscribeRequest {
        language: LanguageChoice::Russian,
        ..Default::default()
    };
    let speech = decode_audio_file(&asset("TEST_ASR_RU")).unwrap();
    let mut stream = model.start_stream(&req).unwrap();
    let mut base = 0;
    let mut peak = 0;
    let mut commits = Vec::new();
    let start = Instant::now();
    for second in 1..=300 {
        for _ in 0..10 {
            for event in stream.push(&[0.0; 1600]).unwrap() {
                if let StreamEvent::Commit(text) = event {
                    panic!("unexpected silence commit ({} bytes)", text.len());
                }
            }
        }
        if second % 30 == 0 {
            let rss = rss_kib();
            if base == 0 {
                base = rss;
            }
            peak = peak.max(rss);
            println!(
                "{second} s silence after {:?}, RSS {rss} KiB",
                start.elapsed()
            );
        }
    }
    for chunk in speech.chunks(1600) {
        commits.extend(stream.push(chunk).unwrap());
    }
    commits.extend(stream.finish().unwrap());
    let text = commits
        .into_iter()
        .filter_map(|e| match e {
            StreamEvent::Commit(t) => Some(t),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    assert_eq!(text.matches("похвал").count(), 1);
    assert_eq!(text.matches("лукомор").count(), 1);
    assert!(peak <= base + 8192, "RSS grew by {} KiB", peak - base);
}
