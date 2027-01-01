//! End-to-end checks that run the compiled `swarm-cli` binary.

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn scenario_command_adds_local_torrent_and_verifies_completion() {
    let output = Command::new(env!("CARGO_BIN_EXE_swarm-cli"))
        .arg("scenario")
        .output()
        .expect("run swarm-cli scenario");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "scenario must exit 0: status={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    assert!(
        stdout.contains("scenario: PASS"),
        "stdout missing PASS marker:\n{stdout}"
    );
    assert_eq!(
        stdout.matches("scenario: completed").count(),
        1,
        "exactly one completion line expected:\n{stdout}"
    );
    assert!(
        stdout.contains("scenario: verified alpha.bin bytes=307200"),
        "alpha.bin verification line missing:\n{stdout}"
    );
    assert!(
        stdout.contains("scenario: verified nested/beta.bin bytes=430080"),
        "nested/beta.bin verification line missing:\n{stdout}"
    );
    assert!(stderr.is_empty(), "scenario wrote to stderr:\n{stderr}");
}

#[test]
fn help_succeeds_and_usage_errors_exit_with_code_two() {
    let help = Command::new(env!("CARGO_BIN_EXE_swarm-cli"))
        .arg("--help")
        .output()
        .expect("run swarm-cli --help");
    assert!(help.status.success(), "help exits 0: {:?}", help.status);
    let text = String::from_utf8_lossy(&help.stdout);
    for expected in [
        "add", "list", "stats", "pause", "limits", "scenario", "soak",
    ] {
        assert!(text.contains(expected), "help missing {expected}:\n{text}");
    }
    assert_eq!(help.stderr.len(), 0, "help wrote to stderr");

    let bad = Command::new(env!("CARGO_BIN_EXE_swarm-cli"))
        .arg("no-such-command")
        .output()
        .expect("run swarm-cli with unknown command");
    assert_eq!(bad.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("unknown command"),
        "usage error should explain itself on stderr"
    );
}

#[test]
fn limits_persist_across_cli_invocations_and_list_is_empty() {
    let bin = env!("CARGO_BIN_EXE_swarm-cli");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let state =
        std::env::temp_dir().join(format!("swarm-cli-limits-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&state).expect("create CLI state directory");

    let set = Command::new(bin)
        .arg("--state")
        .arg(&state)
        .args([
            "limits",
            "--max-downloads",
            "2",
            "--max-seeds",
            "4",
            "--download-bps",
            "2048",
            "--upload-bps",
            "1024",
        ])
        .output()
        .expect("run limits update");
    let set_stdout = String::from_utf8_lossy(&set.stdout);
    assert!(
        set.status.success(),
        "limits update failed: status={:?}\nstdout:\n{set_stdout}\nstderr:\n{}",
        set.status,
        String::from_utf8_lossy(&set.stderr)
    );
    for expected in [
        "limits queue max_active_downloads=2 max_active_seeds=4",
        "limits speed download_bps=2048 upload_bps=1024",
    ] {
        assert!(
            set_stdout.contains(expected),
            "missing {expected}:\n{set_stdout}"
        );
    }

    let get = Command::new(bin)
        .arg("--state")
        .arg(&state)
        .arg("limits")
        .output()
        .expect("run limits read");
    let get_stdout = String::from_utf8_lossy(&get.stdout);
    assert!(
        get.status.success(),
        "limits read failed: status={:?}\nstdout:\n{get_stdout}\nstderr:\n{}",
        get.status,
        String::from_utf8_lossy(&get.stderr)
    );
    assert!(
        get_stdout.contains("limits queue max_active_downloads=2 max_active_seeds=4"),
        "queue limits did not persist:\n{get_stdout}"
    );
    assert!(
        get_stdout.contains("limits speed download_bps=2048 upload_bps=1024"),
        "speed limits did not persist:\n{get_stdout}"
    );

    let list = Command::new(bin)
        .arg("--state")
        .arg(&state)
        .arg("list")
        .output()
        .expect("run list");
    assert!(
        list.status.success(),
        "list failed: status={:?}\nstderr:\n{}",
        list.status,
        String::from_utf8_lossy(&list.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&list.stdout).trim(), "list: empty");

    std::fs::remove_dir_all(&state).expect("remove CLI state directory");
}
