// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! ArcVoice v4 entry point: fast CLI/IPC dispatch before GTK4 initialization, then Relm4 GUI.

use anyhow::{Context, Result};
use arc_voice::asr::gigaam_backend::GigaAmOpenVinoBackend;
use arc_voice::asr::gpu_worker::run_gpu_worker_main;
use arc_voice::asr::openvino_rt::require_runtime;
use arc_voice::asr::tinyasr_backend::TinyAsrBackend;
use arc_voice::asr::whisper_backend::WhisperOpenVinoBackend;
use arc_voice::asr::{AsrBackend, ModelKind, StreamEvent, TranscribeRequest};
use arc_voice::audio::capture::list_sources;
use arc_voice::audio::file_decode::decode_audio_file;
use arc_voice::audio::vad::SileroVad;
use arc_voice::config::{AppConfig, LanguageChoice, XdgPaths};
use arc_voice::model_paths::{find_shared_vad_path, resolve_model_dir, validate_model_dir};
use arc_voice::ipc::{IpcCommand, SingleInstanceLock, send_command};
use arc_voice::logging::RotatingFileLogger;
use arc_voice::store::hf_catalog::{fetch_catalog, search_packs};
use arc_voice::ui::app::{AppLaunchOptions, run_gui};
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

    // Fast IPC exit path (no GTK/OpenVINO initialization).
    if invoked_as_toggle && args.len() == 1 {
        return ipc_cli(&xdg, IpcCommand::Toggle);
    }

    let first_arg = args.get(1).map(String::as_str);
    match first_arg {
        Some("--toggle") => return ipc_cli(&xdg, IpcCommand::Toggle),
        Some("--start") => return ipc_cli(&xdg, IpcCommand::Start),
        Some("--stop") => return ipc_cli(&xdg, IpcCommand::Stop),
        Some("--cancel") => return ipc_cli(&xdg, IpcCommand::Cancel),
        Some("--show") => return ipc_cli(&xdg, IpcCommand::Show),
        Some("--status") => return ipc_cli(&xdg, IpcCommand::Status),
        Some("--quit") => return ipc_cli(&xdg, IpcCommand::Quit),
        Some("--list-mics") => {
            let mics = list_sources()?;
            for m in mics {
                println!("{}\t{}", m.name, m.description);
            }
            return Ok(());
        }
        Some("--search-tinyasr") => {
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
            return Ok(());
        }
        Some("--gpu-worker") => {
            let model_id = args.get(2).context("missing model id for --gpu-worker")?;
            let model_dir = flag_value(&args, "--model-dir")
                .map(PathBuf::from)
                .context("missing --model-dir")?;
            let cache_dir = flag_value(&args, "--cache-dir")
                .map(PathBuf::from)
                .context("missing --cache-dir")?;
            let runtime_override = folder_flag(&args, "--runtime-dir")?;
            let vad_path = flag_value(&args, "--vad-path").map(PathBuf::from);
            return run_gpu_worker_main(
                model_id,
                &model_dir,
                &cache_dir,
                runtime_override.as_deref(),
                vad_path.as_deref(),
            );
        }
        Some("--precompile") => {
            let model_id = args.get(2).context("missing model id for --precompile")?;
            let kind = ModelKind::from_id(model_id)?;
            let model_dir = folder_flag(&args, "--model-dir")?.context("missing --model-dir")?;
            let model_dir = validate_model_dir(&kind, &model_dir).context("Invalid --model-dir")?;
            let cache_dir = flag_value(&args, "--cache-dir")
                .map(PathBuf::from)
                .context("missing --cache-dir")?;
            let runtime_override = folder_flag(&args, "--runtime-dir")?;
            let runtime = require_runtime(runtime_override.as_deref(), &AppConfig::load_from_file(&xdg.config_file()), &xdg)?;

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
            return Ok(());
        }
        Some("--transcribe") => {
            let model_id = args.get(2).context("missing model id for --transcribe")?;
            let audio_path =
                PathBuf::from(args.get(3).context("missing audio path for --transcribe")?);
            let lang = flag_value(&args, "--lang")
                .map(LanguageChoice::from_token)
                .unwrap_or(LanguageChoice::Auto);
            let live_mode = args.iter().any(|a| a == "--live");
            let cfg = AppConfig::load_from_file(&xdg.config_file());
            let kind = ModelKind::from_id(model_id)?;
            let explicit = folder_flag(&args, "--model-dir")?;
            let runtime_override = folder_flag(&args, "--runtime-dir")?;
            let model_dir = explicit.as_deref()
                .map(|dir| validate_model_dir(&kind, dir).context("Invalid --model-dir"))
                .transpose()?;
            let runtime = if arc_voice::controller::model_needs_openvino(&kind) {
                Some(require_runtime(runtime_override.as_deref(), &cfg, &xdg)?)
            } else {
                None
            };
            let dir = model_dir.or_else(|| resolve_model_dir(&kind, &cfg, &xdg))
                .with_context(|| format!("Cannot find {model_id}. Install it in Models or pass --model-dir."))?;
            let pcm = decode_audio_file(&audio_path)?;
            let req = TranscribeRequest {
                language: lang,
                context_phrases: Vec::new(),
            };

            let shared_vad = runtime.as_ref()
                .and_then(|_| find_shared_vad_path(&cfg, &xdg))
                .and_then(|path| SileroVad::from_file(&path).ok())
                .map(Arc::new);

            let mut backend: Box<dyn AsrBackend> = match kind {
                ModelKind::TinyAsr { pack_id } => {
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
                    let runtime = runtime.context("OpenVINO runtime unavailable")?;
                    let cache_dir = xdg.model_ov_cache(&kind.id());
                    Box::new(
                        WhisperOpenVinoBackend::load(kind, &dir, &cache_dir, &runtime)?
                            .with_vad(shared_vad.clone()),
                    )
                }
                ModelKind::GigaAmV3E2eRnnt => {
                    let runtime = runtime.context("OpenVINO runtime unavailable")?;
                    let cache_dir = xdg.model_ov_cache(&kind.id());
                    Box::new(GigaAmOpenVinoBackend::load(
                        &dir,
                        &cache_dir,
                        shared_vad,
                        &runtime,
                    )?)
                }
            };

            if live_mode {
                let t0 = std::time::Instant::now();
                let mut commits = Vec::new();
                let mut partials = 0usize;
                let mut stream = backend.start_stream(&req)?;
                for chunk in pcm.chunks(1600) {
                    for ev in stream.push(chunk)? {
                        match ev {
                            StreamEvent::Partial(text) => {
                                partials += 1;
                                if !text.is_empty() {
                                    eprintln!("[partial] {text}");
                                }
                            }
                            StreamEvent::Commit(text) => {
                                if !text.trim().is_empty() {
                                    commits.push(text.trim().to_string());
                                }
                            }
                        }
                    }
                }
                for ev in stream.finish()? {
                    if let StreamEvent::Commit(text) = ev {
                        if !text.trim().is_empty() {
                            commits.push(text.trim().to_string());
                        }
                    }
                }
                drop(stream);
                let elapsed = t0.elapsed().as_secs_f32();
                let dur = pcm.len() as f32 / 16_000.0;
                eprintln!(
                    "[{}][live] dur={:.2}s elapsed={:.3}s rtf={:.4} commits={} partials={}",
                    backend.kind().id(),
                    dur,
                    elapsed,
                    if dur > 0.0 { elapsed / dur } else { 0.0 },
                    commits.len(),
                    partials
                );
                println!("{}", commits.join(" "));
                return Ok(());
            }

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
            return Ok(());
        }
        Some("-h") | Some("--help") => {
            print_usage();
            return Ok(());
        }
        Some(other) if other != "--minimized" && other != "--smoke-gui" => {
            print_usage();
            anyhow::bail!("unknown command: {other}");
        }
        _ => {}
    }

    // libadwaita independently probes portal settings at initialization. Re-exec
    // once with a child-local environment rather than mutating process state.
    if args.iter().any(|a| a == "--smoke-gui")
        && env::var("ADW_DISABLE_PORTAL").as_deref() != Ok("1")
    {
        use std::os::unix::process::CommandExt;
        return Err(std::process::Command::new(env::current_exe()?)
            .args(&args[1..])
            .env("ADW_DISABLE_PORTAL", "1")
            .exec()
            .into());
    }

    // GUI launch path
    let options = AppLaunchOptions {
        minimized: args.iter().any(|a| a == "--minimized"),
        smoke_gui: args.iter().any(|a| a == "--smoke-gui"),
    };

    let Some(lock) = SingleInstanceLock::try_acquire(xdg.instance_lock())? else {
        let _ = send_command(&xdg.ipc_socket(), IpcCommand::Show, Duration::from_millis(1000));
        return Ok(());
    };

    if RotatingFileLogger::init(xdg.log_file(), log::LevelFilter::Info).is_err() {
        eprintln!("Cannot open the private ArcVoice log. Check cache permissions.");
    }
    log::info!("ArcVoice {} started smoke={} minimized={}", env!("CARGO_PKG_VERSION"), options.smoke_gui, options.minimized);
    run_gui(lock, options);
    log::info!("ArcVoice stopped");
    Ok(())
}

fn ipc_cli(xdg: &XdgPaths, cmd: IpcCommand) -> Result<()> {
    let reply = send_command(&xdg.ipc_socket(), cmd, Duration::from_millis(1500))
        .map_err(|error| {
            use std::io::ErrorKind::{ConnectionRefused, NotFound};
            if error.downcast_ref::<std::io::Error>()
                .is_some_and(|e| matches!(e.kind(), NotFound | ConnectionRefused))
            {
                anyhow::anyhow!("ArcVoice is not running. Start the application first.")
            } else {
                error
            }
        })?;
    println!("{reply}");
    Ok(())
}

fn folder_flag(args: &[String], flag: &str) -> Result<Option<PathBuf>> {
    if !args.iter().any(|arg| arg == flag) {
        return Ok(None);
    }
    let path = flag_value(args, flag)
        .filter(|value| !value.is_empty() && !value.starts_with("--"))
        .with_context(|| format!("Missing folder after {flag}"))?;
    Ok(Some(PathBuf::from(path)))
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
        "BRT ArcVoice v4\n\n\
         Usage:\n  \
           arc-voice [--minimized] [--smoke-gui]\n  \
           arc-voice --toggle|--start|--stop|--cancel|--show|--status|--quit\n  \
           arc-voice --list-mics\n  \
           arc-voice --search-tinyasr <query>\n  \
           arc-voice --precompile <model-id> --model-dir <dir> --cache-dir <dir> [--runtime-dir <dir>]\n  \
           arc-voice --gpu-worker <model-id> --model-dir <dir> --cache-dir <dir> [--runtime-dir <dir>] [--vad-path <path>]\n  \
           arc-voice --transcribe <tinyasr[:pack]|whisper-turbo|whisper-v3|gigaam-v3> <audio-file> [--live] [--lang auto|ru|en|<code>] [--model-dir <dir>] [--runtime-dir <dir>]\n"
    );
}
