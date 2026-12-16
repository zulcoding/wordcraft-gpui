//! Child-process proof of the real gate6 watchdog path.
//!
//! The ledger unit tests call `claim`/`verdict` directly, so they
//! stay green even if the watchdog thread is never spawned. This
//! test spawns the actual `wc-gate` binary in
//! `gate6-watchdog-selftest` mode: it arms a run through the same
//! `gate6_start` entry point as `real-display`, then stalls
//! progress forever (no submission, no render). Only the real
//! watchdog thread can finalize that process — INVALID progress
//! timeout, nonzero exit, no DONE. If the spawn is removed, the
//! child hangs and this parent timeout kills it and fails.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn gate6_watchdog_finalizes_stalled_progress_without_render() {
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_wc-gate"))
        .arg("gate6-watchdog-selftest")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wc-gate gate6-watchdog-selftest");

    // Parent timeout: the child's progress budget is 100ms plus a
    // 10ms watchdog poll, so 10s is generous even on a loaded CI
    // runner — and still bounded if the watchdog never runs.
    let parent_timeout = Duration::from_secs(10);
    let status = loop {
        match child.try_wait().expect("poll wc-gate child") {
            Some(status) => break status,
            None if started.elapsed() > parent_timeout => {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "gate6 watchdog did not finalize stalled progress within {parent_timeout:?}; \
                     child had to be killed (watchdog spawn missing or broken?)"
                );
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let elapsed = started.elapsed();

    let mut stdout = String::new();
    if let Some(mut pipe) = child.stdout.take() {
        let _ = pipe.read_to_string(&mut stdout);
    }
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }

    assert!(
        !status.success(),
        "stalled progress must exit nonzero, got {status:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "watchdog exit must be timely (100ms budget), took {elapsed:?}\nstdout:\n{stdout}"
    );
    assert!(
        stdout.contains("progress timeout") && stdout.contains("first frame submission"),
        "expected progress-timeout verdict in stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("gate6 ABORTED"),
        "expected ABORTED line in stdout:\n{stdout}"
    );
    assert!(
        !stdout.contains("gate6 DONE"),
        "stalled progress must never print DONE:\n{stdout}"
    );
}
