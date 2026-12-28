use crate::support::create;
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn printing_to_a_closed_pipe_ends_quietly() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_origami"))
        .arg("--version")
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.signal(), Some(libc::SIGPIPE));
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn following_logs_into_a_closed_pipe_ends_quietly() {
    let root = tempfile::tempdir().unwrap();
    let machine = create(root.path(), "machine", "origin200-1", &[]);
    let log = machine.join("logs/serial.log");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, "one\n").unwrap();
    let mut follow = Command::new(env!("CARGO_BIN_EXE_origami"))
        .args(["logs", "--stream", "serial", "--follow", "-m"])
        .arg(&machine)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(follow.stdout.take());
    // Each appended line is another write for the follower to make.
    let mut grow = std::fs::File::options().append(true).open(&log).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while follow.try_wait().unwrap().is_none() && Instant::now() < deadline {
        writeln!(grow, "more").unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = follow.kill();
    let output = follow.wait_with_output().unwrap();
    assert_eq!(
        output.status.signal(),
        Some(libc::SIGPIPE),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
