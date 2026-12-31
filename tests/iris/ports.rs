//! What a running iris machine leaves open to a web page. A binary of its own,
//! because the contract suite turns iris's monitor on for its whole process.

#![cfg(any(target_os = "linux", target_os = "macos"))]

use origami_core::facade::{Config, Core, CreateRequest, OperationState, StopKind};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The loopback ports on which `pid` listens.
#[cfg(target_os = "linux")]
fn listening(pid: u32) -> Vec<u16> {
    let sockets: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .unwrap()
        .flatten()
        .filter_map(|fd| std::fs::read_link(fd.path()).ok())
        .filter_map(|to| {
            let name = to.to_str()?.strip_prefix("socket:[")?;
            Some(name.trim_end_matches(']').to_owned())
        })
        .collect();
    let mut ports = Vec::new();
    for table in ["tcp", "tcp6"] {
        let table = std::fs::read_to_string(format!("/proc/{pid}/net/{table}")).unwrap();
        for line in table.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields[3] == "0A" && sockets.iter().any(|s| s == fields[9]) {
                let port = fields[1].rsplit(':').next().unwrap();
                ports.push(u16::from_str_radix(port, 16).unwrap());
            }
        }
    }
    ports
}

/// The loopback ports on which `pid` listens.
#[cfg(target_os = "macos")]
fn listening(pid: u32) -> Vec<u16> {
    let out = std::process::Command::new("lsof")
        .args([
            "-nP",
            "-a",
            "-p",
            &pid.to_string(),
            "-iTCP",
            "-sTCP:LISTEN",
            "-Fn",
        ])
        .output()
        .expect("run lsof");
    // lsof exits 1 with empty stderr when a process has no matching sockets.
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() || (out.status.code() == Some(1) && stderr.trim().is_empty()),
        "lsof failed ({:?}): {stderr}",
        out.status
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix('n'))
        .filter_map(|addr| addr.rsplit(':').next()?.parse().ok())
        .collect()
}

#[test]
fn listening_detects_a_tcp_listener() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let open = listening(std::process::id());
    assert!(open.contains(&port), "expected {port} in {open:?}");
}

/// Waits until `text` returns something that `done` accepts.
fn wait_for(what: &str, text: impl Fn() -> String, done: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let now = text();
        if done(&now) {
            return now;
        }
        assert!(Instant::now() < deadline, "{what}: {now}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The runner opens no TCP listener for any iris machine.
#[test]
fn no_iris_machine_serves_its_monitor_or_a_serial_line_on_a_port() {
    let root = tempfile::tempdir().unwrap();
    let engine = origami_iris::IrisEngine::new(env!("CARGO_BIN_EXE_origami"));
    let core = Core::new(Config::new(root.path()), vec![Arc::new(engine)], None).unwrap();
    let offerings = core.catalogue().unwrap().into_iter();
    let machines: Vec<_> = offerings.map(|o| o.id).collect();
    for preset in ["origin200.2", "origin2000-deskside.2", "onyx2-deskside.2-2"] {
        assert!(machines.iter().any(|id| id == preset), "{preset}");
    }
    for preset in ["tezro.4", "origin3200.4-4", "onyx3000.4-4"] {
        assert!(machines.iter().any(|id| id == preset), "{preset}");
    }
    // A few at a time: most of the time is the Origin 3000 PROMs reaching their first line.
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(id) = machines.get(next.fetch_add(1, Ordering::SeqCst)) {
                    start_without_a_listener(&core, root.path(), id);
                }
            });
        }
    });
}

/// Start machine `id`, look for the ports its runner listens on, and stop it.
fn start_without_a_listener(core: &Core, root: &Path, id: &str) {
    let name = format!("m-{id}");
    let created = core
        .create_machine(CreateRequest {
            name: name.clone(),
            offering: id.to_owned(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.wait(None), OperationState::Succeeded, "{id}");
    let machine = core
        .start_machine(&name)
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    let dir = root.join(&name);
    let read = |path: &Path| {
        let bytes = std::fs::read(path).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    };

    // The system controller's line prints whatever the PROM's console is.
    if ["fuel.", "tezro.", "origin3200.", "onyx3000."]
        .iter()
        .any(|kind| id.starts_with(kind))
    {
        wait_for(
            &format!("{id}'s console"),
            || read(&dir.join("logs/serial.log")),
            |text| !text.trim().is_empty(),
        );
    }
    let log = read(&dir.join("logs/runner.log"));
    assert!(!log.contains("Monitor listening on "), "{id}: {log}");
    let record = origami_machine::control::read(&dir).unwrap();
    assert_eq!((record.control_port, record.engine_console), (0, 0), "{id}");
    let open = listening(record.pid);
    assert!(open.is_empty(), "{id} listens on {open:?}: {log}");
    println!("{id}: started, 0 TCP listeners");
    let stopped = machine.stop(StopKind::Clean).unwrap().wait(None);
    assert_eq!(stopped, OperationState::Succeeded, "{id}");
    let removed = std::fs::remove_dir_all(&dir);
    assert!(removed.is_ok(), "{id}: {removed:?}");
}
