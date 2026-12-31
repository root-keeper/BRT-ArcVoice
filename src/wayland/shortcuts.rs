// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Global shortcut integration via `xdg-desktop-portal` (`ashpd`) plus KDE Plasma 6 and autostart helpers.

use crate::{helper_process, persist};
use anyhow::{Context, Result, ensure};
use ashpd::desktop::global_shortcuts::{
    BindShortcutsOptions, ConfigureShortcutsOptions, GlobalShortcuts, NewShortcut,
};
use ashpd::desktop::{CreateSessionOptions, Session};
use futures_util::StreamExt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

pub const DESKTOP_ICON: &str = "org.byret.ArcVoice";
pub const SHORTCUT_TOGGLE_ID: &str = "toggle-recording";
pub const SHORTCUT_CANCEL_ID: &str = "cancel-recording";
pub const TOGGLE_DESKTOP_NAME: &str = "arcvoice-toggle.desktop";
pub const AUTOSTART_DESKTOP_NAME: &str = "arc-voice.desktop";

/// Events emitted by the `xdg-desktop-portal` `GlobalShortcuts` listener.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalShortcutEvent {
    Toggle,
    Cancel,
}

/// Initialization outcome of the portal global shortcut session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortalShortcutStatus {
    Active {
        toggle_trigger: Option<String>,
        cancel_trigger: Option<String>,
    },
    Unavailable(String),
}

enum PortalCmd {
    Configure,
    Shutdown,
}

/// Handle owning a background `ashpd` `GlobalShortcuts` session.
pub struct PortalShortcutsHandle {
    cmd_tx: mpsc::UnboundedSender<PortalCmd>,
}

impl PortalShortcutsHandle {
    pub fn disabled() -> Self {
        let (cmd_tx, _) = mpsc::unbounded_channel();
        Self { cmd_tx }
    }

    /// Start the `xdg-desktop-portal` `GlobalShortcuts` session on a background thread.
    ///
    /// Gracefully reports `PortalShortcutStatus::Unavailable` when the portal is missing,
    /// unsupported (e.g. older desktops), or rejected by the user.
    pub fn spawn<F, S>(on_event: F, on_status: S) -> Self
    where
        F: Fn(PortalShortcutEvent) + Send + Sync + 'static,
        S: Fn(PortalShortcutStatus) + Send + Sync + 'static,
    {
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<PortalCmd>();
        let on_event = Arc::new(on_event);
        let on_status = Arc::new(on_status);

        let _ = std::thread::Builder::new()
            .name("arcvoice-shortcuts".to_string())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    on_status(PortalShortcutStatus::Unavailable(
                        "Failed to create async runtime for portal shortcuts".to_string(),
                    ));
                    return;
                };

                rt.block_on(async move {
                    let (portal, session, status) = match setup_portal_session().await {
                        Ok(res) => res,
                        Err(err) => {
                            log::info!(
                                "GlobalShortcuts portal unavailable, check desktop portal support"
                            );
                            on_status(PortalShortcutStatus::Unavailable(format!("{err:#}")));
                            return;
                        }
                    };
                    on_status(status);

                    let Ok(mut activated) = portal.receive_activated().await else {
                        log::warn!("GlobalShortcuts Activated signal subscription failed");
                        return;
                    };

                    loop {
                        tokio::select! {
                            Some(sig) = activated.next() => {
                                match sig.shortcut_id() {
                                    SHORTCUT_TOGGLE_ID => on_event(PortalShortcutEvent::Toggle),
                                    SHORTCUT_CANCEL_ID => on_event(PortalShortcutEvent::Cancel),
                                    _ => {}
                                }
                            }
                            cmd = cmd_rx.recv() => {
                                match cmd {
                                    Some(PortalCmd::Configure) => {
                                        if portal.version() >= 2 {
                                            if let Err(_) = portal
                                                .configure_shortcuts(
                                                    &session,
                                                    None,
                                                    ConfigureShortcutsOptions::default(),
                                                )
                                                .await
                                            {
                                                log::warn!("GlobalShortcuts configuration failed");
                                            }
                                        }
                                    }
                                    Some(PortalCmd::Shutdown) | None => break,
                                }
                            }
                        }
                    }
                    let _ = session.close().await;
                });
            });

        Self { cmd_tx }
    }

    /// Ask the desktop portal to open its native shortcut configuration dialog (portal v2+).
    pub fn configure(&self) {
        let _ = self.cmd_tx.send(PortalCmd::Configure);
    }

    /// Request graceful shutdown of the background portal session.
    pub fn shutdown(&self) {
        let _ = self.cmd_tx.send(PortalCmd::Shutdown);
    }
}

impl Drop for PortalShortcutsHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn setup_portal_session() -> Result<(
    GlobalShortcuts,
    Session<GlobalShortcuts>,
    PortalShortcutStatus,
)> {
    let portal = GlobalShortcuts::new()
        .await
        .context("open org.freedesktop.portal.GlobalShortcuts")?;
    let session = portal
        .create_session(CreateSessionOptions::default())
        .await
        .context("create GlobalShortcuts session")?;

    let shortcuts = [
        NewShortcut::new(SHORTCUT_TOGGLE_ID, "ArcVoice: Start / Stop Recording")
            .preferred_trigger("<Control><Alt>s"),
        NewShortcut::new(SHORTCUT_CANCEL_ID, "ArcVoice: Cancel Recording")
            .preferred_trigger("<Control><Alt>Escape"),
    ];

    let bound = portal
        .bind_shortcuts(&session, &shortcuts, None, BindShortcutsOptions::default())
        .await
        .context("request BindShortcuts")?
        .response()
        .context("receive BindShortcuts response")?;

    let mut toggle_trigger = None;
    let mut cancel_trigger = None;
    for sc in bound.shortcuts() {
        let trig = sc.trigger_description().trim();
        let val = (!trig.is_empty()).then(|| trig.to_string());
        match sc.id() {
            SHORTCUT_TOGGLE_ID => toggle_trigger = val,
            SHORTCUT_CANCEL_ID => cancel_trigger = val,
            _ => {}
        }
    }

    Ok((
        portal,
        session,
        PortalShortcutStatus::Active {
            toggle_trigger,
            cancel_trigger,
        },
    ))
}

/// Render a KDE Plasma 6 command-shortcut `.desktop` entry invoking `toggle_exec`.
pub fn render_toggle_desktop_entry(toggle_exec: &str, icon_path: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         X-ArcVoice-Managed=true\n\
         Version=1.0\n\
         Name=ArcVoice: Toggle Recording\n\
         Comment=Toggle ArcVoice voice dictation\n\
         Exec={toggle_exec}\n\
         Icon={icon_path}\n\
         Terminal=false\n\
         NoDisplay=true\n\
         StartupNotify=false\n\
         X-KDE-Shortcuts=Ctrl+Alt+S\n\
         X-KDE-GlobalAccel-CommandShortcut=true\n"
    )
}

/// Render an XDG autostart `.desktop` entry launching ArcVoice minimized to tray.
pub fn render_autostart_desktop_entry(launch_exec: &str, icon_path: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         X-ArcVoice-Managed=true\n\
         Version=1.0\n\
         Name=ArcVoice\n\
         Comment=Local Wayland Speech-to-Text\n\
         Exec={launch_exec} --minimized\n\
         Icon={icon_path}\n\
         Terminal=false\n\
         Categories=Utility;\n\
         X-KDE-autostart-after=panel\n"
    )
}

/// Preserve entries owned by other applications. Recognize our earlier files
/// by their complete ArcVoice name and comment when the marker is absent.
fn managed_desktop(path: &Path) -> Result<bool> {
    const MAX_ENTRY: usize = 64 * 1024;
    let Some(data) = persist::existing(path, MAX_ENTRY)? else {
        return Ok(false);
    };
    ensure!(data.len() <= MAX_ENTRY, "unexpected desktop entry size");
    let text = std::str::from_utf8(&data)?;
    let contains = |line: &str| text.lines().any(|entry| entry == line);
    let known = contains("X-ArcVoice-Managed=true")
        || (contains("Name=ArcVoice") && contains("Comment=Local Wayland Speech-to-Text"))
        || (contains("Name=ArcVoice: Toggle Recording")
            && contains("Comment=Toggle ArcVoice voice dictation"));
    ensure!(
        known && contains("[Desktop Entry]") && contains("Type=Application"),
        "unrecognized desktop entry"
    );
    Ok(true)
}

fn publish_desktop(path: &Path, command: &str, icon: &str, entry: String) -> Result<()> {
    for value in [command, icon] {
        ensure!(
            !value.is_empty() && !value.contains(char::is_control),
            "invalid desktop value"
        );
    }
    managed_desktop(path)?;
    persist::write(path, entry.as_bytes())
}

/// Install the command shortcut and report registration failures to the UI.
/// Each helper has a deadline and runs only on explicit registration.
pub fn install_kde_shortcut_in(
    apps_dir: &Path,
    toggle_exec: &str,
    icon_path: &str,
    run_kde_tools: bool,
) -> Result<PathBuf> {
    let path = apps_dir.join(TOGGLE_DESKTOP_NAME);
    publish_desktop(
        &path,
        toggle_exec,
        icon_path,
        render_toggle_desktop_entry(toggle_exec, icon_path),
    )?;
    if run_kde_tools {
        let short = Duration::from_secs(5);
        helper_process::run(
            Command::new("kwriteconfig6").args([
                "--file",
                "kglobalshortcutsrc",
                "--group",
                "services",
                "--group",
                TOGGLE_DESKTOP_NAME,
                "--key",
                "_launch",
                "Ctrl+Alt+S,Ctrl+Alt+S,ArcVoice: Toggle Recording",
            ]),
            short,
        )
        .context("save KDE shortcut")?;
        // This cache indexes MIME associations and is optional for shortcuts.
        if helper_process::run(Command::new("update-desktop-database").arg(apps_dir), short)
            .is_err()
        {
            log::debug!("Desktop MIME cache refresh unavailable");
        }
        helper_process::run(
            Command::new("kbuildsycoca6").arg("--noincremental"),
            Duration::from_secs(20),
        )
        .context("refresh KDE services")?;
        helper_process::run(Command::new("gdbus").args([
            "call", "--session", "--dest", "org.kde.kglobalaccel", "--object-path",
            "/kglobalaccel", "--method", "org.kde.KGlobalAccel.doRegister",
            r#"["arcvoice-toggle.desktop", "_launch", "ArcVoice: Toggle Recording", "ArcVoice: Toggle Recording"]"#,
        ]), short).context("register KDE shortcut")?;
    }
    Ok(path)
}

/// Install the KDE Plasma 6 `Ctrl+Alt+S` command shortcut in the user's XDG applications dir.
pub fn install_kde_shortcut(exe_path: &Path, icon_path: &str) -> Result<PathBuf> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .context("cannot resolve XDG_DATA_HOME or HOME")?;
    let apps_dir = data_home.join("applications");
    let toggle_exec = format!("{} --toggle", desktop_executable(exe_path)?);
    install_kde_shortcut_in(&apps_dir, &toggle_exec, icon_path, true)
}

/// Enable or disable the XDG autostart `.desktop` entry inside `autostart_dir`.
pub fn set_autostart_in(
    autostart_dir: &Path,
    enabled: bool,
    launch_exec: &str,
    icon_path: &str,
) -> Result<Option<PathBuf>> {
    let path = autostart_dir.join(AUTOSTART_DESKTOP_NAME);
    if enabled {
        publish_desktop(
            &path,
            launch_exec,
            icon_path,
            render_autostart_desktop_entry(launch_exec, icon_path),
        )?;
        Ok(Some(path))
    } else {
        if managed_desktop(&path)? {
            fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
        }
        Ok(None)
    }
}

/// Enable or disable login autostart in the user's `$XDG_CONFIG_HOME/autostart/`.
pub fn set_autostart(enabled: bool, exe_path: &Path, icon_path: &str) -> Result<Option<PathBuf>> {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .context("cannot resolve XDG_CONFIG_HOME or HOME")?;
    let autostart_dir = config_home.join("autostart");
    let launch_exec = desktop_executable(exe_path)?;
    set_autostart_in(&autostart_dir, enabled, &launch_exec, icon_path)
}

/// AppImage mounts disappear at exit. Only trust APPIMAGE for the executable
/// inside the corresponding AppDir, never for a regular installed package.
pub fn persistent_executable() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if let (Some(dir), Some(image)) = (std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE")) {
        let image = PathBuf::from(image);
        if Path::new(&dir).join("usr/bin/arc-voice") == exe
            && image.is_absolute()
            && image.is_file()
        {
            return Ok(image);
        }
    }
    Ok(exe)
}

/// Escape once for Exec quoting and once for desktop string parsing.
/// https://specifications.freedesktop.org/desktop-entry/latest/exec-variables.html
fn desktop_executable(path: &Path) -> Result<String> {
    let name = path.to_str().context("desktop executable is not UTF-8")?;
    ensure!(
        path.is_absolute() && !name.contains(char::is_control) && !name.contains('='),
        "invalid desktop executable"
    );
    if name
        .chars()
        .all(|c| c.is_alphanumeric() || "/_-.".contains(c))
    {
        return Ok(name.to_owned());
    }
    let mut quoted = String::from("\"");
    for c in name.chars() {
        match c {
            '"' | '$' | '\x60' => quoted.push_str("\\\\"),
            '\\' => quoted.extend(['\\'; 4]),
            '%' => quoted.push('%'),
            _ => {}
        }
        if c != '\\' {
            quoted.push(c);
        }
    }
    quoted.push('"');
    Ok(quoted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_round_trips_as_one_desktop_argument_without_expanding_field_codes() {
        let path = "/home/test/a path/$quoted\x60\"back\\slash%F/arc-voice";
        let result = desktop_executable(Path::new(path)).unwrap();
        let data = render_autostart_desktop_entry(&result, DESKTOP_ICON);
        let file = gtk4::glib::KeyFile::new();
        file.load_from_data(&data, gtk4::glib::KeyFileFlags::NONE)
            .unwrap();
        let command = file
            .string("Desktop Entry", "Exec")
            .unwrap()
            .replace("%%", "%");
        let args = gtk4::glib::shell_parse_argv(command).unwrap();
        assert_eq!(args, [path, "--minimized"]);
        assert!(desktop_executable(Path::new("/app/invalid\nkey")).is_err());
    }
}
