//! End-to-end soak harness verification: a short run must exercise every
//! fault class and independently verify every downloaded file.

use std::collections::BTreeMap;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn short_soak_injects_every_fault_and_verifies_downloads() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let workspace =
        std::env::temp_dir().join(format!("swarm-cli-soak-{}-{stamp}", std::process::id()));
    let output = Command::new(env!("CARGO_BIN_EXE_swarm-cli"))
        .args(["soak", "--duration", "15", "--torrents", "4", "--workspace"])
        .arg(&workspace)
        .output()
        .expect("run swarm-cli soak");
    let _ = std::fs::remove_dir_all(&workspace);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "short soak must exit 0: status={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    assert!(stderr.is_empty(), "short soak wrote to stderr:\n{stderr}");
    for marker in [
        "soak: PASS",
        "soak: verified torrents=4 files=8 mismatches=0",
        "soak: kill seq=1",
        "soak: restart seq=1",
        "soak: flap seq=1 down",
        "soak: flap restored",
        "soak: drain requested",
    ] {
        assert!(
            stdout.contains(marker),
            "stdout missing {marker}:\n{stdout}"
        );
    }
    let stats_line = stdout
        .lines()
        .find(|line| line.starts_with("soak: stats "))
        .unwrap_or_else(|| panic!("stdout missing soak stats:\n{stdout}"));
    let mut fields: BTreeMap<&str, &str> = BTreeMap::new();
    for token in stats_line.split_whitespace().skip(2) {
        let Some((key, value)) = token.split_once('=') else {
            panic!("malformed soak stat token {token}");
        };
        fields.insert(key, value);
    }
    for key in [
        "kills",
        "restarts",
        "flaps",
        "disk_faults",
        "disk_failures",
        "disk_recoveries",
        "clock_jumps",
        "pauses",
        "resumes",
        "churn_cycles",
    ] {
        let value = fields
            .get(key)
            .unwrap_or_else(|| panic!("missing soak stat {key}: {stats_line}"))
            .parse::<u64>()
            .unwrap_or_else(|_| panic!("non-numeric soak stat {key}: {stats_line}"));
        assert!(value > 0, "{key} did not fire: {stats_line}");
    }
    assert_eq!(fields.get("kills"), Some(&"1"));
    assert_eq!(fields.get("flaps"), Some(&"3"));
}
