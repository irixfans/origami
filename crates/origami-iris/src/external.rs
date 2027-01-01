//! Subprocess driver for running an external `iris` fork binary under `origami`.
//!
//! Avoids linking the pinned `iris` crate so newer local forks work without
//! updating `runtime.lock` or breaking default/Android builds.

use crate::config::{self, Image, Rendered, Run};
use crate::describe::{self, Iris};
use crate::SOCKET_PATH_MAX;
use origami_engine::{
    ConsoleInfo, ConsoleIo, Control, DisplayEndpoint, Facts, MachineId, Result, RunState, Session,
    Stop, Wake,
};
use origami_machine::dir::MachineDir;
use origami_machine::supervisor::{ChildIo, Io, ManagedChild};
use origami_machine::{stores, Build, Drive, MachineFile, PortForward};
use origami_protocol::{Address, Stream};
use serde_json::{json, Value};
use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(all(test, unix))]
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const IO_TIMEOUT: Duration = Duration::from_secs(10);
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const NO_MONITOR: &str = "this needs iris's monitor, which is not open; start the machine again \
                          with --iris-ports";

/// Ports that browsers refuse to open for a page. NFS and X11 come last, as
/// other programs may want theirs.
const BROWSER_BLOCKED_PORTS: [u16; 17] = [
    6665, 6666, 6667, 6668, 6669, 6697, 6566, 10080, 3659, 4045, 1719, 1720, 1723, 5060, 5061,
    2049, 6000,
];

/// The next of `ports` that nothing uses. iris binds it later, so
/// [`announced_port`] has to confirm that iris got it.
fn next_free(ports: &mut impl Iterator<Item = u16>) -> Result<u16> {
    ports
        .find(|&port| std::net::TcpListener::bind(("127.0.0.1", port)).is_ok())
        .ok_or_else(|| {
            "cannot start this iris: every port that is safe for its monitor, debugger and \
             console is taken. Stop another machine and try again"
                .into()
        })
}

/// CLI flags advertised by `<bin> --help`.
#[derive(Clone, Debug, Default)]
pub struct FlagSet {
    pub flags: BTreeSet<String>,
}

impl FlagSet {
    pub fn probe(bin: &Path) -> Result<Self> {
        let mut help = Command::new(bin);
        help.arg("--help");
        let out = origami_machine::supervisor::output(&mut help)
            .map_err(|e| format!("failed to run {} --help: {e}", bin.display()))?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            let (bin, status) = (bin.display(), out.status);
            return Err(format!("{bin} --help failed ({status}): {}", said.trim()).into());
        }
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(Self::parse(&text))
    }

    pub fn parse(help: &str) -> Self {
        let mut flags = BTreeSet::new();
        for token in help.split(|c: char| c.is_whitespace() || matches!(c, ',' | '[' | ']' | '=')) {
            if let Some(rest) = token.strip_prefix("--") {
                let name = rest.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
                if !name.is_empty() {
                    flags.insert(format!("--{name}"));
                }
            }
        }
        Self { flags }
    }

    pub fn has(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }
}

/// The machine in `file` as the external `iris` builds it, or why it cannot. The
/// settings of another engine's machine say nothing to iris and are left out.
pub fn resolve(iris: &Arc<Iris>, file: &MachineFile) -> Result<Build> {
    let machines = describe::description(iris);
    let mut problems = machines.check(file);
    // A setting that only QEMU has does no harm here.
    problems.retain(|problem| problem.code != "setting");
    if problems.is_empty() {
        problems = machines.board_problems(&machines.build(&file.machine)?, file);
    }
    let problems: Vec<_> = problems
        .into_iter()
        .map(|problem| match &*problem.code {
            "module" => format!("{}: {}", problem.part, problem.message),
            _ => problem.message,
        })
        .collect();
    if !problems.is_empty() {
        return Err(format!("iris cannot run this machine: {}", problems.join("; ")).into());
    }
    let build = machines.build(&file.machine)?;
    let model = iris.model(&build)?;
    config::check_drives(&model, file)?;
    config::check_network(file)?;
    let per_node = &build.cpus_per_node;
    if iris.assumed && per_node.iter().any(|cpus| *cpus != per_node[0]) {
        return Err(format!(
            "this iris takes no list of modules, so every node board has to have the same \
             number of processors, not {per_node:?}"
        )
        .into());
    }
    if let Some(odd) = model.odd_cable(&build).filter(|_| iris.assumed) {
        return Err(odd.into());
    }
    Ok(build)
}

/// Options for launching an external `iris` binary.
#[derive(Clone, Debug)]
pub struct ExternalOptions {
    pub bin: PathBuf,
    pub display: bool,
    pub hold: bool,
    pub no_audio: bool,
    pub ephemeral: bool,
    pub prom_only: bool,
    pub gdb_port: Option<u16>,
    /// Serve the monitor, the GDB stub and the L1 console on loopback ports.
    pub ports: bool,
    /// Optional network switch guest stream (`unix:...` or `tcp:...`).
    pub guest_stream: Option<String>,
    pub extra_args: Vec<String>,
}

/// A serial line, on a Unix socket or, without one, a loopback port.
pub struct Line {
    pub name: String,
    pub socket: Option<PathBuf>,
    pub port: u16,
}

/// Handles returned to the runner host after spawning the external `iris` child.
pub struct ExternalLaunched {
    pub session: Arc<ExternalIrisSession>,
    /// The serial lines, the PROM's console first.
    pub lines: Vec<Line>,
    /// Empty where iris serves none, and once it has ended.
    pub monitor: Arc<Mutex<Option<Address>>>,
    pub gdb_port: Option<u16>,
    pub pid: u32,
    pub command_line: Vec<String>,
    pub removable: Vec<String>,
    /// Port forwards iris was given, with their host ports.
    pub forwards: Vec<PortForward>,
    pub keep: Box<dyn std::any::Any + Send>,
}

/// The PROM iris runs, or none for the one built into it. It takes a PROM of
/// up to 8 MiB, so not the whole flash of an IP35 node board.
fn find_prom(dir: &Path, build: &Build) -> Option<PathBuf> {
    let files = ["iris-prom.bin", &build.boot_flash_file(), "prom.bin"];
    let mut files = files.into_iter().map(|name| dir.join("state").join(name));
    let taken = |file: &PathBuf| {
        fs::metadata(file).is_ok_and(|data| data.is_file() && data.len() <= 8 << 20)
    };
    files.find(taken)
}

/// Leave the stores of `build` for iris in `state_dir`, as copies where the run
/// has a state directory of its own.
fn prepare_stores(dir: &Path, state_dir: &Path, build: &Build) -> Result<()> {
    for item in &build.stores {
        let from = stores::state_path(dir, item);
        let used = stores::state_path(state_dir, item);
        // iris fills a store that is missing, not one that is blank.
        let filled_by_iris = matches!(item.initial.as_str(), "boot-prom" | "controller-nvram");
        if filled_by_iris && fs::read(&from).is_ok_and(|b| b.iter().all(|&b| b == 0)) {
            if from == used {
                fs::remove_file(&used)?;
            }
        } else if from != used && from.is_file() {
            fs::copy(&from, &used)?;
        }
    }
    Ok(())
}

fn is_qcow2(path: &Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && magic == *b"QFI\xfb"
}

/// QEMU's overlay for `drive`, when it holds anything written.
fn qemu_writes(dir: &MachineDir, drive: &origami_machine::Drive) -> Result<Option<PathBuf>> {
    let slot = format!("{}:{}", drive.bus, drive.target);
    for key in [format!("{slot}:{}", drive.name), slot] {
        let path = dir
            .resolve("state/overlays")
            .join(origami_machine::sha256_hex(key.as_bytes()))
            .join("disk.qcow2");
        if path.try_exists().unwrap_or(true) && !origami_machine::is_empty_overlay(&path) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Send the disks' writes to `state_dir`.
#[cfg(unix)]
fn stage_disks(
    dir: &Path,
    state_dir: &Path,
    file: &MachineFile,
    ephemeral: bool,
) -> Result<MachineFile> {
    if ephemeral {
        return Ok(crate::overlay::disposable(state_dir, dir, file, true)?.file);
    }
    crate::overlay::external_disks(dir, file)
}

#[cfg(not(unix))]
fn stage_disks(
    dir: &Path,
    state_dir: &Path,
    file: &MachineFile,
    ephemeral: bool,
) -> Result<MachineFile> {
    let mut file = file.clone();
    let disk_dir = state_dir.join("state/disks");
    for drive in &mut file.drive {
        if drive.kind != "disk" || !(ephemeral || drive.overlay) {
            continue;
        }
        let base = origami_machine::resolve(dir, &drive.image);
        let ext = base.extension().and_then(|e| e.to_str()).unwrap_or("raw");
        fs::create_dir_all(&disk_dir)?;
        let copy = disk_dir.join(format!("disk-{}.{ext}", config::drive_id(drive)));
        fs::copy(&base, &copy)?;
        drive.image = copy.to_string_lossy().into_owned();
        drive.overlay = true;
    }
    Ok(file)
}

/// Whether a run must write, or start from, a raw disk's overlay. iris `--ci`
/// gives each start a new one in TMPDIR instead, unless told to keep them.
fn needs_own_overlay(
    file: &MachineFile,
    dir: &Path,
    state_dir: &Path,
    ephemeral: bool,
) -> Result<bool> {
    for drive in &file.drive {
        let base = origami_machine::resolve(dir, &drive.image);
        if drive.kind == "disk"
            && drive.overlay
            && !origami_machine::is_chd(&base)
            && (!ephemeral || !origami_machine::iris_disk_writes(state_dir, drive)?.is_empty())
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The machine with the images to give a separate iris.
fn disks(dir: &Path, state_dir: &Path, file: &MachineFile, ephemeral: bool) -> Result<MachineFile> {
    for drive in &file.drive {
        let base = origami_machine::resolve(dir, &drive.image);
        if is_qcow2(&base) {
            return Err(format!(
                "external iris does not support qcow2 image {}; attach a raw or CHD image",
                base.display()
            )
            .into());
        }
        if drive.kind == "disk" && drive.overlay {
            if let Some(saved) = qemu_writes(&MachineDir::new(dir), drive)? {
                return Err(format!(
                    "external iris cannot read what QEMU saved for {0} in {1}; run this \
                     machine with QEMU, or put it in a new image that both read with \
                     `origami drive fold {0}`",
                    drive.name,
                    saved.display()
                )
                .into());
            }
        }
    }
    stage_disks(dir, state_dir, file, ephemeral)
}

/// The drives of `staged`, which [`disks`] made, as the run opens them.
fn images<'a>(dir: &Path, staged: &'a MachineFile, ephemeral: bool) -> Vec<(&'a Drive, Image)> {
    let image = |drive: &'a Drive| {
        let image = Image {
            path: origami_machine::resolve(dir, &drive.image),
            overlay: drive.kind != "cdrom" && (ephemeral || drive.overlay),
            diff: None,
        };
        (drive, image)
    };
    staged.drive.iter().map(image).collect()
}

/// The forwards iris's NAT serves, each with its host port chosen. iris only
/// logs a port it cannot bind, so that is refused here.
pub(crate) fn resolve_forwards(
    file: &MachineFile,
    guest_stream: Option<&str>,
) -> Result<Vec<PortForward>> {
    if file.network.mode != "user" {
        return Ok(Vec::new());
    }
    if guest_stream.is_some() && !file.network.forward.is_empty() {
        return Err(
            "external iris cannot forward ports on a machine with shares; \
                    remove the shares or the forwards, or run it with QEMU"
                .into(),
        );
    }
    origami_machine::validate_forwards(&file.network.forward)?;
    let mut resolved = file.network.forward.clone();
    // Hold probes until every rule has a distinct port for its protocol.
    let mut positions: Vec<_> = (0..resolved.len()).collect();
    positions.sort_by_key(|&index| resolved[index].host_port == 0);
    let mut tcp = Vec::new();
    let mut udp = Vec::new();
    for index in positions {
        let rule = &mut resolved[index];
        let address = (std::net::Ipv4Addr::LOCALHOST, rule.host_port);
        let port = if rule.protocol == "udp" {
            std::net::UdpSocket::bind(address).and_then(|socket| {
                let port = socket.local_addr()?.port();
                udp.push(socket);
                Ok(port)
            })
        } else {
            std::net::TcpListener::bind(address).and_then(|socket| {
                let port = socket.local_addr()?.port();
                tcp.push(socket);
                Ok(port)
            })
        };
        rule.host_port = port.map_err(|e| {
            format!(
                "port forward {}: host port {} is not available: {e}",
                rule.name, rule.host_port
            )
        })?;
    }
    Ok(resolved)
}

/// Have iris itself look the configuration over before it is started.
fn validate(bin: &Path, flags: &FlagSet, config: &Path, rendered: &Rendered) -> Result<()> {
    if !flags.has("--validate") {
        eprintln!("warning: this iris cannot check the machine before it starts");
        return Ok(());
    }
    let mut check = Command::new(bin);
    check.arg("--config").arg(config).arg("--validate");
    if !flags.has("--json") {
        let asked = origami_machine::supervisor::output(&mut check)?;
        let said = String::from_utf8_lossy(&asked.stderr);
        return match asked.status.success() {
            true => Ok(()),
            false => Err(format!("iris cannot run this machine: {}", said.trim()).into()),
        };
    }
    let asked = origami_machine::supervisor::output(check.arg("--json"))?;
    let mut reply: Value = serde_json::from_slice(&asked.stdout).map_err(|error| {
        let said = String::from_utf8_lossy(&asked.stderr);
        format!(
            "iris did not check the configuration ({error}): {}",
            said.trim()
        )
    })?;
    rendered.refuse(reply["problems"].take())
}

fn pick_socket_dir(state_dir: &Path) -> Result<(PathBuf, Option<tempfile::TempDir>)> {
    let candidate = state_dir.join("state");
    let longest = candidate.join("serial-1.sock");
    if longest.as_os_str().len() <= SOCKET_PATH_MAX {
        fs::create_dir_all(&candidate)?;
        return Ok((candidate, None));
    }
    // Fall back to runtime_dir (never host /tmp when XDG_RUNTIME_DIR is set).
    let base = origami_machine::control::runtime_dir().unwrap_or_else(|_| std::env::temp_dir());
    let _ = fs::create_dir_all(&base);
    let tmp = tempfile::Builder::new().prefix("oi-").tempdir_in(&base)?;
    Ok((tmp.path().to_path_buf(), Some(tmp)))
}

/// The port that a line of iris's output says it serves something on.
fn announced_port(line: &str) -> Option<u16> {
    let (_, rest) = line.split_once(" on 127.0.0.1:")?;
    rest.split_whitespace().next()?.parse().ok()
}

/// The port that a line of iris's output says its monitor went without.
fn refused_port(line: &str) -> Option<u16> {
    let (_, rest) = line.split_once("no monitor: can't bind 127.0.0.1:")?;
    rest.split_whitespace().next()?.parse().ok()
}

fn send_monitor_cmd(monitor: &Mutex<Option<Address>>, cmd: &str) -> Result<String> {
    let address = monitor.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let address = address.ok_or(NO_MONITOR)?;
    let mut stream = Stream::connect(&address, IO_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    read_until_prompt(&mut stream)?;
    writeln!(stream, "{cmd}")?;
    stream.flush()?;
    let out = read_until_prompt(&mut stream)?;
    let _ = writeln!(stream, "quit");
    let _ = stream.flush();
    Ok(out)
}

fn read_until_prompt(stream: &mut Stream) -> Result<String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut iac = 0u8;
    loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        for &b in &chunk[..n] {
            match iac {
                1 => iac = if matches!(b, 251..=254) { 2 } else { 0 },
                2 => iac = 0,
                _ if b == 255 => iac = 1,
                _ => buf.push(b),
            }
        }
        if buf.ends_with(b"> ") {
            buf.truncate(buf.len() - 2);
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buf).replace("\r\n", "\n"))
}

fn ci_call(socket: Option<&Path>, cmd: &str, args: Value) -> Result<Value> {
    let path = socket.ok_or("Iris CI control socket is not enabled")?;
    #[cfg(unix)]
    {
        let mut stream = std::os::unix::net::UnixStream::connect(path)?;
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        let req = json!({ "cmd": cmd, "args": args });
        writeln!(stream, "{req}")?;
        stream.flush()?;
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line)?;
        let resp: Value = serde_json::from_str(&line)?;
        if resp.get("ok").and_then(Value::as_bool) != Some(true) {
            let msg = resp
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("iris CI command failed");
            return Err(msg.to_owned().into());
        }
        Ok(resp.get("data").cloned().unwrap_or(Value::Null))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, cmd, args);
        Err("Iris CI Unix sockets are not supported on this platform".into())
    }
}

struct ExitInfo {
    code: Option<i32>,
    last_error: Option<String>,
}

struct Inner {
    child: Mutex<ManagedChild>,
    exit: Mutex<Option<ExitInfo>>,
    exited: Condvar,
}

/// Live session wrapping an external `iris` subprocess.
pub struct ExternalIrisSession {
    inner: Arc<Inner>,
    monitor: Arc<Mutex<Option<Address>>>,
    ci_socket: Option<PathBuf>,
    removable: Vec<(String, u32)>,
    paused: Mutex<bool>,
    resets: AtomicU32,
    wake: Wake,
}

impl ExternalIrisSession {
    fn is_exited(&self) -> bool {
        self.inner
            .exit
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    fn wait_exit(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut exit = self.inner.exit.lock().unwrap_or_else(|e| e.into_inner());
        while exit.is_none() {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            exit = self
                .inner
                .exited
                .wait_timeout(exit, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }
}

impl Session for ExternalIrisSession {
    fn id(&self) -> MachineId {
        MachineId(0)
    }

    fn display(&self) -> DisplayEndpoint {
        DisplayEndpoint::None
    }

    fn consoles(&self) -> Vec<ConsoleInfo> {
        vec![ConsoleInfo {
            name: "console".into(),
            primary: true,
        }]
    }

    fn open_console(&self, _name: &str) -> Result<Box<dyn ConsoleIo>> {
        Err("the runner serves the console through its broker".into())
    }

    fn control(&self, c: Control) -> Result<()> {
        let monitor = &self.monitor;
        match c {
            Control::Pause => {
                send_monitor_cmd(monitor, "machine-stop")?;
                *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = true;
                (self.wake)(MachineId(0));
            }
            Control::Resume => {
                // The control socket can start a machine that was held.
                if ci_call(self.ci_socket.as_deref(), "start", json!({})).is_err() {
                    send_monitor_cmd(monitor, "machine-start")?;
                }
                *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = false;
                (self.wake)(MachineId(0));
            }
            Control::Reset => {
                send_monitor_cmd(monitor, "reset")?;
                // iris leaves the CPU stopped after a reset.
                if !*self.paused.lock().unwrap_or_else(|e| e.into_inner()) {
                    send_monitor_cmd(monitor, "machine-start")?;
                }
                self.resets.fetch_add(1, Ordering::Release);
            }
            Control::PowerButton => return Err("iris does not model a power button".into()),
            Control::Nmi => return Err("iris does not model an NMI".into()),
        }
        Ok(())
    }

    fn media(&self, drive: &str, image: Option<&Path>) -> Result<()> {
        let Some(&(_, target)) = self.removable.iter().find(|(n, _)| n == drive) else {
            return Err(format!("{drive} is not a removable drive of this machine").into());
        };
        match image {
            Some(path) => {
                ci_call(
                    self.ci_socket.as_deref(),
                    "cdrom-load",
                    json!({ "id": target, "path": path.display().to_string() }),
                )?;
            }
            None => {
                ci_call(
                    self.ci_socket.as_deref(),
                    "cdrom-eject",
                    json!({ "id": target }),
                )?;
            }
        }
        Ok(())
    }

    fn screendump(&self, head: usize, path: &Path) -> Result<()> {
        ci_call(
            self.ci_socket.as_deref(),
            "screenshot",
            json!({ "head": head, "path": path.display().to_string() }),
        )?;
        Ok(())
    }

    fn stop(&self, how: Stop) -> Result<()> {
        if self.is_exited() {
            return Ok(());
        }
        match how {
            Stop::Clean { timeout } => {
                let wait = timeout.unwrap_or(Duration::from_secs(10));
                let asked = ci_call(self.ci_socket.as_deref(), "quit", json!({})).is_ok();
                if !asked {
                    #[cfg(unix)]
                    if let Ok(child) = self.inner.child.lock() {
                        // SAFETY: sends SIGTERM to our own child pid.
                        unsafe {
                            libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
                        }
                    }
                    #[cfg(not(unix))]
                    if let Ok(mut child) = self.inner.child.lock() {
                        let _ = child.kill();
                    }
                }
                if !self.wait_exit(wait) {
                    if let Ok(mut child) = self.inner.child.lock() {
                        let _ = child.kill();
                    }
                    let _ = self.wait_exit(Duration::from_secs(5));
                }
            }
            Stop::Force => {
                if let Ok(mut child) = self.inner.child.lock() {
                    let _ = child.kill();
                }
                let _ = self.wait_exit(Duration::from_secs(5));
            }
        }
        Ok(())
    }

    fn resets(&self) -> u32 {
        self.resets.load(Ordering::Acquire)
    }

    fn status(&self) -> Facts {
        let pid = self.inner.child.lock().ok().map(|c| c.id());
        if let Some(exit) = self
            .inner
            .exit
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            return Facts {
                state: RunState::Exited {
                    code: exit.code,
                    signal: None,
                    last_error: exit.last_error.clone(),
                },
                pid: None,
            };
        }
        let state = if *self.paused.lock().unwrap_or_else(|e| e.into_inner()) {
            RunState::Paused
        } else {
            RunState::Running
        };
        Facts { state, pid }
    }
}

/// Notes a port that iris says it has, or that it says it went without if that is `held`.
fn note_port(announced: &Mutex<BTreeSet<u16>>, line: &str, held: Option<u16>) {
    let mut announced = announced.lock().unwrap_or_else(|e| e.into_inner());
    announced.extend(announced_port(line));
    announced.extend(refused_port(line).filter(|port| held == Some(*port)));
}

/// Keep the newest lines of iris's output.
fn keep_line(tail: &Mutex<VecDeque<String>>, line: String) {
    let mut tail = tail.lock().unwrap_or_else(|e| e.into_inner());
    if tail.len() == 10 {
        tail.pop_front();
    }
    tail.push_back(line);
}

/// Generate `iris.toml`, spawn the external `iris` binary, and wait for its sockets.
pub fn launch(
    dir: &Path,
    state_dir: &Path,
    file: &MachineFile,
    opts: &ExternalOptions,
    wake: Wake,
) -> Result<ExternalLaunched> {
    origami_machine::peripherals::refuse(file)?;
    if !opts.bin.is_file() {
        return Err(format!("iris binary not found: {}", opts.bin.display()).into());
    }
    let flags = FlagSet::probe(&opts.bin)?;
    let iris = Iris::of(&opts.bin, &flags)?;
    let build = resolve(&iris, file)?;
    let names = iris.model(&build)?.names;
    fs::create_dir_all(state_dir.join("state"))?;
    let (sock_dir, sock_tmp) = pick_socket_dir(state_dir)?;
    let serial = [1, 2].map(|line| sock_dir.join(format!("serial-{line}.sock")));
    for s in &serial {
        let _ = fs::remove_file(s);
    }

    prepare_stores(dir, state_dir, &build)?;
    let clocks = crate::clock::Clocks::take(dir, state_dir, &build, iris.assumed)?;
    let monitor_socket =
        (cfg!(unix) && flags.has("--monitor-socket")).then(|| sock_dir.join("monitor.sock"));
    if let Some(path) = &monitor_socket {
        let _ = fs::remove_file(path);
    }
    let mut ports = BROWSER_BLOCKED_PORTS.into_iter();
    // iris has no setting for no monitor, but does without when its port is taken.
    let mut held = None;
    let monitor_port = match (&monitor_socket, opts.ports) {
        (Some(_), _) => 0,
        (None, true) => next_free(&mut ports)?,
        (None, false) => {
            let taken = std::net::TcpListener::bind(("127.0.0.1", 0))?;
            held.insert(taken).local_addr()?.port()
        }
    };
    let l1_port = match (names.l1, opts.ports) {
        (true, true) => Some(next_free(&mut ports)?),
        (true, false) => {
            return Err(
                "this iris serves this machine's console only on a loopback port, which other \
                 users and some web pages can reach. To allow that, start it with --iris-ports"
                    .into(),
            )
        }
        (false, _) => None,
    };
    let mut file = file.clone();
    file.network.forward = resolve_forwards(&file, opts.guest_stream.as_deref())?;
    let file = &file;
    let staged = match opts.prom_only {
        true => None,
        false => Some(disks(dir, state_dir, file, opts.ephemeral)?),
    };
    let drives = staged.as_ref();
    let drives = drives.map_or(vec![], |file| images(dir, file, opts.ephemeral));
    let run = Run {
        state: state_dir,
        prom: find_prom(dir, &build),
        lines: serial
            .each_ref()
            .map(|socket| Some(format!("unix:{}", socket.display()))),
        l1_port,
        monitor_port,
        display: opts.display,
        no_audio: opts.no_audio,
        guest: opts.guest_stream.as_deref(),
        drives,
    };
    let rendered = config::render(&iris, &build, file, &MachineDir::new(dir), run)?;
    let config_path = state_dir.join("state/iris.toml");
    fs::write(&config_path, &rendered.text)?;
    validate(&opts.bin, &flags, &config_path, &rendered)?;
    let keep_overlays = !opts.prom_only && needs_own_overlay(file, dir, state_dir, opts.ephemeral)?;
    let ci = !keep_overlays || flags.has("--ci-keep-overlays");
    if !ci {
        eprintln!(
            "origami: this iris has no --ci-keep-overlays, so its --ci would discard \
             --overlay writes; running without it, with no screenshot or media change"
        );
    }
    let ci_socket = (ci && flags.has("--ci-socket")).then(|| sock_dir.join("ci.sock"));
    if let Some(ci) = &ci_socket {
        let _ = fs::remove_file(ci);
    }

    if opts.hold && held.is_some() && !(ci && flags.has("--ci")) {
        return Err("this iris can only be held through its monitor; add --iris-ports".into());
    }

    let gdb_port = match opts.gdb_port {
        _ if !flags.has("--gdb-port") => None,
        Some(port) if port != 0 => Some(port),
        None if !opts.ports => None,
        _ => Some(next_free(&mut ports)?),
    };

    let mut cmd = Command::new(&opts.bin);
    let mut cmdline = vec![opts.bin.display().to_string()];
    let mut push = |arg: String| {
        cmd.arg(&arg);
        cmdline.push(arg);
    };
    push("--config".into());
    push(config_path.display().to_string());
    if !opts.display && flags.has("--headless") {
        push("--headless".into());
    }
    if opts.no_audio && flags.has("--noaudio") {
        push("--noaudio".into());
    }
    if ci && flags.has("--ci") {
        push("--ci".into());
        if keep_overlays {
            push("--ci-keep-overlays".into());
        }
    }
    if let (true, Some(ci)) = (flags.has("--ci-socket"), &ci_socket) {
        push("--ci-socket".into());
        push(ci.display().to_string());
    }
    if let Some(path) = &monitor_socket {
        push("--monitor-socket".into());
        push(path.display().to_string());
    }
    if let Some(port) = gdb_port {
        push("--gdb-port".into());
        push(port.to_string());
    }
    for extra in &opts.extra_args {
        push(extra.clone());
    }

    crate::clock::forget_flash_record(dir, state_dir, &build)?;
    // Keep Iris's CI overlay files inside state_dir instead of host /tmp.
    cmd.env("TMPDIR", state_dir.join("state"));
    let io = ChildIo::new(Io::Null, Io::Pipe, Io::Pipe);
    let mut child = ManagedChild::spawn_guest(cmd, io, false)
        .map_err(|e| format!("failed to spawn {}: {e}", opts.bin.display()))?;
    let pid = child.id();
    let (_, stdout) = child.take_pipes();
    let stderr = child.take_stderr();
    let held_port = held.is_some().then_some(monitor_port);
    let monitor = Arc::new(Mutex::new(match &monitor_socket {
        Some(path) => Some(Address::Unix(path.clone())),
        None => held.is_none().then_some(Address::Tcp(monitor_port)),
    }));
    let announced: Arc<Mutex<BTreeSet<u16>>> = Arc::default();
    let last_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    // For the report of a failed start; iris may say why on either stream.
    let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let mut readers = Vec::new();

    if let Some(out) = stdout {
        let announced = announced.clone();
        let tail = tail.clone();
        let reader = thread::Builder::new()
            .name("iris-stdout".into())
            .spawn(move || {
                for line in BufReader::new(out).lines().map_while(|l| l.ok()) {
                    note_port(&announced, &line, held_port);
                    eprintln!("[iris] {line}");
                    keep_line(&tail, line);
                }
            })
            .ok();
        readers.extend(reader);
    }
    if let Some(err) = stderr {
        let le = last_err.clone();
        let announced = announced.clone();
        let tail = tail.clone();
        let reader = thread::Builder::new()
            .name("iris-stderr".into())
            .spawn(move || {
                for line in BufReader::new(err).lines().map_while(|l| l.ok()) {
                    note_port(&announced, &line, held_port);
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        *le.lock().unwrap_or_else(|e| e.into_inner()) = Some(trimmed.to_owned());
                    }
                    eprintln!("[iris] {line}");
                    keep_line(&tail, line);
                }
            })
            .ok();
        readers.extend(reader);
    }

    let inner = Arc::new(Inner {
        child: Mutex::new(child),
        exit: Mutex::new(None),
        exited: Condvar::new(),
    });
    let watcher_inner = inner.clone();
    let watcher_wake = wake.clone();
    let watcher_err = last_err.clone();
    let watcher_monitor = monitor.clone();
    thread::Builder::new()
        .name("iris-wait".into())
        .spawn(move || {
            let status = loop {
                let waited = watcher_inner
                    .child
                    .lock()
                    .ok()
                    .and_then(|mut c| c.try_wait().ok());
                match waited {
                    Some(Some(s)) => break Some(s),
                    Some(None) => thread::sleep(Duration::from_millis(50)),
                    None => break None,
                }
            };
            // Another program may take its port now.
            *watcher_monitor.lock().unwrap_or_else(|e| e.into_inner()) = None;
            let code = status.and_then(|s| s.code());
            let err = if code == Some(0) {
                None
            } else {
                watcher_err
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            };
            *watcher_inner.exit.lock().unwrap_or_else(|e| e.into_inner()) = Some(ExitInfo {
                code,
                last_error: err,
            });
            watcher_inner.exited.notify_all();
            watcher_wake(MachineId(0));
        })
        .ok();

    let sockets = names.serial().zip(&serial);
    let mut lines: Vec<_> = sockets
        .map(|(name, socket)| Line {
            name: name.into(),
            socket: Some(socket.clone()),
            port: 0,
        })
        .collect();
    if let Some(port) = l1_port {
        let (name, socket) = (names.console().into(), None);
        lines.insert(0, Line { name, socket, port });
    }
    // Wait until iris binds its serial sockets, or exits early.
    let deadline = Instant::now() + READY_TIMEOUT;
    while !serial.iter().all(|socket| socket.exists()) {
        if inner
            .exit
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
        {
            // Its last lines may still be in the pipes.
            let drained = Instant::now() + Duration::from_secs(1);
            while !readers.iter().all(|r| r.is_finished()) && Instant::now() < drained {
                thread::sleep(Duration::from_millis(10));
            }
            let status = inner
                .child
                .lock()
                .ok()
                .and_then(|mut c| c.try_wait().ok().flatten())
                .map_or_else(|| "unknown status".into(), |s| s.to_string());
            let lines = tail.lock().unwrap_or_else(|e| e.into_inner());
            let mut msg = format!(
                "external iris failed to start: it ended ({status}) before binding its serial socket"
            );
            for line in lines.iter() {
                write!(msg, "\n  {line}")?;
            }
            return Err(msg.into());
        }
        if Instant::now() >= deadline {
            if let Ok(mut c) = inner.child.lock() {
                let _ = c.kill();
            }
            return Err(format!(
                "external iris did not bind its serial sockets within {}s",
                READY_TIMEOUT.as_secs()
            )
            .into());
        }
        thread::sleep(Duration::from_millis(50));
    }

    let removable: Vec<(String, u32)> = file
        .drive
        .iter()
        .filter(|d| d.kind == "cdrom")
        .map(|d| (d.name.clone(), config::drive_id(d)))
        .collect();
    let session = Arc::new(ExternalIrisSession {
        inner,
        monitor: monitor.clone(),
        ci_socket: ci_socket.clone(),
        removable: removable.clone(),
        paused: Mutex::new(opts.hold),
        resets: AtomicU32::new(0),
        wake,
    });
    // iris runs on without a port that another program has taken, and Origami
    // must not send that program what it means for iris.
    let ports_used: Vec<u16> = [
        (monitor_port != 0).then_some(monitor_port),
        l1_port,
        gdb_port,
    ]
    .into_iter()
    .flatten()
    .collect();
    // The user may have asked for others.
    let expected = |port: &u16| {
        let asked = |arg: &String| arg.contains(&port.to_string());
        ports_used.contains(port) || opts.extra_args.iter().any(asked)
    };
    let wait_for_monitor = || -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let (missing, exposed) = {
                let announced = announced.lock().unwrap_or_else(|e| e.into_inner());
                (
                    ports_used.iter().find(|p| !announced.contains(p)).copied(),
                    announced.iter().find(|p| !expected(p)).copied(),
                )
            };
            if let Some(port) = exposed {
                let _ = session.stop(Stop::Force);
                return Err(format!(
                    "this iris opened port {port}, which web pages can reach; use a newer iris"
                )
                .into());
            }
            let socket = monitor_socket.as_ref().is_none_or(|path| path.exists());
            if missing.is_none() && socket {
                return Ok(());
            }
            if session.is_exited() {
                return Err("external iris ended while it started".into());
            }
            if Instant::now() >= deadline {
                let _ = session.stop(Stop::Force);
                return Err(match missing {
                    Some(port) if held_port == Some(port) => {
                        "external iris did not say that it runs without its monitor".into()
                    }
                    Some(port) => format!(
                        "external iris did not say that it serves port {port}, which another \
                         program may have taken; start the machine again"
                    ),
                    None => "external iris did not open its monitor's socket".into(),
                }
                .into());
            }
            thread::sleep(Duration::from_millis(25));
        }
    };
    // Iris --ci boots into "starting" state and waits for explicit CI `start`.
    if let (false, Some(sock)) = (opts.hold, ci_socket.as_deref()) {
        let ci_deadline = Instant::now() + Duration::from_secs(10);
        while !sock.exists() && Instant::now() < ci_deadline {
            thread::sleep(Duration::from_millis(25));
        }
        ci_call(Some(sock), "start", json!({}))?;
    } else if opts.hold {
        wait_for_monitor()?;
        let _ = send_monitor_cmd(&monitor, "machine-stop");
    }
    wait_for_monitor()?;

    Ok(ExternalLaunched {
        forwards: file.network.forward.clone(),
        session,
        lines,
        monitor,
        gdb_port,
        pid,
        command_line: cmdline,
        removable: removable.into_iter().map(|(n, _)| n).collect(),
        keep: Box::new((clocks, sock_tmp, held)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use origami_machine::model::Machine;

    #[test]
    fn flag_probe_extracts_long_options() {
        let flags = FlagSet::parse(
            "  --config <FILE>\n  --headless\n  --ci-socket <PATH>\n  --gdb-port <P>\n",
        );
        assert!(flags.has("--config"));
        assert!(flags.has("--headless"));
        assert!(flags.has("--ci-socket"));
        assert!(flags.has("--gdb-port"));
        assert!(!flags.has("--bogus"));
    }

    fn machine(product: &str, population: &[u32], processor: &str) -> MachineFile {
        let machines = describe::description(&Iris::built_in());
        let counts: Vec<_> = population.iter().map(u32::to_string).collect();
        let id = format!("{product}.{}.{processor}", counts.join("-"));
        let build = machines.configuration(&id.parse().unwrap()).expect(&id);
        let pipes = origami_machine::graphics::select(&build, &Default::default());
        Machine::from_build(&build, None, None, pipes.unwrap(), Default::default()).to_file()
    }

    fn drive(bus: u32, target: u32, image: &Path) -> Drive {
        Drive {
            name: "disk1".into(),
            kind: "disk".into(),
            bus,
            target,
            image: image.display().to_string(),
            read_only: false,
            overlay: false,
            vendor: None,
            product: None,
            serial: None,
            vendor_specific: None,
        }
    }

    fn render(file: &MachineFile, dir: &Path, state: &Path, ephemeral: bool) -> toml::Table {
        render_in(dir, state, file, ephemeral).unwrap()
    }

    fn render_in(
        dir: &Path,
        state: &Path,
        file: &MachineFile,
        ephemeral: bool,
    ) -> Result<toml::Table> {
        render_for(&Iris::built_in(), dir, state, file, ephemeral)
    }

    fn render_for(
        iris: &Arc<Iris>,
        dir: &Path,
        state: &Path,
        file: &MachineFile,
        ephemeral: bool,
    ) -> Result<toml::Table> {
        let build = resolve(iris, file)?;
        fs::create_dir_all(state.join("state"))?;
        prepare_stores(dir, state, &build)?;
        let staged = disks(dir, state, file, ephemeral)?;
        let run = Run {
            state,
            prom: None,
            lines: ["unix:/s/1.sock", "unix:/s/2.sock"].map(|line| Some(line.into())),
            l1_port: iris.model(&build)?.names.l1.then_some(9001),
            monitor_port: 0,
            display: true,
            no_audio: true,
            guest: None,
            drives: images(dir, &staged, ephemeral),
        };
        let rendered = config::render(iris, &build, file, &MachineDir::new(dir), run)?;
        Ok(rendered.text.parse()?)
    }

    /// iris would run the first module and leave out the files of the others.
    #[test]
    fn an_origin_2000_runs_with_one_module_wherever_it_is_and_not_with_two() {
        let file = |modules: &[u32]| {
            let mut text = "format = 6\nproduct = \"origin2000-rack\"\n\
                 memory_per_node = \"256MiB\"\n"
                .to_owned();
            for at in modules {
                text +=
                    &format!("[[module]]\nat = \"{at}\"\ntype = \"origin2000\"\nnodes = [1, 1]\n");
            }
            MachineFile::parse(&text).unwrap()
        };
        let iris = Iris::built_in();
        let stores = resolve(&iris, &file(&[2])).unwrap().stores;
        let files: Vec<_> = stores.iter().map(|store| store.file()).collect();
        assert_eq!(files, ["2-nvram0.raw", "2-module0-nvram.raw"]);
        let error = resolve(&iris, &file(&[1, 2])).unwrap_err().to_string();
        assert!(error.contains("from one origin2000 alone"), "{error}");
    }

    #[test]
    fn a_drive_with_its_own_identity_is_refused() {
        let mut file = machine("origin200", &[2], "r10000-180mhz-1mb");
        file.drive.push(drive(0, 1, Path::new("/disk.raw")));
        resolve(&Iris::built_in(), &file).unwrap();
        file.drive[0].product = Some("ST39103LC".into());
        let refused = resolve(&Iris::built_in(), &file).unwrap_err().to_string();
        assert!(
            refused.contains("cannot give disk1 its own vendor"),
            "{refused}"
        );
    }

    #[test]
    fn a_tape_drive_and_a_network_iris_lacks_are_refused() {
        let iris = Iris::built_in();
        let refused = |file: &MachineFile| resolve(&iris, file).unwrap_err().to_string();
        let mut file = machine("origin200", &[2], "r10000-180mhz-1mb");
        file.network.mode = "tap".into();
        assert!(refused(&file).contains("not tap"));
        file.network.mode = "private".into();
        assert!(refused(&file).contains("needs endpoint"));
        file.network.mode = "none".into();
        resolve(&iris, &file).unwrap();
        file.drive.push(Drive {
            kind: "tape".into(),
            ..drive(0, 4, Path::new("/tape.img"))
        });
        assert!(refused(&file).contains("no tape drive"));
    }

    #[test]
    fn an_ephemeral_origin200_of_qemus_keeps_its_files_in_the_run() {
        let (dir, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let raw = dir.path().join("disk.raw");
        fs::write(&raw, vec![0u8; 512]).unwrap();
        let mut file = machine("origin200", &[2], "r10000-180mhz-1mb");
        file.engine.id = "qemu".into();
        file.machine.memory_per_node = "256MiB".into();
        file.drive.push(drive(1, 3, &raw));
        let config = render(&file, dir.path(), state.path(), true);
        let machine = &config["machine"];
        assert_eq!(config["banks"], vec![128, 128].into());
        assert_eq!(config["nat_subnet"].as_str(), Some("10.98.0.0/24"));
        assert_eq!(machine["cpu"].as_str(), Some("r10000_180"));
        assert_eq!(machine["cpus"].as_integer(), Some(2));
        let disk = config["devices"].as_array().unwrap().last().unwrap();
        assert_eq!(disk["at"].as_str(), Some("xio8/pci0/1/t3"));
        assert_eq!(disk["overlay"].as_bool(), Some(true));
        for path in [
            &config["nvram"],
            &machine["controller_store"],
            &disk["path"],
        ] {
            let path = path.as_str().unwrap();
            assert!(path.starts_with(state.path().to_str().unwrap()), "{path}");
        }
    }

    #[test]
    fn a_listed_brick_machine_reaches_iris_brick_by_brick() {
        let dir = tempfile::tempdir().unwrap();
        let text = "format = 6\nproduct = \"origin3200\"\nmemory_per_node = \"1024MiB\"\n\
            [[module]]\nat = \"002c13\"\ntype = \"c-brick\"\nnodes = [4]\n\
            [[module]]\nat = \"002c10\"\ntype = \"c-brick\"\nnodes = [2]\n\
            [[module]]\nat = \"002i20\"\ntype = \"i-brick\"\n\
            [[cable]]\nends = [\"002c10/link\", \"002c13/link\"]\n\
            [[cable]]\nends = [\"002i20/a\", \"002c10/xio\"]\n";
        let mut file = MachineFile::parse(text).unwrap();
        file.drive.push(drive(0, 1, Path::new("/d.raw")));
        let config = render(&file, dir.path(), dir.path(), false);
        let expected: toml::Table =
            "[[modules]]\nat = \"002c13\"\ntype = \"c-brick\"\nnodes = [{ cpus = 4 }]\n\
            [[modules]]\nat = \"002c10\"\ntype = \"c-brick\"\nnodes = [{ cpus = 2 }]\n\
            [[modules]]\nat = \"002i20\"\ntype = \"i-brick\"\n\
            [[cables]]\nends = [\"002c10/link\", \"002c13/link\"]\n\
            [[cables]]\nends = [\"002i20/a\", \"002c10/xio\"]\n"
                .parse()
                .unwrap();
        assert_eq!(config["modules"], expected["modules"]);
        assert_eq!(config["cables"], expected["cables"]);
        assert_eq!(config["machine"]["l1_port"].as_integer(), Some(9001));
        let disk = config["devices"].as_array().unwrap().last().unwrap();
        assert_eq!(disk["at"].as_str(), Some("xio15/pci0/1/loop1"));
        file.drive[0].kind = "cdrom".into();
        assert!(resolve(&Iris::built_in(), &file).is_err());
    }

    /// A shell script in place of iris, written from a child so no fork by another test thread
    /// can inherit a write descriptor and make running it fail with "Text file busy".
    #[cfg(unix)]
    fn program(dir: &Path, script: &str) -> PathBuf {
        use std::io::Write;
        let path = dir.join("iris");
        let mut writer = Command::new("sh")
            .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(writer.stdin.take().unwrap(), "#!/bin/sh\n{script}").unwrap();
        assert!(writer.wait().unwrap().success());
        path
    }

    /// Such a script that describes and validates as iris does, and starts as `script` says.
    #[cfg(unix)]
    fn iris_that(dir: &Path, script: &str) -> PathBuf {
        let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/src/machines.json");
        let script = format!(
            "case \"$*\" in\n\
             --help) echo '--config --machine --validate --json --ci --ci-socket <P>'; exit;;\n\
             '--machine help'*) exec cat {kept};;\n\
             *--validate*) echo '{{\"problems\": []}}'; exit;;\n\
             esac\n{script}"
        );
        program(dir, &script)
    }

    #[test]
    #[cfg(unix)]
    fn an_iris_that_cannot_describe_itself_is_told_from_a_program_that_fails() {
        let dir = tempfile::tempdir().unwrap();
        let of = |bin: &Path| FlagSet::probe(bin).and_then(|flags| Iris::of(bin, &flags));
        assert!(of(&dir.path().join("gone")).is_err());
        let that = iris_that(dir.path(), "");
        assert!(!of(&that).unwrap().assumed);
        let of = |script: &str| of(&program(dir.path(), script));
        for (script, why) in [
            ("exit 0", "is not iris"),
            ("echo '--config --machine'; kill -9 $$", "--help failed"),
            ("echo '--config --machine --json'", "did not describe"),
            ("echo '--config --machine'", "too old"),
        ] {
            let error = of(script).unwrap_err().to_string();
            assert!(error.contains(why), "{error}");
        }
        assert!(of("echo '--config --machine --device'").unwrap().assumed);
    }

    #[test]
    fn an_iris_that_cannot_describe_itself_gets_the_keys_it_has() {
        let iris = Arc::new(Iris::assumed());
        let dir = tempfile::tempdir().unwrap();
        let config = |file: &MachineFile| render_for(&iris, dir.path(), dir.path(), file, false);
        let o2 = config(&machine("o2", &[1], "r5000-180mhz-0mb")).unwrap();
        let flash = o2["nvram"].as_str().unwrap();
        assert!(flash.ends_with("/state/node0-flash.raw"), "{flash}");
        assert!(o2["machine"].get("flash").is_none() && o2["machine"].get("rtc").is_none());

        for (product, nodes, processor) in [
            ("origin200", None, "r10000-180mhz-1mb"),
            ("origin2000-deskside", Some(1), "r10000-180mhz-1mb"),
        ] {
            let origin = config(&machine(product, &[2], processor)).unwrap();
            assert!(origin.get("modules").is_none());
            let count = |key: &str| origin["machine"].get(key).and_then(|n| n.as_integer());
            assert_eq!((count("nodes"), count("cpus")), (nodes, Some(2)));
        }
    }

    /// Two C-bricks at `at` with `nodes` processors each, an I-brick, and `more`.
    fn bricks(at: [&str; 2], nodes: [u32; 2], more: &str) -> MachineFile {
        let brick = |i: usize| {
            let (at, n) = (at[i], nodes[i]);
            format!("[[module]]\nat = \"{at}\"\ntype = \"c-brick\"\nnodes = [{n}]\n")
        };
        let text = format!(
            "format = 6\nproduct = \"origin3200\"\nmemory_per_node = \"1024MiB\"\n{}{}\
             [[module]]\nat = \"001i14\"\ntype = \"i-brick\"\n{more}",
            brick(0),
            brick(1)
        );
        MachineFile::parse(&text).unwrap()
    }

    /// `nodes` and `cpus` say no more than how many node boards and processors there are.
    #[test]
    fn what_those_keys_cannot_say_is_refused_by_name() {
        let iris = Arc::new(Iris::assumed());
        let usual = ["001c04", "001c07"];
        let build = resolve(&iris, &bricks(usual, [2, 2], "")).unwrap();
        assert_eq!(iris.moved(&build), None);
        for (at, places) in [
            (["002c04", "001c07"], "001c07, 001i14, 002c04"),
            (["002c13", "002c10"], "001i14, 002c10, 002c13"),
        ] {
            let build = resolve(&iris, &bricks(at, [2, 2], "")).unwrap();
            let moved = iris.moved(&build).unwrap();
            assert!(moved.contains(places), "{moved}");
        }

        let module =
            |at: &str, kind: &str| format!("[[module]]\nat = \"{at}\"\ntype = \"{kind}\"\n");
        let mut card = bricks(usual, [2, 2], "");
        card.board.push(origami_machine::OptionBoard {
            slot: "001i14/pci3".into(),
            board: "menet".into(),
        });
        let mut both = card.clone();
        let inputs = &mut both.machine.inputs;
        inputs.insert("dip-switches".into(), "verbose".into());
        let mut parts = bricks(usual, [2, 2], "");
        parts.machine.modules[0].partition = Some(1);
        for (file, named) in [
            (bricks(usual, [4, 2], ""), "[4, 2]"),
            (
                bricks(usual, [2, 2], &module("001i20", "i-brick")),
                "001i20: ",
            ),
            (
                bricks(usual, [2, 2], &module("001r28", "r-brick")),
                "001r28: ",
            ),
            (
                bricks(
                    usual,
                    [2, 2],
                    "[[cable]]\nends = [\"001c04/xio\", \"001i14/b\"]\n",
                ),
                "standard cabling",
            ),
            (card, "001i14/pci3"),
            (both, "001i14/pci3"),
            (parts, "001c04: "),
        ] {
            let error = resolve(&iris, &file).unwrap_err().to_string();
            assert!(error.contains(named), "{named}: {error}");
        }
    }

    fn cable(a: &str, b: &str) -> String {
        format!("[[cable]]\nends = [\"{a}\", \"{b}\"]\n")
    }

    /// `bricks` with the I-brick cabled to `i_brick`, or by no cable of its own.
    fn cabled(at: [&str; 2], i_brick: &str) -> MachineFile {
        let link = cable(&format!("{}/link", at[1]), &format!("{}/link", at[0]));
        let more = match i_brick {
            "" => String::new(),
            on => link + &cable(&format!("{on}/xio"), "001i14/a"),
        };
        bricks(at, [2, 2], &more)
    }

    /// Such an iris has the I-brick on 001c04, its first C-brick.
    #[test]
    fn an_i_brick_on_the_other_c_brick_is_refused() {
        let iris = Arc::new(Iris::assumed());
        let (rows, back) = (["001c04", "001c07"], ["001c07", "001c04"]);
        for file in [
            cabled(rows, "001c04"),
            cabled(back, "001c04"),
            cabled(["001c04", "002c07"], "001c04"),
        ] {
            resolve(&iris, &file).unwrap();
        }
        for (file, said) in [
            (cabled(rows, "001c07"), "the i-brick on 001c04"),
            (cabled(back, ""), "List 001c04 first, or give the cables"),
            (
                cabled(["001c04", "002c07"], "002c07"),
                "the i-brick on 001c04",
            ),
            (cabled(["001c07", "002c04"], ""), "no other brick on 001c07"),
        ] {
            resolve(&Iris::built_in(), &file).unwrap();
            let error = resolve(&iris, &file).unwrap_err().to_string();
            assert!(error.contains(said), "{said}: {error}");
        }
    }

    /// Such an iris has the V-brick on 001c07, its second C-brick.
    #[test]
    fn a_v_brick_on_the_other_c_brick_is_refused() {
        let iris = Arc::new(Iris::assumed());
        let onyx = |at, i_brick: &str, v_brick: &str| {
            let mut file = cabled(at, i_brick);
            file.machine.product = "onyx3000".into();
            let text = "[[module]]\nat = \"001x10\"\ntype = \"v-brick\"\n".to_owned()
                + &cable(&format!("{v_brick}/xio"), "001x10/a");
            let more = bricks(at, [2, 2], &text).machine;
            file.machine.modules = more.modules;
            file.machine.cables.extend(more.cables);
            let machines = describe::description(&Iris::built_in());
            let build = machines.build(&file.machine).unwrap();
            file.pipe = origami_machine::graphics::select(&build, &Default::default()).unwrap();
            file
        };
        let rows = ["001c04", "001c07"];
        resolve(&iris, &onyx(rows, "001c04", "001c07")).unwrap();
        resolve(&iris, &onyx(["002c04", "001c07"], "002c04", "001c07")).unwrap();
        for file in [
            onyx(["002c04", "001c07"], "001c07", "002c04"),
            onyx(rows, "001c07", "001c04"),
        ] {
            resolve(&Iris::built_in(), &file).unwrap();
            let error = resolve(&iris, &file).unwrap_err().to_string();
            assert!(error.contains("-brick on 001c0"), "{error}");
        }
    }

    #[test]
    #[cfg(unix)]
    fn what_iris_finds_wrong_is_said_of_the_machines_own_part() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = machine("fuel", &[1], "r14000-500mhz-2mb");
        file.drive.push(drive(0, 1, Path::new("/gone.raw")));
        let iris = Iris::built_in();
        let build = resolve(&iris, &file).unwrap();
        let run = Run {
            state: dir.path(),
            prom: None,
            lines: [None, None],
            l1_port: None,
            monitor_port: 0,
            display: true,
            no_audio: true,
            guest: None,
            drives: images(dir.path(), &file, false),
        };
        let rendered = config::render(&iris, &build, &file, &MachineDir::new(dir.path()), run);
        let bin = program(
            dir.path(),
            r#"echo '{"problems": [{"code": "missing_file", "key": "devices[4].path", "message": "no such file"}]}'"#,
        );
        let rendered = rendered.unwrap();
        let check = |bin: &Path, flags: &str| {
            validate(bin, &FlagSet::parse(flags), Path::new("/c"), &rendered)
        };
        let error = check(&bin, "--validate --json").unwrap_err().to_string();
        assert!(error.ends_with("drive/disk1: no such file"), "{error}");
        // An iris that answers in words alone.
        let bin = program(dir.path(), "echo 'hdd /gone.raw: no such file' >&2; exit 1");
        let error = check(&bin, "--validate").unwrap_err().to_string();
        assert!(error.ends_with("hdd /gone.raw: no such file"), "{error}");
        check(&bin, "").unwrap();
    }

    /// The machine's own PROM, under the name its file has where the module is listed.
    #[test]
    fn iris_runs_the_flash_of_a_node_board_that_it_can_hold() {
        let listed = "format = 6\nproduct = \"origin2000-deskside\"\n\
                      memory_per_node = \"256MiB\"\n[[module]]\nat = \"1\"\n\
                      type = \"origin2000\"\nnodes = [1, 1]\n";
        for (file, name) in [
            (
                machine("origin2000-deskside", &[1, 1], "r10000-180mhz-1mb"),
                "node0-flash.raw",
            ),
            (MachineFile::parse(listed).unwrap(), "1-node0-flash.raw"),
        ] {
            let build = resolve(&Iris::built_in(), &file).unwrap();
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("state")).unwrap();
            assert_eq!(find_prom(dir.path(), &build), None);
            let flash = dir.path().join("state").join(name);
            let file = fs::File::create(&flash).unwrap();
            file.set_len(1 << 20).unwrap();
            assert_eq!(find_prom(dir.path(), &build), Some(flash));
            // An IP35 board's is too big, and iris has a PROM of its own.
            file.set_len(16 << 20).unwrap();
            assert_eq!(find_prom(dir.path(), &build), None);
        }
    }

    #[test]
    fn an_o2_has_its_flash_and_clock_chip_where_qemu_does() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("state")).unwrap();
        fs::write(dir.path().join("state/node0-flash.raw"), [1u8; 16]).unwrap();
        let mut file = machine("o2", &[1], "r12000-400mhz-2mb");
        file.engine.id = "qemu".into();
        let config = render(&file, dir.path(), dir.path(), false);
        let machine = &config["machine"];
        assert!(machine["flash"]
            .as_str()
            .unwrap()
            .ends_with("/state/node0-flash.raw"));
        assert!(machine["rtc"]
            .as_str()
            .unwrap()
            .ends_with("/state/nvram0.raw"));
        assert!(config.get("nvram").is_none());
    }

    #[test]
    fn what_iris_lacks_is_refused_with_what_it_has() {
        let mut file = machine("octane2", &[1], "r12000-360mhz-2mb");
        file.pipe[0].family = "mgras".into();
        file.pipe[0].product = "ssi".into();
        let error = resolve(&Iris::built_in(), &file).unwrap_err().to_string();
        assert!(
            error.contains("offers no graphics product ssi; choose si,"),
            "{error}"
        );
        file.machine.product = "origin300".into();
        assert!(resolve(&Iris::built_in(), &file).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn reset_starts_the_cpu_again_unless_paused() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        thread::spawn(move || {
            for stream in listener.incoming().map_while(|s| s.ok()) {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut stream = stream;
                stream.write_all(b"> ").unwrap();
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                log.lock().unwrap().push(line.trim().to_owned());
                stream.write_all(b"> ").unwrap();
                let _ = reader.read_line(&mut line);
            }
        });
        let session = ExternalIrisSession {
            inner: Arc::new(Inner {
                child: Mutex::new(Command::new("true").spawn().unwrap().into()),
                exit: Mutex::new(None),
                exited: Condvar::new(),
            }),
            monitor: Arc::new(Mutex::new(Some(Address::Tcp(port)))),
            ci_socket: None,
            removable: vec![],
            paused: Mutex::new(false),
            resets: AtomicU32::new(0),
            wake: Arc::new(|_| {}),
        };
        session.control(Control::Reset).unwrap();
        assert_eq!(*seen.lock().unwrap(), ["reset", "machine-start"]);
        seen.lock().unwrap().clear();
        session.control(Control::Pause).unwrap();
        session.control(Control::Reset).unwrap();
        assert_eq!(*seen.lock().unwrap(), ["machine-stop", "reset"]);
    }

    #[test]
    fn a_disk_with_writes_in_qemus_overlay_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("disk.raw"), [0u8; 512]).unwrap();
        let folder = dir
            .path()
            .join("state/overlays")
            .join(origami_machine::sha256_hex(b"0:1"));
        fs::create_dir_all(&folder).unwrap();
        // A qcow2 header whose one-entry top-level table follows it.
        let mut overlay = [0u8; 80];
        overlay[..4].copy_from_slice(b"QFI\xfb");
        overlay[39] = 1;
        overlay[47] = 72;
        fs::write(folder.join("disk.qcow2"), overlay).unwrap();
        let file = origin200_with_disk("disk.raw", true);
        try_render(dir.path(), &file).unwrap();
        overlay[79] = 1;
        fs::write(folder.join("disk.qcow2"), overlay).unwrap();
        let error = try_render(dir.path(), &file).unwrap_err().to_string();
        assert!(error.contains("QEMU saved for disk1"), "{error}");
    }

    fn origin200_with_disk(image: &str, overlay: bool) -> MachineFile {
        let mut file = machine("origin200", &[1], "r10000-180mhz-1mb");
        file.drive.push(Drive {
            overlay,
            ..drive(0, 1, Path::new(image))
        });
        file
    }

    fn try_render(dir: &Path, file: &MachineFile) -> Result<toml::Table> {
        let state = tempfile::tempdir().unwrap();
        render_in(dir, state.path(), file, false)
    }

    #[test]
    fn port_forwards_reach_iris_or_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("disk.raw"), [0u8; 512]).unwrap();
        let mut file = origin200_with_disk("disk.raw", false);
        file.network.mode = "user".into();
        file.network.forward.push(PortForward {
            name: "telnet".into(),
            protocol: "tcp".into(),
            host_port: 0,
            guest_port: 23,
        });
        file.network.forward = resolve_forwards(&file, None).unwrap();
        let port = file.network.forward[0].host_port;
        assert_ne!(port, 0);
        let config = try_render(dir.path(), &file).unwrap();
        let rule = &config["port_forward"][0];
        assert_eq!(rule["host_port"].as_integer(), Some(port.into()), "{rule}");
        assert_eq!(rule["guest_port"].as_integer(), Some(23), "{rule}");
        assert_eq!(rule["bind"].as_str(), Some("localhost"), "{rule}");

        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        file.network.forward[0].host_port = taken.local_addr().unwrap().port();
        let error = resolve_forwards(&file, None).unwrap_err().to_string();
        assert!(error.contains("is not available"), "{error}");
        let error = resolve_forwards(&file, Some("unix:/s")).unwrap_err();
        assert!(error.to_string().contains("shares"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_start_reports_the_status_and_last_output() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("disk.raw"), [0u8; 512]).unwrap();
        let options = ExternalOptions {
            bin: iris_that(dir.path(), "echo no PROM here\nexit 3"),
            display: false,
            hold: false,
            no_audio: true,
            ephemeral: false,
            prom_only: true,
            gdb_port: None,
            ports: false,
            guest_stream: None,
            extra_args: vec![],
        };
        let file = origin200_with_disk("disk.raw", false);
        let error = launch(dir.path(), dir.path(), &file, &options, Arc::new(|_| {}))
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("exit status: 3"), "{error}");
        assert!(error.contains("no PROM here"), "{error}");
    }

    /// An iris that did not get its port runs on without it.
    #[cfg(unix)]
    #[test]
    fn iris_must_say_whether_it_has_the_monitor_port() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("disk.raw"), [0u8; 512]).unwrap();
        let start = |says: &str, ports: bool| {
            let script = format!(
                "port=$(sed -n 's/^monitor_port = //p' \"$2\")\necho \"{says}\"\n\
                 cd \"$(dirname \"$2\")\"\n: > serial-1.sock\n: > serial-2.sock\nexec sleep 60"
            );
            let bin = iris_that(dir.path(), &script);
            let options = ExternalOptions {
                bin,
                display: false,
                hold: false,
                no_audio: true,
                ephemeral: false,
                prom_only: false,
                gdb_port: None,
                ports,
                guest_stream: None,
                extra_args: vec![],
            };
            let file = origin200_with_disk("disk.raw", true);
            launch(dir.path(), dir.path(), &file, &options, Arc::new(|_| {}))
        };
        let launched = start("Monitor listening on 127.0.0.1:$port", true).unwrap();
        let monitor = launched.monitor.lock().unwrap().clone();
        assert!(
            matches!(monitor, Some(Address::Tcp(port)) if BROWSER_BLOCKED_PORTS.contains(&port))
        );
        launched.session.stop(Stop::Force).unwrap();
        assert_eq!(*launched.monitor.lock().unwrap(), None);

        let without = "iris: no monitor: can't bind 127.0.0.1:$port (in use)";
        let refused = start(without, true).err().unwrap();
        assert!(refused.to_string().contains("another program"), "{refused}");

        let both = "Monitor listening on 127.0.0.1:$port\niris: serial1 on 127.0.0.1:8881";
        let refused = start(both, true).err().unwrap();
        assert!(
            refused.to_string().contains("opened port 8881"),
            "{refused}"
        );

        // By default its port is held, so that it runs without a monitor.
        let launched = start(without, false).unwrap();
        assert_eq!(*launched.monitor.lock().unwrap(), None);
        let config = fs::read_to_string(dir.path().join("state/iris.toml")).unwrap();
        let config: toml::Table = config.parse().unwrap();
        let port = config["monitor_port"].as_integer().unwrap() as u16;
        assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_err());
        for control in [Control::Pause, Control::Reset] {
            let error = launched.session.control(control).unwrap_err().to_string();
            assert!(error.contains("--iris-ports"), "{error}");
        }
        launched.session.stop(Stop::Force).unwrap();
        let refused = start("Monitor listening on 127.0.0.1:8888", false)
            .err()
            .unwrap();
        assert!(
            refused.to_string().contains("opened port 8888"),
            "{refused}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn what_needs_an_open_port_is_refused_without_the_option() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("disk.raw"), [0u8; 512]).unwrap();
        let start = |file: &MachineFile, hold: bool| {
            let options = ExternalOptions {
                bin: iris_that(dir.path(), "exit 1"),
                display: false,
                hold,
                no_audio: true,
                ephemeral: false,
                prom_only: false,
                gdb_port: None,
                ports: false,
                guest_stream: None,
                extra_args: vec![],
            };
            launch(dir.path(), dir.path(), file, &options, Arc::new(|_| {}))
                .err()
                .unwrap()
                .to_string()
        };
        let l1 = start(&machine("fuel", &[1], "r14000-500mhz-2mb"), false);
        assert!(
            l1.contains("console") && l1.contains("--iris-ports"),
            "{l1}"
        );
        // A disk that keeps its writes runs without the control socket.
        let held = start(&origin200_with_disk("disk.raw", true), true);
        assert!(held.contains("--iris-ports"), "{held}");
    }

    #[cfg(unix)]
    #[test]
    fn saved_overlay_writes_stay_with_their_image() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        fs::write(dir.join("a.raw"), [1u8; 512]).unwrap();
        fs::write(dir.join("b.raw"), [2u8; 512]).unwrap();
        let file = origin200_with_disk("a.raw", true);
        render_in(dir, dir, &file, false).unwrap();
        assert!(dir.join("state/disks/disk-1.raw.base/base.json").is_file());
        let writes = dir.join("state/disks/disk-1.raw.overlay");
        fs::write(&writes, b"saved").unwrap();
        render_in(dir, dir, &file, false).unwrap();

        let other = origin200_with_disk("b.raw", true);
        for ephemeral in [false, true] {
            let scratch = tempfile::tempdir().unwrap();
            let state = if ephemeral { scratch.path() } else { dir };
            let error = render_in(dir, state, &other, ephemeral).unwrap_err();
            assert!(error.to_string().contains("a.raw"), "{error}");
        }

        let scratch = tempfile::tempdir().unwrap();
        render_in(dir, scratch.path(), &file, true).unwrap();
        let copy = scratch.path().join("state/disks/disk-1.raw.overlay");
        assert_eq!(fs::read(&copy).unwrap(), b"saved");
        fs::write(&copy, b"thrown away").unwrap();
        assert_eq!(fs::read(&writes).unwrap(), b"saved");
    }

    #[cfg(unix)]
    #[test]
    fn disks_with_one_id_on_two_buses_keep_their_writes_apart() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        fs::write(dir.join("a.raw"), [1u8; 512]).unwrap();
        fs::write(dir.join("b.raw"), [2u8; 512]).unwrap();
        let mut file = origin200_with_disk("a.raw", true);
        let mut second = origin200_with_disk("b.raw", true).drive.remove(0);
        (second.name, second.bus) = ("disk2".into(), 1);
        file.drive.push(second);
        let config = render(&file, dir, dir, false);
        let devices = config["devices"].as_array().unwrap();
        let paths = devices.iter().filter_map(|device| device.get("path"));
        let paths: Vec<_> = paths
            .map(|path| Path::new(path.as_str().unwrap()))
            .collect();
        assert_eq!(paths.len(), 2);
        for ((key, image), path) in [("1", "a.raw"), ("17", "b.raw")].into_iter().zip(paths) {
            assert_eq!(path, dir.join(format!("state/disks/disk-{key}.raw")));
            assert_eq!(fs::read(path).unwrap(), fs::read(dir.join(image)).unwrap());
        }
    }

    #[cfg(unix)]
    #[test]
    fn chd_writes_of_the_built_in_engine_are_not_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        fs::create_dir(dir.join("state")).unwrap();
        fs::write(dir.join("base.chd"), b"base").unwrap();
        let file = origin200_with_disk("base.chd", true);
        let built_in = crate::overlay::machine_disks(dir, &file, false).unwrap();
        fs::write(&built_in.diffs[0].1, b"built-in").unwrap();
        built_in.attached().unwrap();

        let error = render_in(dir, dir, &file, false).unwrap_err();
        assert!(error.to_string().contains("built-in"), "{error}");
        let scratch = tempfile::tempdir().unwrap();
        render_in(dir, scratch.path(), &file, true).unwrap();
        let copy = scratch.path().join("state/disks/disk-1.chd.diff.chd");
        assert_eq!(fs::read(copy).unwrap(), b"built-in");
    }

    #[cfg(unix)]
    #[test]
    fn ci_mode_is_used_only_if_it_keeps_a_disks_writes() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("disk.raw"), [0u8; 512]).unwrap();
        let args = dir.path().join("args");
        let script = format!("echo \"$@\" > {}\nexit 1", args.display());
        let bin = iris_that(dir.path(), &script);
        let plain = fs::read_to_string(&bin).unwrap();
        let options = ExternalOptions {
            bin: bin.clone(),
            display: false,
            hold: false,
            no_audio: true,
            ephemeral: false,
            prom_only: false,
            gdb_port: None,
            ports: false,
            guest_stream: None,
            extra_args: vec![],
        };
        const KEEP: &str = "--ci-keep-overlays";
        for (overlay, supported, ci, keep) in [
            (true, "", false, false),
            (true, KEEP, true, true),
            (false, KEEP, true, false),
        ] {
            let help = format!("--json {supported} --ci");
            fs::write(&bin, plain.replace("--json --ci", &help)).unwrap();
            let file = origin200_with_disk("disk.raw", overlay);
            assert!(launch(dir.path(), dir.path(), &file, &options, Arc::new(|_| {})).is_err());
            let passed = fs::read_to_string(&args).unwrap();
            assert_eq!(passed.contains("--ci-socket"), ci, "{passed}");
            assert_eq!(passed.contains(KEEP), keep, "{passed}");
        }
    }

    #[test]
    fn a_port_counts_as_iriss_once_iris_says_it_serves_it() {
        for (line, port) in [
            ("Monitor listening on 127.0.0.1:6665", Some(6665)),
            ("iris: Fuel L1 on 127.0.0.1:6666", Some(6666)),
            (
                "GDB stub: listening on 127.0.0.1:6667 (GDB: target remote 127.0.0.1:6667)",
                Some(6667),
            ),
            ("iris: no monitor: can't bind 127.0.0.1:6665 (in use)", None),
            (
                "iris: Fuel L1: port 6666 unavailable; is another iris using it? (fuel.l1_port)",
                None,
            ),
        ] {
            assert_eq!(announced_port(line), port, "{line}");
        }
    }

    #[cfg(all(unix, feature = "runner"))]
    #[test]
    fn origami_finds_what_iris_writes_to_an_overlay() {
        use origami_engine::Engine;
        let root = tempfile::tempdir().unwrap();
        let image = root.path().join("disk.raw");
        fs::write(&image, [0; 1024]).unwrap();
        let mut file = machine("origin200", &[2], "r10000-180mhz-1mb");
        file.drive.push(drive(0, 1, &image));
        file.drive[0].overlay = true;
        let config = render(&file, root.path(), root.path(), false);
        let devices = config["devices"].as_array().unwrap();
        let path = devices.iter().find_map(|device| device.get("path"));
        let path = path.unwrap().as_str().unwrap();
        let engine = crate::IrisEngine::new("origami");
        let (dir, drive) = (MachineDir::new(root.path()), &file.drive[0]);
        assert_eq!(engine.guest_writes(&dir, drive), Vec::<PathBuf>::new());
        let overlay = format!("{path}.overlay");
        let kind = iris::block_node::ImageKind::Disk;
        let mut disk = iris::block_node::open_image(path, kind, true, None).unwrap();
        // The file is there, but the guest has written nothing.
        assert!(Path::new(&overlay).is_file());
        for built_in in [true, false] {
            assert!(dir.external_iris_writes(drive, built_in).is_empty());
        }
        assert!(engine.guest_writes(&dir, drive).is_empty());
        disk.write(512, &[7; 512]).unwrap();
        disk.flush().unwrap();
        // The iris built into Origami reads them too, so a move leaves nothing behind.
        assert_eq!(engine.guest_writes(&dir, drive), [PathBuf::from(&overlay)]);
        assert_eq!(dir.external_iris_writes(drive, true), Vec::<PathBuf>::new());
        let disks = crate::overlay::machine_disks(root.path(), &file, false).unwrap();
        assert_eq!(format!("{}.overlay", disks.file.drive[0].image), overlay);

        // Nor does it take those with no record, or a CHD's.
        fs::remove_dir_all(format!("{path}.base")).unwrap();
        assert_eq!(engine.guest_writes(&dir, drive), Vec::<PathBuf>::new());
        assert_eq!(
            dir.external_iris_writes(drive, true),
            [PathBuf::from(overlay)]
        );
        let mut chd = drive.clone();
        chd.image = root.path().join("disk.chd").display().to_string();
        let diff = root.path().join("state/disks/disk-1.chd.diff.chd");
        fs::write(&diff, b"diff").unwrap();
        assert!(dir.external_iris_writes(&chd, true).contains(&diff));
        assert_eq!(engine.guest_writes(&dir, &chd), Vec::<PathBuf>::new());
    }
}
