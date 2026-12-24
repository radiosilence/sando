//! `sdo check` and `sdo completions` as a shell pipeline uses them.

use std::path::Path;
use std::process::{Command, Stdio};

fn sdo() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sdo"));
    command.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    command
}

#[test]
fn a_reader_that_stops_early_is_not_an_error() {
    for args in [
        &["-C", "examples/axum", "check"][..],
        &["completions", "zsh"],
    ] {
        let mut child = sdo()
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starting sdo");
        // Closing the read end at once is what `| head -0` does.
        drop(child.stdout.take());
        let output = child.wait_with_output().expect("waiting for sdo");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "sdo {args:?} exits cleanly: {stderr}"
        );
        assert!(
            !stderr.contains("panicked"),
            "sdo {args:?} does not panic: {stderr}"
        );
    }
}

#[test]
fn dir_runs_check_from_another_directory() {
    let output = sdo()
        .args(["-C", "examples/axum", "check"])
        .output()
        .expect("running sdo");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains("app: cargo package axum-example"),
        "{stdout}"
    );
}
