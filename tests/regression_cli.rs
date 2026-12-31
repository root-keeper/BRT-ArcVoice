// SPDX-License-Identifier: GPL-3.0-or-later

#[test]
fn cli_reports_stopped_instance_without_exposing_socket_paths() {
    let dir = tempfile::tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_arc-voice");
    let helper = dir.path().join("arc-voice-toggle");
    std::os::unix::fs::symlink(bin, &helper).unwrap();
    for mut cmd in [
        {
            let mut c = std::process::Command::new(bin);
            c.arg("--status");
            c
        },
        {
            let mut c = std::process::Command::new(bin);
            c.arg("--toggle");
            c
        },
        std::process::Command::new(helper),
    ] {
        let out = cmd.env("XDG_RUNTIME_DIR", dir.path()).output().unwrap();
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("ArcVoice is not running") && !err.contains("sock"),
            "{err}"
        );
    }
}
