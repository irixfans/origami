//! `origami stop` returns when the machine has exited, not when it was asked to.

use crate::support::{self, create, ok, Running};
use origami_machine::control::{self, Record};
use origami_qemu::control as qemu_control;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

const NAME: &str = "sgi-stop-test";

/// A QMP endpoint that answers like QEMU and, once told to quit, keeps the
/// machine lock for `fold` more before letting go, as a QEMU does while it
/// folds a CHD disk's changes into the image.
fn fake_machine(dir: &std::path::Path, fold: Duration) -> std::thread::JoinHandle<Instant> {
    let lock = control::lock_for_edit(dir, "test").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let record = Record {
        pid: std::process::id(),
        qmp_port: listener.local_addr().unwrap().port(),
        console_port: 0,
        name: NAME.into(),
        qemu_pid: 0,
        ..Default::default()
    };
    control::write(dir, &record).unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        writeln!(
            stream,
            r#"{{"QMP": {{"version": {{"qemu": {{"major": 0, "minor": 0, "micro": 0}}, "package": ""}}, "capabilities": []}}}}"#
        )
        .unwrap();
        for line in BufReader::new(stream.try_clone().unwrap()).lines() {
            let line = line.unwrap();
            if line.contains("query-name") {
                writeln!(stream, r#"{{"return": {{"name": "{NAME}"}}}}"#).unwrap();
            } else if line.contains("quit") {
                writeln!(stream, r#"{{"return": {{}}}}"#).unwrap();
                std::thread::sleep(fold);
                // Stamp first: stop may return the instant the lock drops.
                let released = Instant::now();
                drop(lock);
                return released;
            } else {
                writeln!(stream, r#"{{"return": {{}}}}"#).unwrap();
            }
        }
        panic!("the client left without asking to quit");
    })
}

#[test]
fn stop_waits_for_a_slow_exit() {
    let root = tempfile::tempdir().unwrap();
    let fold = Duration::from_millis(2500);
    let machine = fake_machine(root.path(), fold);
    let started = Instant::now();
    qemu_control::stop(root.path()).unwrap();
    let returned = Instant::now();
    let released = machine.join().unwrap();
    assert!(
        returned >= released,
        "stop returned {:?} before the machine let go",
        released - returned
    );
    assert!(started.elapsed() >= fold, "stop returned during the fold");
    assert!(!control::is_locked(root.path()).unwrap());
}

#[test]
fn stop_of_a_machine_that_is_not_running_is_an_error() {
    let root = tempfile::tempdir().unwrap();
    assert!(qemu_control::stop(root.path()).is_err());
}

/// A stop that was interrupted leaves QEMU folding with its QMP endpoint no
/// longer answering. Stopping again must keep waiting, not report an error.
#[test]
fn a_second_stop_waits_while_qemu_no_longer_answers() {
    let root = tempfile::tempdir().unwrap();
    let lock = control::lock_for_edit(root.path(), "test").unwrap();
    let qmp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = qmp.local_addr().unwrap().port();
    control::write(
        root.path(),
        &Record {
            pid: std::process::id(),
            qmp_port: port,
            console_port: 0,
            name: NAME.into(),
            qemu_pid: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let fold = Duration::from_millis(1500);
    let release = std::thread::spawn(move || {
        // Stop has read the lock once it connects; a busy host can be slow to get there.
        drop(qmp.accept().unwrap());
        std::thread::sleep(fold);
        drop(lock);
    });
    let started = Instant::now();
    qemu_control::stop(root.path()).unwrap();
    assert!(started.elapsed() >= fold, "stop returned during the fold");
    release.join().unwrap();
}

#[test]
fn stop_reports_a_dead_machine_whose_lock_is_free() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("state")).unwrap();
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    drop(silent);
    control::write(
        root.path(),
        &Record {
            pid: std::process::id(),
            qmp_port: port,
            console_port: 0,
            name: NAME.into(),
            qemu_pid: 0,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(qemu_control::stop(root.path()).is_err());
}

#[test]
fn force_stop_of_a_machine_that_is_not_running_is_an_error() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("state")).unwrap();
    control::write(
        root.path(),
        &Record {
            pid: std::process::id(),
            qmp_port: 0,
            console_port: 0,
            name: NAME.into(),
            qemu_pid: 1,
            ..Default::default()
        },
    )
    .unwrap();
    // The machine lock is free: nothing runs, so nothing is killed, whatever
    // pid the record names.
    let error = qemu_control::force_stop(root.path())
        .unwrap_err()
        .to_string();
    assert!(error.contains("not running"), "{error}");
}

#[test]
fn force_stop_will_not_guess_at_a_record_that_does_not_name_qemu() {
    let root = tempfile::tempdir().unwrap();
    let _lock = control::lock_for_edit(root.path(), "test").unwrap();
    control::write(
        root.path(),
        &Record {
            pid: std::process::id(),
            qmp_port: 0,
            console_port: 0,
            name: NAME.into(),
            qemu_pid: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let error = qemu_control::force_stop(root.path())
        .unwrap_err()
        .to_string();
    assert!(error.contains("older origami"), "{error}");
}

/// A force-quit iris machine can leave its record behind, and the process id
/// in it can be another program's when an edit next holds the lock.
#[cfg(unix)]
#[test]
fn an_old_record_does_not_get_another_program_killed() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machine = create(root, "machine", "origin200-1", &[]);
    let mut other = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let record = Record {
        pid: other.id(),
        control_port: control::free_port().unwrap(),
        ..Default::default()
    };
    control::write(&machine, &record).unwrap();
    std::fs::write(machine.join("state/runner.pid"), other.id().to_string()).unwrap();
    let _edit = control::lock_for_edit(&machine, "test").unwrap();
    let path = machine.to_str().unwrap();
    let forced = support::origami(root)
        .args(["stop", "--force", "-m", path])
        .output()
        .unwrap();
    let forced = String::from_utf8_lossy(&forced.stderr).into_owned();
    let survived = other.try_wait().unwrap().is_none();
    let _ = other.kill();
    let _ = other.wait();
    assert!(survived, "an unrelated program was killed");
    let asked = support::fail(root, &["stop", "-m", path]);
    assert!(forced.contains("cannot tell whether"), "{forced}");
    assert!(asked.contains("being changed"), "{asked}");
}

/// In a home shared over NFS, the lock and the record can be another
/// computer's, and the process ids mean nothing here.
#[cfg(target_os = "linux")]
#[test]
fn a_machine_on_another_computer_is_not_force_stopped() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machine = create(root, "machine", "origin200-1", &[]);
    let _runner = control::lock_for_edit(&machine, "test").unwrap();
    let mut other = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    std::fs::write(machine.join("state/runner.pid"), other.id().to_string()).unwrap();
    let record = Record {
        pid: other.id(),
        host: "another-computer".into(),
        control_port: control::free_port().unwrap(),
        ..Default::default()
    };
    control::write(&machine, &record).unwrap();
    let output = support::origami(root)
        .args(["stop", "--force", "-m", machine.to_str().unwrap()])
        .output()
        .unwrap();
    let survived = other.try_wait().unwrap().is_none();
    let _ = other.kill();
    let _ = other.wait();
    assert!(survived, "a program of this computer was killed");
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("running on another-computer"), "{said}");
}

/// A machine run by a stand-in for a separate iris, the shell script `iris`.
#[cfg(unix)]
struct SeparateIris {
    run: std::process::Child,
    record: Record,
}

#[cfg(unix)]
impl SeparateIris {
    fn standin(root: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let iris = root.join(name);
        let machines = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/crates/origami-iris/src/machines.json"
        );
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in\n--help) echo --config --machine --validate --json; exit;;\n--machine*) exec cat {machines};;\n\
             *--validate*) echo '{{\"problems\": []}}'; exit;;\nesac\n{body}\n"
        );
        std::fs::write(&iris, script).unwrap();
        std::fs::set_permissions(&iris, std::fs::Permissions::from_mode(0o755)).unwrap();
        iris
    }

    fn start(root: &std::path::Path, machine: &std::path::Path, script: &str) -> Self {
        let body = format!(
            "port=$(sed -n 's/^monitor_port = //p' \"$2\")\n\
             echo \"no monitor: can't bind 127.0.0.1:$port\"\n{script}"
        );
        let iris = Self::standin(root, "iris", &body);
        let _ = std::fs::remove_file(machine.join("state/iris.toml"));
        let log = std::fs::File::create(root.join("run.log")).unwrap();
        let run = support::origami(root)
            .args(["run", "--engine", "iris", "-m"])
            .arg(machine)
            .arg("--iris")
            .arg(&iris)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        // The serial sockets iris would listen on, which its settings precede.
        let mut serial = None;
        let record = loop {
            if serial.is_none() && machine.join("state/iris.toml").exists() {
                let bind = |line| {
                    let socket = machine.join(format!("state/serial-{line}.sock"));
                    let _ = std::fs::remove_file(&socket);
                    std::os::unix::net::UnixListener::bind(socket).unwrap()
                };
                serial = Some((bind("1"), bind("2")));
            }
            match control::read(machine) {
                Ok(record) if record.pid == run.id() => break record,
                _ => {}
            }
            let said = std::fs::read_to_string(root.join("run.log")).unwrap();
            assert!(Instant::now() < deadline, "the machine did not run: {said}");
            std::thread::sleep(Duration::from_millis(50));
        };
        let started = Self { run, record };
        assert!(started.record.qemu_pid != 0 && started.alive());
        // As iris's own would, the sockets close when it ends.
        let pid = started.record.qemu_pid;
        std::thread::spawn(move || {
            while is_alive(pid) {
                std::thread::sleep(Duration::from_millis(20));
            }
            drop(serial);
        });
        started
    }

    fn alive(&self) -> bool {
        is_alive(self.record.qemu_pid)
    }
}

#[cfg(unix)]
impl Drop for SeparateIris {
    fn drop(&mut self) {
        if self.alive() {
            // SAFETY: the stand-in this test started.
            unsafe { libc::kill(self.record.qemu_pid as libc::pid_t, libc::SIGKILL) };
        }
        let _ = self.run.wait();
    }
}

#[cfg(unix)]
fn is_alive(pid: u32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    // SAFETY: signal 0 only checks that the process exists.
    !stat.contains(") Z ") && unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// The runner of a separate iris must not end while that iris goes on
/// writing to the machine's disks.
#[cfg(unix)]
#[test]
fn a_forced_stop_ends_a_separate_iris() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machine = create(root, "machine", "origin200-1", &[]);
    let iris = SeparateIris::start(root, &machine, "exec sleep 60");
    assert_eq!(iris.record.host, control::this_host());
    let output = support::origami(root)
        .args(["stop", "--force", "-m", machine.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!iris.alive(), "iris still runs after {output:?}");
    assert!(output.status.success(), "{output:?}");
    assert!(!control::path(&machine).exists());
    assert!(!machine.join("state/runner.pid").exists());
}

/// Nothing else can end that iris once its runner is gone, and a second one
/// would write to the same disks.
#[cfg(target_os = "linux")]
#[test]
fn a_separate_iris_saves_its_disks_and_ends_when_its_runner_dies() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machine = create(root, "machine", "origin200-1", &[]);
    // A blank one is removed for iris to fill, which the stand-in does not do.
    std::fs::write(machine.join("state/module0-nvram.raw"), [1; 2048]).unwrap();
    let (finish, saved) = (root.join("finish"), root.join("saved"));
    let script = format!(
        "trap 'until [ -e {} ]; do sleep 0.1; done; echo > {}; exit' TERM\nwhile :; do sleep 0.1; done",
        finish.display(),
        saved.display()
    );
    let mut iris = SeparateIris::start(root, &machine, &script);
    iris.run.kill().unwrap();
    iris.run.wait().unwrap();
    let path = machine.to_str().unwrap();
    let fail = SeparateIris::standin(root, "iris-fail", "exit 1");
    let again = [
        "run",
        "-m",
        path,
        "--engine",
        "iris",
        "--iris",
        fail.to_str().unwrap(),
    ];
    let refused = support::fail(root, &again);
    assert!(refused.contains("still saving"), "{refused}");
    std::fs::write(&finish, "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while iris.alive() {
        assert!(Instant::now() < deadline, "iris outlived its runner");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(saved.exists(), "iris had no time to save its disks");
    SeparateIris::start(root, &machine, "exec sleep 60");
}

/// A running machine whose guest plays `script`.
fn running(root: &std::path::Path, script: &str) -> (std::path::PathBuf, Running) {
    running_with(root, script, &[])
}

fn running_with(
    root: &std::path::Path,
    script: &str,
    extra: &[&str],
) -> (std::path::PathBuf, Running) {
    let machine = create(root, "machine", "origin200-1", &[]);
    let guest = root.join("guest.txt");
    std::fs::write(&guest, script).unwrap();
    let guard = Running::new(root, &machine);
    let output = support::origami(root)
        .env("ORIGAMI_FAKE", format!("guest-file={}", guest.display()))
        .args(["run", "-d", "--display", "none", "-m"])
        .arg(&machine)
        .args(extra)
        .output()
        .unwrap();
    assert!(output.status.success());
    (machine, guard)
}

/// Run `stop --halt` and return its success and standard error.
fn halt(root: &std::path::Path, machine: &std::path::Path, extra: &[&str]) -> (bool, String) {
    let output = support::origami(root)
        .args(["stop", "--halt", "-m"])
        .arg(machine)
        .args(extra)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.success(), said)
}

const SHELL: &str = "out IRIS console login:\\x20\nin root\\r\nout \\r\\n#\\x20\n";

#[test]
fn halt_returns_once_the_guest_has_powered_off() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let script = format!("{SHELL}shell IRIX64\nin halt -p\\r\nwait 500\npoweroff\n");
    let (machine, _guard) = running(root, &script);
    let (halted, said) = halt(root, &machine, &[]);
    assert!(halted, "{said}");
    let info = ok(root, &["info", "-m", machine.to_str().unwrap()]);
    assert!(info.contains("stopped (the guest powered off)"), "{info}");
}

/// Each guest that cannot be halted is left running, with the way out named.
#[test]
fn a_guest_that_cannot_be_halted_is_left_running() {
    let cases = [
        (
            "no power-off",
            format!("{SHELL}shell IRIX64\nin halt -p\\r\n"),
            "did not power off",
        ),
        (
            "password",
            "out IRIS console login:\\x20\nin root\\r\nout \\r\\nPassword:\n".into(),
            "password",
        ),
        // `halt -p` here would power the machine off, so it must not be sent.
        (
            "not IRIX",
            format!("{SHELL}shell Linux\nin halt -p\\r\npoweroff\n"),
            "not IRIX",
        ),
    ];
    for (case, script, why) in cases {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let (machine, _guard) = running(root, &script);
        let (halted, said) = halt(root, &machine, &["--timeout-ms", "5000"]);
        assert!(!halted, "{case}");
        assert!(said.contains(why), "{case}: {said}");
        assert!(
            said.contains("`origami stop` ends it at once"),
            "{case}: {said}"
        );
        assert!(control::is_locked(&machine).unwrap(), "{case}");
    }
}

/// A disposable run's exit note is deleted with its directory.
#[test]
fn halt_of_a_disposable_machine_tells_a_power_off_from_a_crash() {
    for (end, clean) in [("poweroff", true), ("crash", false)] {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let script = format!("{SHELL}shell IRIX64\nin halt -p\\r\nwait 500\n{end}\n");
        let (machine, _guard) = running_with(root, &script, &["--ephemeral"]);
        let (halted, said) = halt(root, &machine, &[]);
        assert_eq!(halted, clean, "{end}: {said}");
        if !clean {
            assert!(said.contains("not by the guest powering off"), "{said}");
        }
    }
}
