//! The runner half: builds the machine with iris linked in and hosts it for
//! `origami _serve`. Needs the `runner` feature.

use crate::config::{self, Host};
use crate::describe::{self, Iris};
use crate::session::CONSOLE;
use crate::ENGINE;
use iris::block_node::host_disk_full_errors;
use iris::gdb_stub::CpuDebug;
use iris::gfx_display::GfxDisplay;
use iris::workstation::Workstation;
use origami_engine::{
    ConsoleInfo, ConsoleIo, Control, DisplayEndpoint, Facts, MachineId, Result, RunProblem,
    RunState, Session, Stop, Wake,
};
use origami_host::{DebugBackend, DebugError, Exit, ExtraConsole, Hosted};
use origami_machine::control::{
    copy_stores_for_ephemeral, lock_for_edit, lock_to_start, reap_orphaned_ephemerals, EphemeralDir,
};
use origami_machine::dir::MachineDir;
use origami_machine::files::Texts;
use origami_machine::read_machine;
use origami_protocol::Stream;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a screen dump waits for the PROM to set a video mode.
const FIRST_PICTURE: Duration = Duration::from_secs(30);

/// Host the iris machine in `dir` until it exits. It is the machine in
/// `machine_file` when one is given, else the one `machine.toml` describes.
pub fn serve(
    dir: &Path,
    machine_file: Option<&Path>,
    started_by: &str,
    foreground: bool,
    hold: bool,
    display: bool,
) -> Result<Exit> {
    serve_with_options(
        dir,
        machine_file,
        started_by,
        crate::ServeOptions {
            foreground,
            hold,
            display,
            no_audio: false,
            ephemeral: false,
            ephemeral_dir: None,
            planned: false,
            runner: Default::default(),
        },
    )
}

/// Host an Iris machine with explicit launch options.
pub fn serve_with_options(
    dir: &Path,
    machine_file: Option<&Path>,
    started_by: &str,
    options: crate::ServeOptions,
) -> Result<Exit> {
    let crate::ServeOptions {
        foreground,
        hold,
        display,
        no_audio,
        ephemeral,
        ephemeral_dir,
        planned,
        runner,
    } = options;
    let socket_root = runner.sockets.private_dir();
    #[cfg(target_os = "android")]
    if socket_root.is_none() {
        return Err("Android requires a private socket root".into());
    }
    #[cfg(not(unix))]
    if socket_root.is_some() {
        return Err("private runner requires Unix sockets".into());
    }
    let disposable = match &ephemeral_dir {
        Some(path) => Some(EphemeralDir::attach(path)?),
        None if ephemeral => {
            reap_orphaned_ephemerals();
            Some(EphemeralDir::create()?)
        }
        None => None,
    };
    #[cfg(not(unix))]
    if disposable.is_some() {
        return Err("disposable runs of iris machines need a Unix host".into());
    }
    if disposable.is_some() && socket_root.is_some() {
        return Err("a private runner takes no disposable run".into());
    }
    let state_dir = disposable.as_ref().map_or(dir, |d| d.path.as_path());
    let (detect_disk_full, start_muted) = (runner.disk_full_detection, runner.start_muted);
    origami_host::apply_host_tuning();
    // In the unit tests it would end them all at the first failure, unnamed.
    if !cfg!(test) {
        install_panic_exit();
    }
    let mut file = match machine_file {
        Some(path) => toml::from_str::<Texts>(&std::fs::read_to_string(path)?)?.parse()?,
        None => read_machine(dir)?,
    };
    origami_machine::peripherals::refuse(&file)?;
    let machines = describe::description(&Iris::built_in());
    let build = &origami_machine::validate(&machines, dir, &file)?;
    if socket_root.is_some() {
        config::check_private(build, &file)?;
    } else {
        config::check(build, &file)?;
    }
    if disposable.is_some() {
        origami_machine::stores::check_state(dir, build)?;
        copy_stores_for_ephemeral(dir, state_dir, &build.stores)?;
        let prom = dir.join("state/iris-prom.bin");
        if prom.is_file() {
            std::fs::copy(prom, state_dir.join("state/iris-prom.bin"))?;
        }
    }
    let lock = if machine_file.is_none() || planned {
        lock_to_start(dir, state_dir, &file)?
    } else {
        let lock = lock_for_edit(state_dir, "starting it again")?;
        if state_dir == dir {
            origami_machine::shared_image::refuse_conflicts(dir, &file.drive)?;
        }
        lock
    };
    origami_qemu::control::refuse_orphan(state_dir)?;
    // A foreground run has no starter to clear what an earlier stop left.
    if foreground {
        origami_qemu::runtime::clear_start_cancel(state_dir);
    }
    let marker = origami_qemu::runtime::RunnerMarker::write(state_dir)?;
    // Looked at between the steps of the start: building the machine cannot be interrupted.
    let check = || -> Result<()> {
        if origami_qemu::runtime::start_cancelled(state_dir) {
            return Err("the start was cancelled".into());
        }
        Ok(())
    };
    check()?;
    // The guest's DNS goes through the app on Android; elsewhere iris's own resolver.
    #[allow(unused_mut)]
    let mut resolver: Option<Arc<dyn iris::net::DnsResolver>> = None;
    #[cfg(target_os = "android")]
    if file.network.mode == "user" {
        let root = socket_root.ok_or("Android requires a private socket root")?;
        resolver = Some(Arc::new(AndroidDns::open(root)?));
    }
    #[cfg(unix)]
    let private = socket_root
        .map(|root| origami_machine::control::PrivatePaths::new(root, dir))
        .transpose()?;
    #[cfg(unix)]
    if let Some(paths) = &private {
        paths.prepare()?;
        paths.clear_stale(&lock)?;
    }
    // Shares, and on private sockets a hosted private network, need the switch.
    let shares = match socket_root {
        #[cfg(unix)]
        Some(root) if !file.share.is_empty() || file.network.mode == "private" => {
            origami_machine::shares::start_private(dir, &file, root)?
        }
        None if !file.share.is_empty() => {
            origami_machine::shares::start_with_pcap(state_dir, dir, &file, None)?
        }
        _ => None,
    };
    if shares.is_some() && !file.share.is_empty() {
        eprintln!(
            "sharing {} folder(s) on the guest network",
            file.share.len()
        );
    }
    let forwards = crate::external::resolve_forwards(&file, None)?;
    file.network.forward = forwards.clone();
    let nat_peer = if let Some(shares) = shares.as_ref().filter(|_| file.network.mode == "user") {
        let addresses = origami_machine::addressing::Addresses::of(&file)?;
        let gateway = iris::net::GatewayConfig {
            gateway_ip: addresses.host(),
            client_ip: addresses.guest(),
            netmask: std::net::Ipv4Addr::new(255, 255, 255, 0),
            dns_resolver: resolver.clone(),
            isolate_host_loopback: cfg!(target_os = "android"),
            port_forwards: forwards
                .iter()
                .map(|rule| iris::config::PortForwardConfig {
                    proto: if rule.protocol == "tcp" {
                        iris::config::ForwardProto::Tcp
                    } else {
                        iris::config::ForwardProto::Udp
                    },
                    host_port: rule.host_port,
                    guest_port: rule.guest_port,
                    bind: iris::config::ForwardBind::Localhost,
                })
                .collect(),
            ..Default::default()
        };
        Some(crate::shares_nat::NatPeer::start(
            &shares.ports().network,
            gateway,
        )?)
    } else {
        None
    };
    check()?;
    let mac = file
        .identity
        .as_ref()
        .map_or(crate::nvram::DEFAULT_MAC, |i| &i.mac);
    let mac = crate::nvram::parse_mac(mac).ok_or("the identity MAC is malformed")?;
    for item in &build.stores {
        if let Some(kind) = crate::nvram::Kind::of(&item.initial) {
            crate::nvram::seed(
                &origami_machine::stores::state_path(state_dir, item),
                kind,
                mac,
                config::prom_console(&file),
            )?;
        }
    }
    fill_blank_stores(state_dir, build)?;
    let clocks = crate::clock::Clocks::take(dir, state_dir, build, false)?;
    #[cfg(unix)]
    let disks = if disposable.is_some() {
        crate::overlay::disposable_disks(state_dir, dir, &file)?
    } else {
        crate::overlay::machine_disks(dir, &file, private.is_some())?
    };
    #[cfg(unix)]
    let (mut file, diffs) = (disks.file.clone(), disks.diffs.clone());
    #[cfg(unix)]
    if let Some(endpoint) = &mut file.network.endpoint {
        if !endpoint.starts_with("tcp:") {
            *endpoint = MachineDir::new(dir).resolve(endpoint).display().to_string();
        }
    }
    // Iris keeps these diffs beside the image on Windows.
    #[cfg(not(unix))]
    let diffs = Vec::new();
    // The NIC joins the switch's guest side when there is one.
    let guest = shares.as_ref().map(|running| match running.ports().guest {
        origami_machine::shares::Listen::Tcp(port) => format!("tcp:127.0.0.1:{port}"),
        origami_machine::shares::Listen::Unix(path) => format!("unix:{}", path.display()),
    });
    #[allow(unused_mut)]
    let mut host = Host {
        guest: guest.as_deref(),
        no_audio: true,
        diffs: &diffs,
        ..Default::default()
    };
    #[cfg(unix)]
    if private.is_some() {
        host.private = true;
        host.no_audio = no_audio;
    }
    let rendered = config::for_runner(build, &file, &MachineDir::new(state_dir), &host)?;
    let cfg = configured(&rendered)?;
    let removable = file
        .drive
        .iter()
        .filter(|drive| drive.kind == "cdrom")
        .map(|drive| (drive.name.clone(), config::drive_id(drive) as usize))
        .collect::<Vec<_>>();
    #[cfg(unix)]
    let display = display.then(|| {
        private
            .as_ref()
            .map_or_else(|| crate::display_socket(state_dir), |p| p.display.clone())
    });
    #[cfg(not(unix))]
    let display = display.then(|| crate::display_socket(state_dir));
    if let Some(path) = display
        .as_ref()
        .filter(|p| p.as_os_str().len() > crate::SOCKET_PATH_MAX)
    {
        return Err(format!(
            "the display socket path {} is too long for a socket",
            path.display()
        )
        .into());
    }
    let display_protocol = if display.is_some() { 4 } else { 0 };
    let _share_lifetime = (&shares, &nat_peer);
    let name = format!("iris-{}", std::process::id());
    let is_private = {
        #[cfg(unix)]
        {
            private.is_some()
        }
        #[cfg(not(unix))]
        {
            false
        }
    };
    let start = |wake| {
        check()?;
        let mut cfg = cfg;
        #[cfg(target_os = "android")]
        {
            cfg.dns_resolver = resolver;
            cfg.network.isolate_host_loopback = true;
        }
        let disk_write_fault =
            detect_disk_full.then(|| DiskWriteFault(AtomicU64::new(host_disk_full_errors())));
        cfg.settle_jitv2_threads();
        if start_muted {
            iris::host_audio::set_muted(true);
        }
        // Nothing here uses iris's monitor. IRIS_MONITOR=1 keeps it, but not on private sockets.
        if is_private || !iris::env_vars::MONITOR.is_set() {
            iris::env_vars::MONITOR.set(false);
        }
        crate::clock::forget_flash_record(dir, state_dir, build)?;
        let (console, extra_consoles) = connect_lines(build, &mut cfg)?;
        let machine = workstation(cfg)?;
        // A guest power-off ends the machine, not this process.
        iris::env_vars::EXIT_ON_POWEROFF.set(false);
        #[cfg(unix)]
        disks.attached()?;
        let session = Arc::new(LocalSession::start(
            machine,
            removable.clone(),
            hold,
            wake,
            display.as_deref(),
            disk_write_fault,
        )?);
        let debugger = Arc::new(LocalDebugger(session.clone()));
        Ok(Hosted {
            session,
            engine: ENGINE,
            engine_console: 0,
            engine_socket: None,
            engine_stream: Some(console),
            primary_console: None,
            extra_consoles,
            port_bindings: Vec::new(),
            qmp_port: 0,
            qmp_socket: None,
            events_port: 0,
            events_socket: None,
            gdb_port: None,
            debug_backend: Some(debugger),
            name,
            engine_pid: 0,
            display_protocol,
            display_socket: display,
            engine_version: None,
            command_line: Vec::new(),
            forwards,
            pcap: None,
            removable: removable.into_iter().map(|(name, _)| name).collect(),
            connect_console: true,
            arch: "mips64".into(),
            line_input: vec![],
            resume_after_start_lines: false,
            keep: Box::new((clocks, marker, lock)),
        })
    };
    #[cfg(unix)]
    if let Some(paths) = private {
        return origami_host::host_private(dir, started_by, &paths.control, start);
    }
    origami_host::host_session(
        dir,
        state_dir,
        disposable.is_some(),
        started_by,
        foreground,
        false,
        start,
    )
}

/// The configuration as iris reads it, once it finds nothing wrong with it.
fn configured(rendered: &config::Rendered) -> Result<iris::config::MachineConfig> {
    let mut cfg = iris::config::MachineConfig::from_toml_str(&rendered.text)?;
    cfg.resolve_slots()?;
    let problems = iris::validate_config::problems(&cfg);
    rendered.refuse(serde_json::to_value(problems)?)?;
    Ok(cfg)
}

/// Keeps every serial line of the machine inside the runner. Returns the
/// runner's ends of its console and of its second port.
fn connect_lines(
    build: &origami_machine::Build,
    cfg: &mut iris::config::MachineConfig,
) -> Result<(Stream, Vec<ExtraConsole>)> {
    let iris = Iris::built_in();
    let ports: Vec<_> = iris.model(build)?.names.serial().collect();
    let (mut console, mut extra) = (None, Vec::new());
    for line in iris::dev::serial_dev::consoles(cfg.machine.profile) {
        let port = match line.as_str() {
            "serial1" => ports.first(),
            "serial2" => ports.get(1),
            _ => None,
        };
        let ours = port.copied().unwrap_or(&line);
        // A machine that lists its modules names the line's module too.
        let is_ours = |name: &str| name.rsplit('/').next() == Some(ours);
        let found = build
            .consoles
            .iter()
            .find(|line| line.chardev.as_deref().is_some_and(is_ours));
        let end = match found.map(|line| line.kind.as_str()) {
            Some("console") => {
                let (guest, runner) = crate::wire::pair()?;
                console = Some(runner);
                guest
            }
            Some("second-port") => {
                let (guest, runner) = crate::wire::pair()?;
                extra.push(ExtraConsole {
                    name: ours.into(),
                    port: 0,
                    socket: None,
                    stream: Some(runner),
                });
                guest
            }
            _ => iris::dev::serial_host::null_serial_backend(),
        };
        cfg.serial_ends.supply(&line, end);
    }
    Ok((console.ok_or("iris has no console line here")?, extra))
}

/// Give the stores whose first contents only iris has those contents, where
/// they are still blank.
fn fill_blank_stores(dir: &Path, build: &origami_machine::Build) -> Result<()> {
    use iris::dev::{elsc_nvram, embedded_prom};
    for item in &build.stores {
        let path = origami_machine::stores::state_path(dir, item);
        let blank = || std::fs::read(&path).map(|bytes| bytes.iter().all(|&b| b == 0));
        let contents = match item.initial.as_str() {
            "boot-prom" if blank()? => {
                let mut flash = embedded_prom::get(embedded_prom::EmbeddedProm::Ip32)?;
                flash.resize(item.size as usize, 0xff);
                flash
            }
            "controller-nvram" if blank()? && build.product == "origin200" => {
                elsc_nvram::origin200_image().to_vec()
            }
            // Module 1, as iris starts one itself.
            "controller-nvram" if blank()? => elsc_nvram::origin2000_image(1).to_vec(),
            _ => continue,
        };
        std::fs::write(&path, contents)?;
    }
    Ok(())
}

type Published = origami_display_producer::Producer;

fn publish_display(
    display: &Arc<dyn GfxDisplay>,
    machine: &dyn Workstation,
    cpu: Arc<dyn CpuDebug>,
    path: &Path,
) -> Result<Published> {
    Ok(crate::publish::start(
        display.clone(),
        machine.get_ps2(),
        cpu,
        path,
    )?)
}

/// End the process at once with `code`, skipping the exit handlers a half
/// torn-down iris would trip over.
pub fn exit_now(code: i32) -> ! {
    #[cfg(unix)]
    // SAFETY: _exit takes no pointers.
    unsafe {
        libc::_exit(code)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: TerminateProcess on our own pseudo handle takes no pointers.
        unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
        std::process::abort()
    }
}

/// A panic on any iris thread ends the runner at once with its message in
/// the log, instead of leaving a machine with a dead thread running.
fn install_panic_exit() {
    std::panic::set_hook(Box::new(|info| {
        eprintln!("iris runner panicked: {info}");
        exit_now(101)
    }));
}

#[cfg(target_os = "android")]
struct AndroidDns(origami_net::android_dns::DnsClient);

#[cfg(target_os = "android")]
impl AndroidDns {
    fn open(root: &Path) -> Result<Self> {
        use std::os::unix::fs::FileTypeExt;

        let path = root.join("dns");
        if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket()) {
            return Err(format!("Android DNS service is unavailable at {}", path.display()).into());
        }
        let client = origami_net::android_dns::DnsClient::new(&path, Duration::from_secs(4))?;
        client.check_ready().map_err(|error| {
            format!(
                "Android DNS service is unavailable at {}: {error}",
                path.display()
            )
        })?;
        Ok(Self(client))
    }
}

#[cfg(target_os = "android")]
impl std::fmt::Debug for AndroidDns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AndroidDns")
    }
}

#[cfg(target_os = "android")]
impl iris::net::DnsResolver for AndroidDns {
    fn query(&self, packet: &[u8]) -> std::io::Result<Vec<u8>> {
        self.0.query(packet)
    }
}

/// Build the machine on a thread with the stack iris needs.
fn workstation(cfg: iris::config::MachineConfig) -> Result<Box<dyn Workstation>> {
    let built = std::thread::Builder::new()
        .name("iris-build".into())
        .stack_size(256 << 20)
        .spawn(move || iris::workstation::build(cfg))?
        .join()
        .map_err(|_| "iris panicked while building the machine")?;
    Ok(built?)
}

enum Phase {
    /// Built and not yet released.
    Prelaunch,
    Running,
    Paused {
        problem: Option<RunProblem>,
    },
    Exited {
        code: Option<i32>,
        last_error: Option<String>,
    },
}

/// How many of the full-disk errors iris counts have paused the guest.
struct DiskWriteFault(AtomicU64);

impl DiskWriteFault {
    fn pause_pending(&self, errors: u64, pause: impl FnOnce() -> bool) -> bool {
        if errors == self.0.load(Ordering::Relaxed) || !pause() {
            return false;
        }
        self.0.store(errors, Ordering::Relaxed);
        true
    }

    /// `errors` is the count from before the resume, so a new one pauses again.
    fn resume_after_fault(&self, errors: u64, resume: impl FnOnce() -> bool) -> bool {
        if !resume() {
            return false;
        }
        self.0.store(errors, Ordering::Relaxed);
        true
    }
}

/// iris's machine as a session, inside the runner.
pub struct LocalSession {
    machine: Mutex<Option<Box<dyn Workstation>>>,
    cpu: Arc<dyn CpuDebug>,
    display: Option<Arc<dyn GfxDisplay>>,
    /// The display protocol 4 producer, until the machine stops.
    published: Mutex<Option<Published>>,
    removable: Vec<(String, usize)>,
    /// Held across a transition, so a status read never sees a reset or a
    /// resume half done as a guest power-off.
    phase: Mutex<Phase>,
    disk_write_fault: Option<DiskWriteFault>,
    wake: Wake,
    /// iris's process-wide power-off count when this session began.
    power_offs_at_start: u64,
}

impl LocalSession {
    fn start(
        mut machine: Box<dyn Workstation>,
        removable: Vec<(String, usize)>,
        hold: bool,
        wake: Wake,
        publish: Option<&Path>,
        disk_write_fault: Option<DiskWriteFault>,
    ) -> Result<Self> {
        let power_offs_at_start = iris::workstation::guest_power_offs();
        machine.register_system_controller();
        let cpu = machine.get_cpu_debug();
        let display = machine.get_display();
        let published = match (publish, &display) {
            (Some(path), Some(display)) => {
                Some(publish_display(display, &*machine, cpu.clone(), path)?)
            }
            (Some(_), None) => return Err("this machine has no display to publish".into()),
            _ => None,
        };
        machine.start();
        // iris starts the CPU with the machine only in a release build.
        if hold {
            cpu.stop();
        } else if !machine.cpu_is_running() {
            machine.cpu_start();
        }
        Ok(Self {
            machine: Mutex::new(Some(machine)),
            cpu,
            display,
            published: Mutex::new(published),
            removable,
            phase: Mutex::new(if hold {
                Phase::Prelaunch
            } else {
                Phase::Running
            }),
            disk_write_fault,
            wake,
            power_offs_at_start,
        })
    }

    fn machine<R>(&self, f: impl FnOnce(&mut dyn Workstation) -> R) -> Result<R> {
        let mut guard = self.machine.lock().unwrap_or_else(|e| e.into_inner());
        let machine = guard.as_mut().ok_or("the machine has exited")?;
        Ok(f(machine.as_mut()))
    }

    fn end(&self, phase: &mut Phase, code: Option<i32>, last_error: Option<String>) {
        *phase = Phase::Exited { code, last_error };
        (self.wake)(MachineId(0));
    }
}

/// `origami debug` on the machine in this process.
struct LocalDebugger(Arc<LocalSession>);

impl LocalDebugger {
    /// Run `read` with the processor stopped: iris holds the processor's lock
    /// for as long as it runs.
    fn stopped<R>(
        &self,
        read: impl FnOnce(&dyn CpuDebug) -> R,
    ) -> std::result::Result<(bool, R), String> {
        let session = &self.0;
        let phase = session.phase.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*phase, Phase::Exited { .. }) {
            return Err("the machine has exited".into());
        }
        let running = matches!(*phase, Phase::Running) && session.cpu.is_running();
        if running {
            session.cpu.stop();
        }
        let out = read(session.cpu.as_ref());
        // A guest that powered off meanwhile stays off.
        if running && iris::workstation::guest_power_offs() == session.power_offs_at_start {
            session.cpu.start();
        }
        Ok((matches!(*phase, Phase::Running), out))
    }

    fn control(&self, control: Control, running: bool) -> std::result::Result<Value, String> {
        self.0.control(control).map_err(|e| e.to_string())?;
        Ok(json!({ "running": running }))
    }
}

impl DebugBackend for LocalDebugger {
    fn status(&self) -> std::result::Result<Value, String> {
        let (running, regs) = self.stopped(|cpu| cpu.read_regs())?;
        Ok(json!({
            "running": running,
            "gdb_port": null,
            "arch": "mips64",
            "cpus": [{ "index": 0, "pc": format!("0x{:x}", regs.pc), "halted": false }],
        }))
    }

    fn pause(&self) -> std::result::Result<Value, String> {
        self.control(Control::Pause, false)
    }

    fn resume(&self) -> std::result::Result<Value, String> {
        self.control(Control::Resume, true)
    }

    fn regs(&self, cpu: u32) -> std::result::Result<Value, String> {
        origami_host::iris_cpu(cpu)?;
        let (_, regs) = self.stopped(|cpu| cpu.read_regs())?;
        let mut values = [0; 38];
        values[..32].copy_from_slice(&regs.r);
        let cp0 = &regs.cp0;
        values[32..].copy_from_slice(&[
            cp0.status,
            regs.lo,
            regs.hi,
            cp0.badvaddr,
            cp0.cause,
            regs.pc,
        ]);
        Ok(origami_host::mips64_regs("mips64", cpu, "iris", &values))
    }

    fn mem(
        &self,
        cpu: u32,
        space: &str,
        addr: u64,
        len: usize,
    ) -> std::result::Result<Vec<u8>, String> {
        origami_host::iris_cpu(cpu)?;
        let (_, bytes) = self.stopped(|cpu| {
            let from = match space {
                "physical" => {
                    origami_host::mips64_physical_address(addr, cpu.read_regs().cp0.status)?
                }
                // A 32-bit address stands for its sign extension.
                _ => u32::try_from(addr).map_or(addr, |low| i64::from(low as i32) as u64),
            };
            let mut bytes = vec![0; len];
            cpu.read_mem(from, &mut bytes)
                .map_err(|()| format!("iris cannot read memory at 0x{addr:x}"))?;
            Ok::<_, String>(bytes)
        })?;
        bytes
    }

    fn translate(&self, _cpu: u32, _addr: u64) -> std::result::Result<Value, DebugError> {
        Err(DebugError::Unsupported(
            "the built-in iris does not expose its TLB".into(),
        ))
    }

    fn jit(&self) -> std::result::Result<Value, String> {
        Err("the built-in iris does not expose JIT statistics".into())
    }

    fn raw(&self, _command: &str, _hmp: bool) -> std::result::Result<Value, String> {
        Err("the built-in iris has no monitor".into())
    }
}

impl Session for LocalSession {
    fn id(&self) -> MachineId {
        MachineId(0)
    }

    fn display(&self) -> DisplayEndpoint {
        DisplayEndpoint::None
    }

    fn consoles(&self) -> Vec<ConsoleInfo> {
        vec![ConsoleInfo {
            name: CONSOLE.into(),
            primary: true,
        }]
    }

    fn open_console(&self, _name: &str) -> Result<Box<dyn ConsoleIo>> {
        Err("the runner serves the console through its broker".into())
    }

    fn can_mute_host_audio(&self) -> bool {
        true
    }

    fn set_host_audio_muted(&self, muted: bool) -> Result<()> {
        iris::host_audio::set_muted(muted);
        Ok(())
    }

    fn control(&self, c: Control) -> Result<()> {
        let mut phase = self.phase.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*phase, Phase::Exited { .. }) {
            return Err("the machine has exited".into());
        }
        match c {
            Control::Reset => {
                // iris's reset needs more stack than a connection thread has in a debug build.
                let fault = self.machine(|m| {
                    std::thread::scope(|scope| {
                        std::thread::Builder::new()
                            .name("iris-reset".into())
                            .stack_size(256 << 20)
                            .spawn_scoped(scope, || {
                                m.reset();
                                m.fatal_fault().map(|f| f.to_string())
                            })
                            .map(|thread| thread.join())
                    })
                })?;
                let fault = fault?.map_err(|_| "iris panicked while resetting the machine")?;
                if let Some(fault) = fault {
                    return Err(format!("iris cannot reset the machine: {fault}").into());
                }
                // A reset keeps a paused or held machine paused or held.
                if matches!(*phase, Phase::Running) {
                    self.cpu.start();
                }
            }
            Control::Pause => {
                if matches!(*phase, Phase::Running) {
                    self.cpu.stop();
                    *phase = Phase::Paused { problem: None };
                }
            }
            Control::Resume => {
                if !matches!(*phase, Phase::Running) {
                    if let (Phase::Paused { problem: Some(_) }, Some(fault)) =
                        (&*phase, &self.disk_write_fault)
                    {
                        if !fault.resume_after_fault(host_disk_full_errors(), || {
                            self.cpu.start();
                            self.cpu.is_running()
                        }) {
                            return Err("iris did not resume the guest".into());
                        }
                        *phase = Phase::Running;
                        return Ok(());
                    }
                    self.cpu.start();
                    *phase = Phase::Running;
                }
            }
            Control::PowerButton => return Err("iris does not model a power button".into()),
            Control::Nmi => return Err("iris does not model an NMI".into()),
        }
        Ok(())
    }

    fn media(&self, drive: &str, image: Option<&Path>) -> Result<()> {
        let Some(&(_, target)) = self.removable.iter().find(|(name, _)| name == drive) else {
            return Err(format!("{drive} is not a removable drive of this machine").into());
        };
        let changer = self
            .machine(|m| m.disc_changer())?
            .ok_or("this machine has no CD-ROM drive")?;
        match image {
            Some(image) => changer
                .load_disc(target, image.display().to_string())
                .map(drop),
            None => changer.eject_to_empty(target),
        }
        .map_err(Into::into)
    }

    fn screendump(&self, head: usize, path: &Path) -> Result<()> {
        if head != 0 {
            return Err("an iris machine has one head".into());
        }
        let display = self.display.as_ref().ok_or("this machine has no display")?;
        let deadline = Instant::now() + FIRST_PICTURE;
        let mut pixels = Vec::new();
        let (width, height) = loop {
            iris::gfx_display::wait_fresh_frame(display.as_ref(), Duration::from_millis(250));
            if let Some((w, h, _)) = iris::gfx_display::copy_frame(display.as_ref(), &mut pixels) {
                break (w, h);
            }
            if Instant::now() >= deadline {
                return Err("the machine has no picture yet".into());
            }
        };
        // 0xAABBGGRR words, R in the low byte, to a binary PPM.
        let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
        out.reserve(pixels.len() * 3);
        for p in &pixels {
            out.extend_from_slice(&[*p as u8, (*p >> 8) as u8, (*p >> 16) as u8]);
        }
        std::fs::write(path, out)?;
        Ok(())
    }

    fn stop(&self, how: Stop) -> Result<()> {
        // Closes the socket before the machine goes.
        drop(
            self.published
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take(),
        );
        let mut phase = self.phase.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*phase, Phase::Exited { .. }) {
            return Ok(());
        }
        let mut guard = self.machine.lock().unwrap_or_else(|e| e.into_inner());
        let mut flush = Ok(());
        if let Some(mut machine) = guard.take() {
            match how {
                // The order iris's own exit uses: flush, stop, flush.
                Stop::Clean { .. } => {
                    flush = machine.flush_disks();
                    machine.stop();
                    flush = flush.and(machine.flush_disks());
                }
                Stop::Force => machine.stop(),
            }
            // Dropping a stopped iris machine can fault on its way out; the
            // process is about to end, so leave it be.
            std::mem::forget(machine);
        }
        drop(guard);
        if let Err(error) = flush {
            let why = format!("flushing the disks failed, so guest writes may be lost: {error}");
            self.end(&mut phase, Some(1), Some(why.clone()));
            return Err(why.into());
        }
        let code = matches!(how, Stop::Clean { .. }).then_some(0);
        self.end(&mut phase, code, None);
        Ok(())
    }

    fn resets(&self) -> u32 {
        iris::workstation::guest_resets() as u32
    }

    fn status(&self) -> Facts {
        let mut phase = self.phase.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*phase, Phase::Running) {
            let fault = self
                .machine(|m| m.fatal_fault().map(|f| f.to_string()))
                .ok()
                .flatten();
            if let Some(fault) = fault {
                self.end(&mut phase, Some(1), Some(fault));
            } else if iris::workstation::guest_power_offs() > self.power_offs_at_start {
                // Counted after iris stopped the machine and flushed its disks.
                // A CPU stopped for a monitor command or a reset is no exit.
                self.end(&mut phase, Some(0), None);
            }
        }
        if matches!(*phase, Phase::Running | Phase::Paused { problem: None })
            && self.disk_write_fault.as_ref().is_some_and(|fault| {
                fault.pause_pending(host_disk_full_errors(), || {
                    self.cpu.stop();
                    !self.cpu.is_running()
                })
            })
        {
            *phase = Phase::Paused {
                problem: Some(RunProblem::DiskWriteNoSpace),
            };
            (self.wake)(MachineId(0));
        }
        let state = match &*phase {
            Phase::Prelaunch => RunState::Prelaunch,
            Phase::Running => RunState::Running,
            Phase::Paused { .. } => RunState::Paused,
            Phase::Exited { code, last_error } => RunState::Exited {
                code: *code,
                signal: None,
                last_error: last_error.clone(),
            },
        };
        Facts {
            state,
            pid: Some(std::process::id()),
        }
    }

    fn run_problem(&self) -> Option<RunProblem> {
        match &*self.phase.lock().unwrap_or_else(|e| e.into_inner()) {
            Phase::Paused { problem } => *problem,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use origami_machine::model::Machine;

    /// The configuration of `file`, checked by iris itself.
    fn accepted(
        build: &origami_machine::Build,
        file: &origami_machine::MachineFile,
    ) -> iris::config::MachineConfig {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("d.raw"), [0u8; 512]).unwrap();
        let dir = MachineDir::new(root.path());
        std::fs::create_dir(dir.logs()).unwrap();
        let rendered = config::for_runner(build, file, &dir, &Default::default()).unwrap();
        configured(&rendered).unwrap_or_else(|e| panic!("{e}\n{}", rendered.text))
    }

    /// `build` with the graphics board it comes with.
    fn usual(build: &origami_machine::Build, memory: Option<u32>) -> Machine {
        let pipes = origami_machine::graphics::select(build, &Default::default());
        Machine::from_build(build, memory, None, pipes.unwrap(), Default::default())
    }

    #[test]
    fn iris_gives_the_guest_the_machines_subnet() {
        let machines = describe::description(&Iris::built_in());
        let build = &machines.builds[0];
        let mut file = usual(build, None).to_file();
        let client = |file: &origami_machine::MachineFile| {
            let subnet = accepted(build, file).network().nat_subnet;
            subnet.unwrap_or_default().client_ip.to_string()
        };
        assert_eq!(client(&file), "10.98.0.2");
        file.network.subnet = Some("172.20.5.0/24".into());
        assert_eq!(client(&file), "172.20.5.2");
    }

    #[test]
    fn iris_accepts_every_machine_the_description_offers() {
        let machines = describe::description(&Iris::built_in());
        for build in &machines.builds {
            let slots = build.graphics.as_ref();
            let families = slots.into_iter().flat_map(|g| &g.slots[0].families);
            let boards: Vec<_> = families
                .flat_map(|f| f.products.iter().map(|p| p.product.as_str()))
                .collect();
            let default = [None];
            let boards = boards.into_iter().map(Some).chain(default);
            let machine = |product, memory| {
                let request = origami_machine::graphics::Request {
                    product,
                    ..Default::default()
                };
                let pipes = origami_machine::graphics::select(build, &request);
                let mut file =
                    Machine::from_build(build, memory, None, pipes.unwrap(), Default::default())
                        .to_file();
                for (bus, scsi) in build.scsi_buses.iter().enumerate() {
                    let target = *scsi.targets.last().unwrap();
                    file.drive.push(origami_machine::Drive {
                        name: format!("disk{bus}"),
                        kind: "disk".into(),
                        bus: bus as u32,
                        target,
                        image: "d.raw".into(),
                        read_only: false,
                        overlay: false,
                        vendor: None,
                        product: None,
                        serial: None,
                        vendor_specific: None,
                        ready_login: None,
                    });
                }
                accepted(build, &file)
            };
            for board in boards {
                machine(board, None);
            }
            for &mib in &build.memory.accepted {
                let config = machine(None, Some(mib));
                assert_eq!(config.banks.iter().sum::<u32>(), mib, "{}", build.id);
                assert_eq!(config.total_cpus() as u32, build.cpus, "{}", build.id);
                let part = config.cpu();
                assert_eq!(
                    u64::from(part.mhz) * 1_000_000,
                    build.processor.clock_hz,
                    "{}",
                    build.id
                );
                assert_eq!(part.l2_kb / 1024, build.processor.cache_mib, "{}", build.id);
            }
        }
    }

    #[test]
    fn a_new_store_gets_the_contents_iris_starts_it_with() {
        let machines = describe::description(&Iris::built_in());
        for (id, store) in [
            ("o2.1", "node0-flash"),
            ("origin200.1", "module0-nvram"),
            ("onyx2-deskside.1-1", "module0-nvram"),
        ] {
            let build = machines.configuration(&id.parse().unwrap()).unwrap();
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir(dir.path().join("state")).unwrap();
            for item in &build.stores {
                let path = origami_machine::stores::state_path(dir.path(), item);
                std::fs::write(path, vec![0u8; item.size as usize]).unwrap();
            }
            fill_blank_stores(dir.path(), &build).unwrap();
            let path = dir.path().join(format!("state/{store}.raw"));
            let filled = std::fs::read(&path).unwrap();
            assert!(filled.iter().any(|&b| b != 0), "{id}");
            let size = build.stores.iter().find(|s| s.name == store).unwrap().size;
            assert_eq!(filled.len() as u64, size, "{id}");
            // The guest's own contents stay.
            std::fs::write(&path, vec![7u8; size as usize]).unwrap();
            fill_blank_stores(dir.path(), &build).unwrap();
            assert_eq!(std::fs::read(&path).unwrap()[0], 7);
        }
    }

    #[test]
    fn a_full_host_disk_pauses_the_guest_once_for_each_error() {
        let fault = DiskWriteFault(AtomicU64::new(3));
        assert!(!fault.pause_pending(3, || panic!("an old error paused the machine")));
        assert!(!fault.pause_pending(4, || false));
        assert!(fault.pause_pending(4, || true));
        assert!(!fault.pause_pending(4, || panic!("a handled error paused the machine twice")));

        assert!(!fault.resume_after_fault(5, || false));
        assert!(fault.pause_pending(5, || true));
        assert!(fault.resume_after_fault(6, || true));
        assert!(!fault.pause_pending(6, || panic!("the error was already handled")));
        assert!(fault.pause_pending(7, || true));
    }

    /// An Indy in `root`, not yet written to its folder.
    #[cfg(unix)]
    fn indy(root: &Path) -> (MachineDir, origami_machine::MachineFile) {
        let machines = describe::description(&Iris::built_in());
        let build = &machines.builds[0];
        let mut machine = usual(build, Some(256));
        machine.engine.id = ENGINE.into();
        let dir = MachineDir::new(root.join("indy"));
        for part in [dir.path().to_path_buf(), dir.drives(), dir.logs()] {
            std::fs::create_dir_all(part).unwrap();
        }
        let prom = root.join("prom.bin");
        std::fs::write(&prom, [0u8; 16]).unwrap();
        let firmware = origami_machine::stores::FirmwareSet {
            boot_prom: prom,
            io_prom: None,
        };
        origami_engine::Engine::prepare_stores(
            &crate::IrisEngine::new("origami"),
            build,
            &firmware,
            &dir.state(),
        )
        .unwrap();
        (dir, machine.to_file())
    }

    /// Why the runner does not start the machine in `dir`.
    #[cfg(unix)]
    fn refused(
        dir: &MachineDir,
        file: Option<&Path>,
        planned: bool,
        sockets: origami_engine::Sockets,
    ) -> String {
        let options = crate::ServeOptions {
            foreground: false,
            hold: false,
            display: false,
            no_audio: true,
            ephemeral: false,
            ephemeral_dir: None,
            planned,
            runner: origami_engine::RunnerOptions {
                sockets,
                ..Default::default()
            },
        };
        let result = serve_with_options(dir.path(), file, "cli", options);
        assert!(!dir.path().join("state/runner.pid").exists());
        result.expect_err("the start fails").to_string()
    }

    /// A start that a stop has asked to give up does not build the machine, and
    /// the runner's name is gone once it returns.
    #[test]
    #[cfg(unix)]
    fn a_runner_that_finds_a_cancel_gives_up_before_building_the_machine() {
        let root = tempfile::tempdir().unwrap();
        let (dir, mut machine) = indy(root.path());
        origami_machine::write_machine(dir.path(), &machine).unwrap();
        std::fs::write(dir.path().join("state/start-cancelled"), "").unwrap();
        let start = |file: Option<&Path>, planned| refused(&dir, file, planned, Default::default());
        let error = start(None, false);
        assert!(error.contains("cancelled"), "{error}");

        // One planned from a machine.toml that has changed since stops earlier.
        let planned = root.path().join("planned.toml");
        let texts = Texts::of(&machine).unwrap();
        std::fs::write(&planned, toml::to_string(&texts).unwrap()).unwrap();
        assert!(start(Some(&planned), true).contains("cancelled"));
        machine.machine.rtc = Some("2026-01-01T00:00:00".into());
        origami_machine::write_machine(dir.path(), &machine).unwrap();
        let error = start(Some(&planned), true);
        assert!(error.contains("changed while it was starting"), "{error}");
        assert!(start(Some(&planned), false).contains("cancelled"));
    }

    #[test]
    #[cfg(unix)]
    fn a_diff_beside_a_chd_is_refused_before_iris_opens_the_disk() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("base.chd");
        let mut header = [0; 64];
        header[..8].copy_from_slice(b"MComprHD");
        header[15] = 5;
        header[62] = 2;
        std::fs::write(&base, header).unwrap();
        std::fs::write(root.path().join("base.chd.diff.chd"), b"writes").unwrap();
        let drive = origami_machine::Drive {
            name: "disk1".into(),
            kind: "disk".into(),
            bus: 0,
            target: 1,
            image: base.display().to_string(),
            read_only: false,
            overlay: true,
            vendor: None,
            product: None,
            serial: None,
            vendor_specific: None,
            ready_login: None,
        };
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let sockets = origami_engine::Sockets::PrivateDir(root.path().into());
        let (dir, mut machine) = indy(root.path());
        machine.drive.push(drive);
        origami_machine::write_machine(dir.path(), &machine).unwrap();
        let error = refused(&dir, None, false, sockets);
        assert!(error.contains("base.chd.diff.chd"), "{error}");
        assert!(error.contains("holds changes made directly to"), "{error}");
    }

    #[test]
    fn the_generated_configuration_is_one_iris_accepts() {
        let machines = describe::description(&Iris::built_in());
        let build = &machines.builds[0];
        let mut machine = usual(build, Some(256));
        machine.engine.id = ENGINE.into();
        let cfg = accepted(build, &machine.to_file());
        assert_eq!(cfg.banks[..2], [128, 128]);
    }

    #[test]
    fn our_checksum_is_the_one_iris_writes() {
        let mut block = [0u8; 256];
        block[250..].copy_from_slice(&[8, 0, 0x69, 1, 2, 3]);
        iris::dev::sgi_nvram::write_defaults(&mut block, iris::dev::sgi_nvram::REV_IP22);
        // Same settings but the console, which ours puts on the graphics head.
        block[2] = b'g';
        block[0] = iris::dev::sgi_nvram::checksum(&block);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nvram.raw");
        std::fs::write(&path, vec![0u8; crate::nvram::SIZE as usize]).unwrap();
        crate::nvram::seed(&path, crate::nvram::Kind::Indy, [8, 0, 0x69, 1, 2, 3], b'g').unwrap();
        assert_eq!(std::fs::read(&path).unwrap()[64..64 + 256], block);
    }
}
