//! Contract tests: the product's own commands against the real QEMU runtime
//! the product is pinned to, with no guest running. Every machine starts
//! paused (`-S`), so QEMU parses and accepts each argument the product
//! builds, and the machine list the fake serves is checked against the real
//! one. A change in QEMU that breaks the product shows here, not in a guest.
//!
//! They need a runtime directory: `ORIGAMI_RUNTIME_DIR` names the one
//! holding `qemu-system-mips64`, `qemu-img` and `qemu-sgi-machine-init`.
//! A plain `cargo test` lists these as ignored.
//!
//!     ORIGAMI_RUNTIME_DIR=DIR cargo test --test runtime -- --include-ignored

#[path = "../support/mod.rs"]
mod support;

use origami_core::{Change, FirmwareRequest, MachineSpec};
use origami_engine::Engine;
use origami_qemu::QemuEngine;
use qapi::qmp;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdout, Command, Output, Stdio};
use std::sync::Mutex;
use std::time::Duration;

/// The runtime directory the tests were pointed at.
fn runtime() -> PathBuf {
    let dir = std::env::var_os("ORIGAMI_RUNTIME_DIR").unwrap_or_else(|| {
        panic!("ORIGAMI_RUNTIME_DIR names no QEMU runtime; set it to run these tests")
    });
    let dir = PathBuf::from(dir);
    assert!(
        dir.join(if cfg!(windows) {
            "qemu-system-mips64.exe"
        } else {
            "qemu-system-mips64"
        })
        .is_file(),
        "{} holds no qemu-system-mips64",
        dir.display()
    );
    dir
}

/// The QEMU engine, which reads the machine list once. Every `origami` command reads it again,
/// at over a second each in a debug build, so only what needs the program runs it.
fn engine() -> &'static QemuEngine {
    static ENGINE: std::sync::LazyLock<QemuEngine> = std::sync::LazyLock::new(|| {
        runtime();
        QemuEngine::new(origami_qemu::Runtime::locate().expect("the origami test executable"))
    });
    &ENGINE
}

/// The real machine list.
fn machines() -> std::sync::Arc<origami_machine::Description> {
    engine().describe().unwrap()
}

fn origami(root: &Path, args: &[&OsStr]) -> Output {
    Command::new(support::ORIGAMI)
        .args(args)
        .env("ORIGAMI_RUNTIME_DIR", runtime())
        .env("ORIGAMI_CACHE_DIR", root.join("cache"))
        .env_remove("ORIGAMI_FAKE")
        .output()
        .unwrap()
}

/// `origami command machine`, or why it failed.
fn run(root: &Path, command: &str, machine: &Path, extra: &[&str]) -> Result<Output, String> {
    let mut args: Vec<&OsStr> = command.split_whitespace().map(OsStr::new).collect();
    if command != "create" {
        args.push(OsStr::new("-m"));
    }
    args.push(machine.as_os_str());
    args.extend(extra.iter().map(OsStr::new));
    let output = origami(root, &args);
    if output.status.success() {
        Ok(output)
    } else {
        Err(format!(
            "{command}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Start `machine` paused, ask QEMU over QMP what it is doing, and stop it.
/// QEMU must accept every argument the product builds for the machine,
/// open its storage and answer on QMP. A machine that has not been told to
/// run reports `prelaunch`; `paused` is what it reports after `stop`.
fn start_and_stop(root: &Path, machine: &Path) -> Result<(), String> {
    let _turn = one_at_a_time();
    start_paused(root, machine)?;
    let _guard = support::Running::new(root, machine);
    let record = origami_machine::control::read(machine).map_err(|error| error.to_string())?;
    let mut qmp =
        origami_qemu::control::verified_qmp(&record).map_err(|error| error.to_string())?;
    let status = qmp
        .execute(&qmp::query_status {})
        .map_err(|error| error.to_string())?;
    // QEMU serves one QMP client at a time, and `stop` is another.
    drop(qmp);
    if status.status != qmp::RunState::prelaunch {
        return Err(format!("QEMU did not wait for `cont`: {:?}", status.status));
    }
    run(root, "stop", machine, &[])?;
    wait_stopped(machine)
}

/// Windows charges a started machine its whole RAM against the commit limit, so there
/// one machine runs at a time, from its start until it is stopped and reaped.
fn one_at_a_time() -> Option<std::sync::MutexGuard<'static, ()>> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    cfg!(windows).then(|| ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner()))
}

fn start_paused(root: &Path, machine: &Path) -> Result<(), String> {
    let start = ["-d", "--display", "none", "--hold"];
    run(root, "run", machine, &start).map_err(|error| {
        let log = fs::read_to_string(machine.join("logs/runner.log")).unwrap_or_default();
        format!("{error}\n{log}")
    })?;
    Ok(())
}

fn wait_stopped(machine: &Path) -> Result<(), String> {
    for _ in 0..200 {
        if !origami_machine::control::is_locked(machine).map_err(|error| error.to_string())? {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("QEMU did not stop".into())
}

/// Kills `machine` when dropped, so a failed test leaves no QEMU behind.
struct KillOnDrop<'a>(&'a Path, &'a Path);

impl Drop for KillOnDrop<'_> {
    fn drop(&mut self) {
        let _ = run(self.0, "stop", self.1, &["-f"]);
    }
}

/// QMP of a machine that must be running; if it does not answer, say whether QEMU is alive.
fn running_qmp(machine: &Path) -> origami_qemu::control::Qmp {
    let record = origami_machine::control::read(machine).unwrap();
    origami_qemu::control::verified_qmp(&record).unwrap_or_else(|error| {
        let pids = format!("{},{}", record.pid, record.qemu_pid);
        let alive = Command::new("ps")
            .args(["-o", "pid,stat,etime,rss,command", "-p", &pids])
            .output()
            .map_or_else(
                |e| e.to_string(),
                |ps| String::from_utf8_lossy(&ps.stdout).into_owned(),
            );
        let log = fs::read_to_string(machine.join("logs/runner.log")).unwrap_or_default();
        panic!("{error}; runner,QEMU {pids}:\n{alive}\n{log}")
    })
}

/// Run a `qemu-io` command on a drive of the running machine. The monitor
/// answers with nothing, or with the command's error.
fn qemu_io(machine: &Path, device: &str, command: &str) -> String {
    let mut qmp = running_qmp(machine);
    qmp.execute(&qmp::human_monitor_command {
        command_line: format!("qemu-io {device} \"{command}\""),
        cpu_index: None,
    })
    .unwrap()
}

/// The running machine's one writable disk: its drive, image format and file.
fn writable_disk(machine: &Path) -> (String, String, String) {
    let mut qmp = running_qmp(machine);
    let mut disks: Vec<_> = qmp
        .execute(&qmp::query_block {})
        .unwrap()
        .into_iter()
        .filter(|block| block.device.starts_with("drive"))
        .filter_map(|block| {
            let medium = block.inserted?;
            (!medium.ro).then_some((block.device, medium.drv, medium.file))
        })
        .collect();
    assert_eq!(disks.len(), 1, "{disks:?}");
    disks.remove(0)
}

/// Windows cannot keep a raw image as it is, so it refuses these starts.
/// Elsewhere the guest's write must land outside the image.
#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn a_start_leaves_an_image_that_is_to_be_kept_as_it_was() {
    let _turn = one_at_a_time();
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machines = machines();
    let build = &origami_machine::preset(&machines, "origin200-1").unwrap();
    let cases: [(&str, &[&str], &[&str], &str); 2] = [
        ("overlay", &["--overlay"], &[], "keep its changes apart"),
        (
            "ephemeral",
            &[],
            &["--ephemeral"],
            "discard a run's changes",
        ),
    ];
    for (name, attach_with, run_with, refusal) in cases {
        let machine = create(root, name, "origin200-1", build, None).unwrap();
        let image = root.join(format!("{name}.raw"));
        fs::write(&image, vec![0; 1 << 20]).unwrap();
        let hash = || origami_machine::sha256_hex(&fs::read(&image).unwrap());
        let before = hash();
        let mut attach = vec!["--type", "disk", "--target", "1"];
        attach.extend(attach_with);
        attach.push(image.to_str().unwrap());
        run(root, "drive attach", &machine, &attach).unwrap();

        let mut start = vec!["-d", "--display", "none", "--engine-arg=-S"];
        start.extend(run_with);
        let started = run(root, "run", &machine, &start);
        // A start that should have been refused writes too, to show in the hash.
        if let Ok(output) = &started {
            let said = String::from_utf8_lossy(&output.stdout);
            let disposable = said.lines().find_map(|l| l.strip_prefix("ephemeral: "));
            let running = disposable.map_or(machine.clone(), PathBuf::from);
            let _guard = KillOnDrop(root, &running);
            let (device, _, _) = writable_disk(&running);
            assert_eq!(qemu_io(&running, &device, "write -P 0x5a 0 64k"), "");
            run(root, "stop", &running, &["-f"]).unwrap();
        }
        assert_eq!(hash(), before, "{name}: the image changed");
        if cfg!(unix) {
            started.unwrap();
        } else {
            let error = started.unwrap_err();
            assert!(error.contains(refusal), "{name}: {error}");
        }
    }
}

/// A force stop kills QEMU, and what it had told the guest was written must
/// still be on the disk.
#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn a_stopped_qemu_keeps_the_writes_it_acknowledged() {
    const WRITES: [&str; 5] = [
        "-P 0x11 0 64k",
        "-P 0x22 1M 64k",
        "-P 0x33 3M 4k",
        "-P 0x44 6M 128k",
        // Over part of an earlier write.
        "-P 0x55 1M 4k",
    ];
    const READS: [&str; 5] = [
        "-P 0x11 0 64k",
        "-P 0x55 1M 4k",
        "-P 0x22 1028k 60k",
        "-P 0x33 3M 4k",
        "-P 0x44 6M 128k",
    ];
    let _turn = one_at_a_time();
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machines = machines();
    let build = &origami_machine::preset(&machines, "origin200-1").unwrap();
    // 8 MiB with 4 KiB hunks.
    let base = root.join("base.chd");
    let chd = include_bytes!("../../crates/origami-qemu/tests/fixtures/synthetic.chd");
    fs::write(&base, chd).unwrap();
    for name in ["chd", "qcow2"] {
        let machine = create(root, name, "origin200-1", build, None).unwrap();
        if name == "chd" {
            let image = base.to_str().unwrap();
            let attach = ["--type", "disk", "--target", "1", "--overlay", image];
            run(root, "drive attach", &machine, &attach).unwrap();
        } else {
            run(root, "drive create", &machine, &["16"]).unwrap();
        }
        let check = |device: &str| {
            for read in READS {
                let reply = qemu_io(&machine, device, &format!("read {read}"));
                assert_eq!(reply, "", "{name}: read {read}");
            }
        };
        let _guard = KillOnDrop(root, &machine);

        start_paused(root, &machine).unwrap();
        let (device, format, file) = writable_disk(&machine);
        // A ready-made disk gets a qcow2 overlay on Unix, and QEMU's CHD diff elsewhere.
        let overlaid = name == "chd";
        let expected = if overlaid && !cfg!(unix) {
            "chd"
        } else {
            "qcow2"
        };
        assert_eq!(format, expected, "{name}: {file}");
        if overlaid && cfg!(unix) {
            assert!(file.contains("/state/overlays/"), "{file}");
        }
        for write in WRITES {
            let reply = qemu_io(&machine, &device, &format!("write {write}"));
            assert_eq!(reply, "", "{name}: write {write}");
        }
        check(&device);
        if overlaid && !cfg!(unix) {
            assert!(root.join("base.chd.diff.chd").is_file(), "no CHD diff");
        }
        // A read of the wrong bytes has to show, or the reads prove nothing.
        let wrong = qemu_io(&machine, &device, "read -P 0xaa 0 64k");
        assert!(wrong.contains("verification failed"), "{name}: {wrong:?}");
        run(root, "stop", &machine, &["-f"]).unwrap();
        wait_stopped(&machine).unwrap();

        start_paused(root, &machine).unwrap();
        check(&device);
        run(root, "stop", &machine, &["-f"]).unwrap();
        wait_stopped(&machine).unwrap();
    }
}

/// A synthetic image of a size the init tool accepts for `kind`: a MIPS
/// branch-to-self and its delay slot, zero-padded. It is not SGI firmware.
fn synthetic_image(path: &Path, kind: &str) -> Vec<u8> {
    let size = match kind {
        // An IP35 image must decode to exactly the PROM size QEMU loads.
        "ip35-prom" => 1_476_264,
        // QEMU takes an Itanium machine's firmware at this size only.
        "snprom" => 6 * 1024 * 1024,
        // An Indigo reads its PROM file at each start, at the exact size.
        "ip20-prom" => 512 * 1024,
        "ip12-prom" => 256 * 1024,
        "visws-prom" => 512 * 1024,
        "snprom-shub2" => 12 * 1024 * 1024,
        _ => 64 * 1024,
    };
    let mut image = vec![0x10, 0x00, 0xff, 0xff, 0, 0, 0, 0];
    image.resize(size, 0);
    fs::write(path, &image).unwrap();
    image
}

/// A machine from `preset` with synthetic PROMs; its directory.
fn create(
    root: &Path,
    name: &str,
    preset: &str,
    build: &origami_machine::Build,
    memory_per_node_mib: Option<u32>,
) -> Result<PathBuf, String> {
    let machine = root.join(name);
    let mut firmware = FirmwareRequest::default();
    for input in &build.firmware {
        let image = root.join(format!("{name}-{}.bin", input.name));
        synthetic_image(&image, &input.kind);
        if input.name == "boot-prom" {
            firmware.boot_prom = Some(image);
        } else {
            firmware.io_prom = Some(image);
        }
    }
    let spec = MachineSpec {
        firmware,
        memory_per_node_mib,
        ..MachineSpec::new(&machine, preset)
    };
    origami_core::create(engine(), &spec).map_err(|error| format!("create: {error}"))?;
    Ok(machine)
}

/// Whether the QEMU that runs the configuration was built with its machine type. The
/// release leaves out the O2's, which only a test build has.
fn builds_machine_type(build: &origami_machine::Build) -> bool {
    static TYPES: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());
    let runtime = origami_qemu::Runtime::locate().expect("the origami test executable");
    let mut types = TYPES.lock().unwrap();
    let listed = types
        .entry(runtime.qemu_for_build(build))
        .or_insert_with_key(|qemu| {
            let out = Command::new(qemu).args(["-machine", "help"]).output();
            String::from_utf8_lossy(&out.unwrap().stdout).into_owned()
        });
    listed
        .lines()
        .any(|line| line.split_whitespace().next() == Some(&build.product))
}

/// The machines with no PS/2 ports, which get USB input.
const USB_ONLY: &[&str] = &[
    "onyx3000",
    "onyx3400",
    "origin3200",
    "origin3400",
    "origin3800",
    "origin3900",
];

/// MiB of memory the host can give a new process, where it says (Linux).
fn available_mib() -> Option<u64> {
    let meminfo = fs::read_to_string("/proc/meminfo").ok()?;
    let line = meminfo.lines().find(|l| l.starts_with("MemAvailable:"))?;
    Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? / 1024)
}

/// Create `name` from its preset, check its storage and arguments, and start
/// it paused; what went wrong, if anything.
fn check_preset(root: &Path, name: &str, build: &origami_machine::Build) -> Vec<String> {
    let mut failures = Vec::new();
    // QEMU maps all guest RAM up front, so the smallest memory the configuration
    // accepts is enough to start it; a preset still too big is not started.
    let min_memory = *build.memory.accepted.iter().min().unwrap();
    let folder = format!("{name}, with comma");
    let machine = match create(root, &folder, name, build, Some(min_memory)) {
        Ok(machine) => machine,
        Err(error) => {
            failures.push(format!("{name}: {error}"));
            return failures;
        }
    };
    for item in &build.stores {
        let path = origami_machine::stores::state_path(&machine, item);
        match fs::metadata(&path) {
            Ok(metadata) if metadata.len() == item.size => (),
            other => failures.push(format!("{name}: {}: {other:?}", path.display())),
        }
    }
    // The machine has the system disk its machine list offers, so QEMU
    // is also handed that drive.
    let disk = Change::CreateDisk { size_mib: 16 };
    let disk = origami_core::apply_change(engine(), &machine, &disk);
    match disk.map_err(|error| error.to_string()) {
        Ok(_) => {
            let image = machine.join("drives/system.qcow2");
            let head = fs::read(&image).unwrap_or_default();
            if head.get(..4) != Some(b"QFI\xfb") {
                failures.push(format!("{name}: qemu-img made no qcow2 image"));
            }
        }
        Err(error) if error.contains("no system disk target") => {}
        Err(error) => failures.push(format!("{name}: {error}")),
    }
    let result = origami_core::validate(engine(), &machine)
        .map_err(|error| format!("validate: {error}"))
        .and_then(|_| run(root, "info", &machine, &["--command"]))
        .and_then(|shown| {
            // Only an Origin 3000, whose I-brick has no PS/2, gets USB
            // input; Fuel and Tezro keep theirs.
            let shown = String::from_utf8_lossy(&shown.stdout).into_owned();
            let usb =
                shown.contains(" -device usb-kbd,bus=usb-bus.0 -device usb-mouse,bus=usb-bus.0");
            if usb == USB_ONLY.contains(&&*build.product) && !shown.contains("usb-tablet") {
                Ok(())
            } else {
                Err(format!("show-command USB input is {usb}: {shown}"))
            }
        })
        .and_then(|_| {
            // QEMU maps all guest RAM up front, every node's: a preset whose
            // smallest total exceeds what the host has cannot start.
            let total = u64::from(min_memory) * u64::from(build.nodes);
            let too_big = available_mib().filter(|have| total > *have);
            if let Some(have) = too_big {
                eprintln!("{name}: not started, needs {total} MiB and the host has {have}");
                Ok(())
            } else if builds_machine_type(build) {
                start_and_stop(root, &machine)
            } else {
                Ok(())
            }
        });
    if let Err(error) = result {
        failures.push(format!("{name}: {error}"));
    }
    failures
}

#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn every_preset_creates_reopens_and_starts_paused() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machines = machines();
    let mut failures = Vec::new();
    // Each starter must name a configuration of this QEMU, and the registry
    // must have every image kind a preset's configuration reads.
    let iris = origami_iris::IrisEngine::new(PathBuf::from(support::ORIGAMI))
        .describe()
        .unwrap();
    for profile in &origami_machine::vocabulary::get().starters {
        // The Indy, Indigo2 and iris's Octane2 are iris's, not QEMU's.
        if origami_machine::preset(&iris, &profile.id).is_ok() {
            continue;
        }
        // Unlisted machines (e.g. ia64 Altix/Prism on a separate QEMU binary)
        // are omitted when this runtime does not build them.
        if origami_machine::vocabulary::get().unlisted(&profile.product) {
            continue;
        }
        if let Err(error) = origami_machine::preset(&machines, &profile.id) {
            failures.push(format!("{}: {error}", profile.id));
        }
    }
    let manifest = origami_machine::assets::manifest().unwrap();
    // Only presets create machines, so a configuration with no preset, such as
    // the O2 whose PROM has no download, needs none.
    for (_, build) in origami_machine::presets(&machines) {
        for input in &build.firmware {
            if manifest.get(&input.kind).is_err() {
                failures.push(format!("{}: no {} download", build.product, input.kind));
            }
        }
    }
    // A few at a time: most of a start is QEMU allocating and the product
    // waiting for it, and each command asks a fresh QEMU for its machine list.
    let workers = 4;
    let presets = origami_machine::presets(&machines);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some((name, build)) = presets.get(index) else {
                    break;
                };
                let failed = check_preset(root, name, build);
                found.lock().unwrap().extend(failed);
            });
        }
    });
    failures.extend(found.into_inner().unwrap());
    // The init tool refuses an image the machine does not read.
    let image = root.join("ip27.bin");
    synthetic_image(&image, "ip27-prom");
    let image = image.to_str().unwrap();
    let machine = root.join("origin200 with an IO PROM");
    match run(
        root,
        "create",
        &machine,
        &[
            "--preset",
            "origin200-1",
            "--prom",
            image,
            "--io-prom",
            image,
        ],
    ) {
        Err(error) if error.contains("takes no --io-prom") && !machine.exists() => (),
        other => failures.push(format!("origin200-1 with --io-prom: {other:?}")),
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every way the product connects a machine to a network, on the preset
/// every other test starts. The host-dependent modes need a device or a
/// daemon and are left to the functional and integration tests.
#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn each_network_mode_starts_paused() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machines = machines();
    let build = &origami_machine::preset(&machines, "origin200-1").unwrap();
    let code = root.join("code");
    fs::create_dir(&code).unwrap();
    let peer = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("tcp:{}", peer.local_addr().unwrap());
    let forward_port = origami_machine::control::free_port().unwrap().to_string();
    let cases: [(&str, Vec<&str>); 5] = [
        ("user", vec![]),
        ("none", vec!["--mode", "none"]),
        (
            "private",
            vec!["--mode", "private", "--endpoint", endpoint.as_str()],
        ),
        // Without an endpoint, `run` hosts the private network itself.
        ("hosted", vec!["--mode", "private"]),
        ("shared", vec![]),
    ];
    let mut failures = Vec::new();
    for (name, network) in cases {
        let machine = create(root, name, "origin200-1", build, None).unwrap();
        let mut set = vec!["--mode", "user"];
        if !network.is_empty() {
            set = network;
        }
        let result = run(root, "net set", &machine, &set)
            .and_then(|_| {
                if name == "user" {
                    run(
                        root,
                        "net forward add",
                        &machine,
                        &["web", &format!("{forward_port}:80/tcp")],
                    )
                    .map(drop)
                } else if name == "shared" {
                    run(
                        root,
                        "share add",
                        &machine,
                        &["src", code.to_str().unwrap()],
                    )
                    .map(drop)
                } else {
                    Ok(())
                }
            })
            .and_then(|_| start_and_stop(root, &machine));
        if let Err(error) = result {
            failures.push(format!("{name}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The harness has to be able to see QEMU refuse: an argument it does not
/// know must fail the start, with QEMU's own message.
#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn qemu_refusing_an_argument_fails_the_start() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machines = machines();
    let build = &origami_machine::preset(&machines, "origin200-1").unwrap();
    let machine = create(root, "machine", "origin200-1", build, None).unwrap();
    let error = run(
        root,
        "run",
        &machine,
        &[
            "-d",
            "--display",
            "none",
            "--engine-arg=-S",
            "--engine-arg=-no-such-option",
        ],
    )
    .unwrap_err();
    assert!(error.contains("machine failed to start"), "{error}");
    assert!(error.contains("no-such-option"), "{error}");
}

/// The machine list the fake runtime serves is cut from a real QEMU's
/// reply and says so in `tests/fixtures/generate-machines.py`. When QEMU's
/// list changes under a field the tests copy, the fake would go on serving
/// the old one and the component tests would pass against a description that
/// no longer exists.
#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn the_fakes_machine_list_is_cut_from_the_real_one() {
    let real = real_machine_list();
    let described = real.get("machines").is_some();
    let name = if described {
        "describe-mips64.json"
    } else {
        "sgi-machines.json"
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let fixture: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(path.join(name)).unwrap()).unwrap();
    assert_eq!(
        fixture["version"], real["version"],
        "the machine list version moved"
    );
    assert_eq!(fixture["schema"], real["schema"], "the schema moved");
    let keys: &[&str] = match described {
        true => &["machines", "modules", "properties"],
        false => &["offerings", "topologies", "setting-definitions"],
    };
    let mut stale = Vec::new();
    for &key in keys {
        for record in fixture[key].as_array().unwrap() {
            if !real[key]
                .as_array()
                .unwrap()
                .iter()
                .any(|candidate| is_cut_from(record, candidate))
            {
                stale.push(format!("{key}: {record}"));
            }
        }
    }
    assert!(
        stale.is_empty(),
        "regenerate tests/fixtures/{name} with generate-machines.py; the real list has no record for:\n{}",
        stale.iter().map(|record| record.chars().take(300).collect::<String>()).collect::<Vec<_>>().join("\n")
    );
}

/// Whether every field of `cut` is in `whole`, with the same value.
fn is_cut_from(cut: &serde_json::Value, whole: &serde_json::Value) -> bool {
    match (cut, whole) {
        (serde_json::Value::Object(cut), serde_json::Value::Object(whole)) => {
            cut.iter().all(|(key, value)| {
                whole
                    .get(key)
                    .is_some_and(|other| is_cut_from(value, other))
            })
        }
        (serde_json::Value::Array(cut), serde_json::Value::Array(whole)) => {
            cut.len() == whole.len() && cut.iter().zip(whole).all(|(a, b)| is_cut_from(a, b))
        }
        _ => cut == whole,
    }
}

/// QEMU's `query-sgi-machines` reply, unparsed.
fn real_machine_list() -> serde_json::Value {
    RealQemu::start("mips64").execute("query-sgi-machines", serde_json::json!({}))
}

/// A QEMU with no machine, to ask over QMP by hand.
struct RealQemu(std::process::Child, std::io::Lines<BufReader<ChildStdout>>);

impl RealQemu {
    fn start(arch: &str) -> Self {
        let suffix = if cfg!(windows) { ".exe" } else { "" };
        let mut child = Command::new(runtime().join(format!("qemu-system-{arch}{suffix}")))
            .args(["-M", "none", "-qmp", "stdio"])
            .args(["-nodefaults", "-display", "none"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        lines.next().unwrap().unwrap(); // greeting
        let mut qemu = Self(child, lines);
        qemu.execute("qmp_capabilities", serde_json::json!({}));
        qemu
    }

    fn execute(&mut self, command: &str, arguments: serde_json::Value) -> serde_json::Value {
        let request = serde_json::json!({"execute": command, "arguments": arguments});
        writeln!(self.0.stdin.as_mut().unwrap(), "{request}").unwrap();
        let reply = self.1.next().unwrap().unwrap();
        serde_json::from_str::<serde_json::Value>(&reply).unwrap()["return"].take()
    }
}

impl Drop for RealQemu {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The runtime's own tools answer, so a layout or packaging change that
/// loses one shows here.
#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn the_runtime_carries_its_tools() {
    let root = tempfile::tempdir().unwrap();
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    for tool in [
        "qemu-system-mips64",
        "qemu-system-ia64",
        "qemu-system-i386",
        "qemu-img",
        "qemu-sgi-machine-init",
    ] {
        assert!(
            runtime().join(format!("{tool}{suffix}")).is_file(),
            "{tool}"
        );
    }
    let rom = runtime().join("../../share/origami/qemu/pxe-eepro100.rom");
    assert!(rom.is_file());
    let img = Command::new(runtime().join(format!("qemu-img{suffix}")))
        .arg("--version")
        .output()
        .unwrap();
    assert!(img.status.success());
    let version = String::from_utf8_lossy(&origami(root.path(), &[OsStr::new("version")]).stdout)
        .into_owned();
    assert!(!version.contains("QEMU not found"), "{version}");
}

/// Machines Origami 0.5.1 made name the Tezro and Onyx 350 topologies it
/// listed then. They take the description's node-board names, keep their state, and
/// start on this QEMU.
#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn machines_with_the_051_topology_names_upgrade_and_start() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machines = machines();
    for (preset, old) in [
        ("tezro", "tezro-tower-multi"),
        ("onyx350", "onyx350-compat"),
    ] {
        let build = &origami_machine::preset(&machines, preset).unwrap();
        let machine = root.join(preset);
        let mut args: Vec<OsString> = vec!["--preset".into(), preset.into()];
        for input in &build.firmware {
            let image = root.join(format!("{preset}-{}.bin", input.name));
            synthetic_image(&image, &input.kind);
            args.extend(["--prom".into(), image.into()]);
        }
        let args: Vec<_> = args.iter().map(|arg| arg.to_str().unwrap()).collect();
        run(root, "create", &machine, &args).unwrap();
        // 0.5.1 wrote the old topology name, in one file.
        let file = origami_machine::read_machine(&machine).unwrap();
        let m = &file.machine;
        let mut text = format!(
            "format = 5\n[machine]\ntopology = \"{old}\"\npopulation = {:?}\nmodel = \"{}\"\n\
             nodes = {}\ncpus_per_node = {}\nmemory_per_node = \"{}\"\n\
             [identity]\nmac = \"{}\"\n[engine]\nid = \"qemu\"\n",
            build.cpus_per_node,
            m.product,
            build.nodes,
            m.cpus_per_node(),
            m.memory_per_node,
            file.identity.as_ref().unwrap().mac
        );
        for pipe in &file.pipe {
            text += &format!(
                "[[pipe]]\nslot = \"{}\"\nfamily = \"{}\"\nproduct = \"{}\"\n",
                pipe.slot, pipe.family, pipe.product
            );
        }
        fs::write(machine.join("machine.toml"), text).unwrap();
        fs::remove_file(machine.join("host.toml")).unwrap();
        let before = fs::read(machine.join(format!("state/{}.raw", build.stores[0].name))).unwrap();

        origami_core::validate(engine(), &machine).unwrap();
        origami_core::upgrade(engine(), &machine, None, None).unwrap();
        origami_core::validate(engine(), &machine).unwrap();
        let after = fs::read(machine.join(format!("state/{}.raw", build.stores[0].name))).unwrap();
        assert!(
            before == after,
            "{preset}: the upgrade changed the machine's state"
        );
        start_and_stop(root, &machine).unwrap();
    }
}

#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn format1_origin2000_without_a_topology_upgrades_and_starts() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let machine = root.join("origin2000");
    for sub in ["firmware", "drives", "logs", "state/node-proms"] {
        fs::create_dir_all(machine.join(sub)).unwrap();
    }
    fs::write(
        machine.join("machine.toml"),
        "format = 1\n\n[machine]\nmodel = \"origin2000\"\nnodes = 4\ncpus_per_node = 2\n\
         memory_per_node = \"64MiB\"\ngraphics = \"none\"\n\n[firmware]\n\
         image = \"firmware/prom.bin\"\n\n[network]\nmode = \"user\"\n",
    )
    .unwrap();
    let prom = synthetic_image(&machine.join("firmware/prom.bin"), "ip27-prom");
    // Origami 0.1.1 built each node's flash from the PROM, erased past it.
    for node in 1..=4 {
        let mut flash = vec![0xff; 1048576];
        flash[..prom.len()].copy_from_slice(&prom);
        flash[prom.len()] = node;
        fs::write(
            machine.join(format!("state/node-proms/node{node}.bin")),
            flash,
        )
        .unwrap();
    }
    fs::write(machine.join("state/nvram0.raw"), vec![0x5a; 32768]).unwrap();
    fs::write(machine.join("state/nvram0.raw.clock"), [0; 16]).unwrap();
    let io_prom = root.join("io6prom.bin");
    synthetic_image(&io_prom, "io6-prom");

    origami_core::upgrade(engine(), &machine, None, Some(&io_prom)).unwrap();
    for node in 0..4u8 {
        let flash = fs::read(machine.join(format!("state/node{node}-flash.raw"))).unwrap();
        assert_eq!(flash[prom.len()], node + 1, "node {node} flash");
    }
    assert_eq!(
        fs::read(machine.join("state/nvram0.raw")).unwrap(),
        [0x5a; 32768]
    );
    origami_core::validate(engine(), &machine).unwrap();
    start_and_stop(root, &machine).unwrap();
}

/// QEMU numbers the parts of a machine through all its modules. The files of a
/// module must not go by a number that another module changes.
#[test]
#[ignore = "needs the QEMU runtime: set ORIGAMI_RUNTIME_DIR"]
fn a_module_keeps_its_files_when_others_come_and_go() {
    use origami_machine::describe::{Ask, Request};
    use origami_machine::modules::Module;
    let mut machines = (*machines()).clone();
    // The engine starts a QEMU for each question, and there are hundreds here.
    let programs = std::sync::Mutex::new(HashMap::new());
    machines.ask = Some(Ask::new(move |machine, request| {
        let mut programs = programs.lock().unwrap();
        let qemu = programs
            .entry(machine.target.clone())
            .or_insert_with(|| RealQemu::start(&machine.target));
        let asked = serde_json::json!({"machine": machine.name, "modules": request.modules});
        let mut reply = qemu.execute("check-sgi-machine", asked);
        let mut configuration = reply["configuration"].take();
        if configuration.is_null() || reply["problems"] != serde_json::json!([]) {
            return Err(vec![]);
        }
        configuration["machine"] = machine.name.as_str().into();
        Ok(configuration)
    }));
    let mut failures = vec![];
    for machine in &machines.machines {
        let find = |modules: &[Module]| {
            let request = Request {
                product: machine.name.clone(),
                modules: modules.to_vec(),
                ..Request::default()
            };
            machines.find(&request).ok()
        };
        let mut compared = 0;
        for kind in &machine.modules {
            let known = machines.module(kind).unwrap();
            let standard = find(&[]).unwrap().modules;
            let (like, others): (Vec<_>, Vec<_>) = standard
                .into_iter()
                .partition(|module| module.kind == *kind);
            let full = known.processors.first().map(|p| p.cpus_per_node[0]);
            let nodes = match like.first() {
                Some(module) => module.nodes.clone(),
                None => vec![full.unwrap_or(0); known.nodes as usize],
            };
            let four: Vec<Module> = (1..=4)
                .map(|n| Module {
                    at: match &known.letter {
                        Some(letter) => format!("001{letter}{:02}", 30 + n),
                        None => format!("{}", n + others.len()),
                    },
                    kind: kind.clone(),
                    nodes: nodes.clone(),
                    partition: None,
                })
                .collect();
            let alone = [&others[..], &four[..1]].concat();
            let stored =
                |store: &origami_machine::describe::Store| store.at.as_ref() == Some(&four[0].at);
            // One that stores nothing takes no number either.
            if !find(&alone).is_some_and(|build| build.stores.iter().any(stored)) {
                continue;
            }
            let builds: Vec<_> = (0..16)
                .map(|set| {
                    let mut modules = others.clone();
                    let chosen = four.iter().enumerate().filter(|(n, _)| set & (1 << n) != 0);
                    modules.extend(chosen.map(|(_, module)| module.clone()));
                    find(&modules).filter(|_| !modules.is_empty())
                })
                .collect();
            for (set, bit) in (0..16).flat_map(|set| (0..4).map(move |bit| (set, 1 << bit))) {
                let (Some(with), Some(without)) = (&builds[set | bit], &builds[set & !bit]) else {
                    continue;
                };
                if set & bit == 0 {
                    continue;
                }
                for module in &without.modules {
                    let files = |build: &origami_machine::Build| {
                        let here = build.stores.iter();
                        let here = here.filter(|store| store.at.as_ref() == Some(&module.at));
                        let mut files: Vec<_> = here.map(|store| store.file()).collect();
                        files.sort();
                        files
                    };
                    let (then, now) = (files(with), files(without));
                    compared += then.len();
                    if then != now {
                        let places: Vec<_> = with.modules.iter().map(|m| &*m.at).collect();
                        failures.push(format!(
                            "{} {places:?}: {} has {then:?}, with one module fewer {now:?}",
                            machine.name, module.at
                        ));
                    }
                }
            }
        }
        println!("{}: {compared} files compared", machine.name);
        if !machine.modules.is_empty() && machine.max_modules != Some(1) && compared == 0 {
            failures.push(format!("{}: nothing to compare", machine.name));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore]
fn paused_start_with_gdb_holds_at_reset_vector_and_serves_rsp() {
    use std::io::Read;
    let machines = machines();
    let build = origami_machine::preset(&machines, "origin200-1").unwrap();
    let root = tempfile::tempdir().unwrap();
    let machine = create(root.path(), "gdb-hold", "origin200-1", &build, None).unwrap();

    let started = run(
        root.path(),
        "run",
        &machine,
        &["-d", "--display", "none", "--hold", "--gdb", "0", "--json"],
    )
    .unwrap();
    let run_json: serde_json::Value = serde_json::from_slice(&started.stdout).unwrap();
    let gdb_port = run_json["gdb_port"].as_u64().unwrap_or(0) as u16;
    assert!(gdb_port > 0, "run --json missing gdb_port: {run_json}");

    let status_out = run(root.path(), "debug status", &machine, &["--json"]).unwrap();
    let status: serde_json::Value = serde_json::from_slice(&status_out.stdout).unwrap();
    assert_eq!(status["running"], false, "guest must stay paused: {status}");
    assert_eq!(status["gdb_port"], gdb_port, "{status}");
    assert_eq!(status["cpus"][0]["halted"], true, "{status}");
    assert_eq!(
        status["cpus"][0]["pc"], "0xffffffffbfc00000",
        "guest must hold at reset vector before cont: {status}"
    );

    let mut gdb = std::net::TcpStream::connect_timeout(
        &format!("127.0.0.1:{gdb_port}").parse().unwrap(),
        Duration::from_secs(5),
    )
    .unwrap();
    gdb.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    gdb.write_all(b"$qSupported#37").unwrap();
    gdb.flush().unwrap();
    let mut buf = [0u8; 256];
    let n = gdb.read(&mut buf).unwrap();
    let reply = String::from_utf8_lossy(&buf[..n]);
    assert!(
        reply.contains('+') || reply.contains('$'),
        "unexpected GDB RSP reply: {reply:?}"
    );
    drop(gdb);

    let regs_out = run(root.path(), "debug regs", &machine, &["--json"]).unwrap();
    let regs: serde_json::Value = serde_json::from_slice(&regs_out.stdout).unwrap();
    let pc = regs["groups"]["special"]
        .as_array()
        .and_then(|arr| arr.iter().find(|r| r["reg"] == "pc"))
        .and_then(|r| r["value"].as_str());
    assert_eq!(pc, Some("0xffffffffbfc00000"), "{regs}");

    run(root.path(), "stop", &machine, &[]).unwrap();
}
