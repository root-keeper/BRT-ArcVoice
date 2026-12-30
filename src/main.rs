// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! ArcVoice v4 CLI entry point (Phase 1 core engine; GTK4/Relm4 UI attaches here in Phase 2).

use anyhow::{Context, Result};
use arc_voice::asr::gigaam_backend::GigaAmOpenVinoBackend;
use arc_voice::asr::openvino_rt::discover_runtime;
use arc_voice::asr::tinyasr_backend::TinyAsrBackend;
use arc_voice::asr::whisper_backend::WhisperOpenVinoBackend;
use arc_voice::asr::{AsrBackend, ModelKind, TranscribeRequest};
use arc_voice::audio::capture::list_sources;
use arc_voice::audio::file_decode::decode_audio_file;
use arc_voice::audio::vad::SileroVad;
use arc_voice::config::{LanguageChoice, XdgPaths};
use arc_voice::ipc::{IpcCommand, send_command};
use arc_voice::store::hf_catalog::{fetch_catalog, search_packs};
use std::env;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    let invoked_as_toggle = args
        .first()
        .and_then(|s| Path::new(s).file_name())
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "arc-voice-toggle");

    let xdg = XdgPaths::discover();

    if invoked_as_toggle && args.len() == 1 {
        let reply = send_command(&xdg.ipc_socket(), IpcCommand::Toggle, Duration::from_millis(1500))?;
        println!("{reply}");
        return Ok(());
    }

    let Some(cmd) = args.get(1).map(String::as_str) else {
        print_usage();
        return Ok(());
    };

    match cmd {
        "--toggle" => ipc_cli(&xdg, IpcCommand::Toggle),
        "--start" => ipc_cli(&xdg, IpcCommand::Start),
        "--stop" => ipc_cli(&xdg, IpcCommand::Stop),
        "--cancel" => ipc_cli(&xdg, IpcCommand::Cancel),
        "--show" => ipc_cli(&xdg, IpcCommand::Show),
        "--status" => ipc_cli(&xdg, IpcCommand::Status),
        "--quit" => ipc_cli(&xdg, IpcCommand::Quit),
        "--list-mics" => {
            let mics = list_sources()?;
            for m in mics {
                println!("{}\t{}", m.name, m.description);
            }
            Ok(())
        }
        "--search-tinyasr" => {
            let query = args.get(2).map(String::as_str).unwrap_or("");
            let catalog = fetch_catalog()?;
            for pack in search_packs(&catalog, query) {
                println!(
                    "{}\t{:.1} MiB\t{}",
                    pack.pack_id,
                    pack.size_bytes as f64 / 1_048_576.0,
                    pack.display_name
                );
            }
            Ok(())
        }
        "--precompile" => {
            let model_id = args.get(2).context("missing model id for --precompile")?;
            let model_dir = flag_value(&args, "--model-dir")
                .map(PathBuf::from)
                .context("missing --model-dir")?;
            let cache_dir = flag_value(&args, "--cache-dir")
                .map(PathBuf::from)
                .context("missing --cache-dir")?;
            let runtime_override = flag_value(&args, "--runtime-dir").map(PathBuf::from);
            let runtime = discover_runtime(runtime_override.as_deref(), &xdg)
                .context("OpenVINO runtime not found (pass --runtime-dir or set ARCVOICE_RUNTIME_DIR)")?;

            let kind = ModelKind::from_id(model_id)?;
            match kind {
                ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 => {
                    let _ = WhisperOpenVinoBackend::load(kind, &model_dir, &cache_dir, &runtime)?;
                }
                ModelKind::GigaAmV3E2eRnnt => {
                    let _ = GigaAmOpenVinoBackend::load(&model_dir, &cache_dir, None, &runtime)?;
                }
                ModelKind::TinyAsr { .. } => {
                    anyhow::bail!("TinyASR runs on CPU and does not require GPU precompilation");
                }
            }
            println!("precompile-ok:{model_id}");
            Ok(())
        }
        "--transcribe" => {
            let model_id = args.get(2).context("missing model id for --transcribe")?;
            let audio_path = PathBuf::from(args.get(3).context("missing audio path for --transcribe")?);
            let lang = flag_value(&args, "--lang")
                .map(LanguageChoice::from_token)
                .unwrap_or(LanguageChoice::Auto);
            let model_dir = flag_value(&args, "--model-dir").map(PathBuf::from);
            let runtime_override = flag_value(&args, "--runtime-dir").map(PathBuf::from);

            let pcm = decode_audio_file(&audio_path)?;
            let kind = ModelKind::from_id(model_id)?;
            let req = TranscribeRequest {
                language: lang,
                context_phrases: Vec::new(),
            };

            let mut backend: Box<dyn AsrBackend> = match kind {
                ModelKind::TinyAsr { pack_id } => {
                    let dir = model_dir.unwrap_or_else(|| xdg.models_dir.join("tinyasr"));
                    let tzf = dir.join(format!("{pack_id}.tzf"));
                    let vad = dir.join("silero_vad.onnx");
                    let lid = dir.join("tinylid.bin");
                    let para = dir.join("tinypar.tpar");
                    Box::new(TinyAsrBackend::load(
                        pack_id,
                        &tzf,
                        &vad,
                        lid.is_file().then_some(lid.as_path()),
                        para.is_file().then_some(para.as_path()),
                        4,
                    )?)
                }
                ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 => {
                    let runtime = discover_runtime(runtime_override.as_deref(), &xdg)
                        .context("OpenVINO runtime not found")?;
                    let dir = model_dir.context("pass --model-dir for Whisper")?;
                    let cache_dir = xdg.model_ov_cache(&kind.id());
                    Box::new(WhisperOpenVinoBackend::load(kind, &dir, &cache_dir, &runtime)?)
                }
                ModelKind::GigaAmV3E2eRnnt => {
                    let runtime = discover_runtime(runtime_override.as_deref(), &xdg)
                        .context("OpenVINO runtime not found")?;
                    let dir = model_dir.context("pass --model-dir for GigaAM-v3")?;
                    let cache_dir = xdg.model_ov_cache(&kind.id());
                    let vad_path = xdg.models_dir.join("tinyasr/silero_vad.onnx");
                    let vad = if vad_path.is_file() {
                        SileroVad::from_file(&vad_path).ok().map(Arc::new)
                    } else {
                        None
                    };
                    Box::new(GigaAmOpenVinoBackend::load(&dir, &cache_dir, vad, &runtime)?)
                }
            };

            let res = backend.transcribe_batch(&pcm, &req)?;
            eprintln!(
                "[{}] dur={:.2}s elapsed={:.3}s rtf={:.4} lang={:?}",
                backend.kind().id(),
                res.duration_sec,
                res.elapsed_sec,
                if res.duration_sec > 0.0 {
                    res.elapsed_sec / res.duration_sec
                } else {
                    0.0
                },
                res.detected_language
            );
            println!("{}", res.text);
            Ok(())
        }
        "-h" | "--help" => {
            print_usage();
            Ok(())
        }
        other => {
            print_usage();
            anyhow::bail!("unknown command: {other}");
        }
    }
}

fn ipc_cli(xdg: &XdgPaths, cmd: IpcCommand) -> Result<()> {
    let reply = send_command(&xdg.ipc_socket(), cmd, Duration::from_millis(1500))?;
    println!("{reply}");
    Ok(())
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let mut i = 0;
    while i + 1 < args.len() {
        if args[i] == flag {
            return Some(args[i + 1].as_str());
        }
        i += 1;
    }
    None
}

fn print_usage() {
    println!(
        "BRT ArcVoice v4 (Phase 1 core CLI)\n\n\
         Usage:\n  \
           arc-voice --toggle|--start|--stop|--cancel|--show|--status|--quit\n  \
           arc-voice --list-mics\n  \
           arc-voice --search-tinyasr <query>\n  \
           arc-voice --precompile <model-id> --model-dir <dir> --cache-dir <dir> [--runtime-dir <dir>]\n  \
           arc-voice --transcribe <tinyasr[:pack]|whisper-turbo|whisper-v3|gigaam-v3> <audio-file> [--lang auto|ru|en|<code>] [--model-dir <dir>] [--runtime-dir <dir>]\n"
    );
}
