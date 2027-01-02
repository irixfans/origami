//! The entry point: a [`Core`] owns the engines it was given, the event
//! dispatcher and the machines opened through it.

#[cfg(any(target_os = "linux", target_os = "android"))]
mod archive_import;

use super::android_machines::{self, AndroidHostMemory};
use super::commands::{self, Command};
use super::disks::DiskImageCheck;
use super::error::{CoreError, CoreResult, ErrorKind};
use super::event::{Dispatcher, EventKind, Observer, Slot};
use super::machine::{ExitReason, Machine, MachineState, Shared};
use super::operation::{self, Operation};
use crate::Report;
use origami_engine::{Capabilities, Description, Engine};
use origami_machine::dir::MachineDir;
use origami_machine::{model, vocabulary};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Config {
    /// Where the machine library lives: every child directory holding a
    /// `machine.toml` is a machine.
    pub root: PathBuf,
    /// Download cache root, or the desktop default when absent.
    pub cache_dir: Option<PathBuf>,
    /// What this host offers and how it behaves.
    pub profile: super::HostProfile,
    /// How much console output a machine keeps for late readers.
    pub console_ring_bytes: usize,
    /// How long a clean stop may make no progress before its operation fails.
    /// The machine is not killed; Force Quit ends it.
    pub stop_patience: Duration,
    /// The same once a CHD disk is being saved, which can pause for longer.
    pub save_patience: Duration,
    pub stage_timing: super::surface::StageTiming,
    /// The install media server's program. Without it the install calls
    /// that run it fail.
    pub instigator: Option<PathBuf>,
    /// Moves a folder to the platform's trash; tests swap in a recorder.
    pub trash: fn(&Path) -> Result<(), String>,
}

/// Delete a library entry outright, for a host that has no trash.
pub(super) fn android_delete(path: &Path) -> Result<(), String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if metadata.file_type().is_symlink() {
        std::fs::remove_file(path)
    } else if metadata.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        return Err("The machine entry is not a directory.".into());
    }
    .map_err(|e| e.to_string())
}

#[cfg(not(target_os = "android"))]
#[cfg_attr(feature = "selftest", allow(dead_code))]
fn system_trash(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|e| e.to_string())
}

// The trash crate is not built for Android.
#[cfg(target_os = "android")]
#[cfg_attr(feature = "selftest", allow(dead_code))]
fn system_trash(path: &Path) -> Result<(), String> {
    android_delete(path)
}

/// With the `selftest` feature, "trashing" deletes the folder and records it,
/// so an app's self-test never reaches the host's real trash.
#[cfg(feature = "selftest")]
static TRASHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[cfg(feature = "selftest")]
fn selftest_trash(path: &Path) -> Result<(), String> {
    TRASHED
        .lock()
        .unwrap()
        .push(path.to_string_lossy().into_owned());
    std::fs::remove_dir_all(path).map_err(|e| e.to_string())
}

/// The library entries removed so far under the `selftest` feature, in order.
#[cfg(feature = "selftest")]
pub fn selftest_trashed() -> Vec<String> {
    TRASHED.lock().unwrap().clone()
}

impl Config {
    /// A config for a host of this profile and layout.
    pub fn for_host(profile: super::HostProfile, layout: &super::HostLayout) -> Self {
        let mut config = Self::with_profile(&layout.library_root, profile);
        config.cache_dir = layout.installed.as_ref().map(|i| i.media_cache.clone());
        config
    }

    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self::with_profile(root, super::HostProfile::host())
    }

    fn with_profile(root: impl Into<PathBuf>, profile: super::HostProfile) -> Self {
        // A self-test build waits less for a picture, so its checks stay short.
        #[cfg(feature = "selftest")]
        let (settle, no_picture_after) = (
            Duration::from_millis(400),
            profile.no_picture_after.map(|_| Duration::from_secs(20)),
        );
        #[cfg(not(feature = "selftest"))]
        let (settle, no_picture_after) = (
            super::surface::StageTiming::default().settle,
            profile.no_picture_after,
        );
        let stage_timing = super::surface::StageTiming {
            settle,
            no_picture_after,
            ..Default::default()
        };
        #[cfg(feature = "selftest")]
        let host_trash: fn(&Path) -> Result<(), String> = selftest_trash;
        #[cfg(not(feature = "selftest"))]
        let host_trash: fn(&Path) -> Result<(), String> = system_trash;
        Self {
            root: root.into(),
            cache_dir: None,
            profile,
            console_ring_bytes: 1 << 20,
            stop_patience: Duration::from_secs(30),
            save_patience: Duration::from_secs(180),
            stage_timing,
            instigator: None,
            trash: if profile.guarded_removal {
                android_delete
            } else {
                host_trash
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EngineSummary {
    pub id: String,
    /// What a person calls the engine, such as `QEMU`.
    pub name: String,
    pub version: Option<String>,
    pub capabilities: Capabilities,
}

/// A machine an engine offers to create, with nothing engine-specific.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferingSummary {
    pub id: String,
    /// What the New Machine picker shows, such as `Fuel, 1 CPU`.
    pub label: String,
    pub engine: String,
    pub product: String,
    /// The product's SGI name, such as `Origin 200`.
    pub product_label: String,
    pub family: String,
    pub search_terms: String,
    /// Such as `R12000 270 MHz, 4 MB cache`.
    pub processor: String,
    /// Whether a machine made with the defaults has a graphics head, as
    /// against a serial console only.
    pub has_display: bool,
    /// Whether the machine runs IRIX, so Install IRIX applies.
    pub runs_irix: bool,
    /// What New Machine says under a machine with no screen.
    pub screen_note: Option<String>,
    pub nodes: u32,
    pub cpus: u32,
    pub memory_default_mib: u32,
    pub memory_accepted_mib: Vec<u32>,
    /// Where the firmware comes from on this host.
    pub firmware: FirmwareSource,
    /// Each accepted memory size and whether this host can run it now.
    pub memory_choices: Vec<MemoryChoice>,
}

/// Where a new machine's firmware comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirmwareSource {
    /// The engine carries it.
    Bundled,
    /// The core fetches and verifies it when the machine is made.
    Downloaded,
    /// The person picks the files.
    UserSupplied,
}

/// One memory size a configuration accepts, with the host's answer for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryChoice {
    pub mib: u32,
    pub allowed: bool,
    /// Why it is not allowed, in the core's words.
    pub problem: Option<String>,
    /// Advisory warning when needed memory exceeds free host RAM.
    pub warning: Option<String>,
}

/// Whether this host can run `nodes` nodes of `mib` MiB beside what already runs,
/// in the core's words when it cannot. A host with no memory rules allows any.
pub(super) fn memory_choice(
    memory: &super::android_reservations::Reservations,
    engine: &str,
    nodes: u32,
    mib: u32,
) -> MemoryChoice {
    let check = memory.check(None, engine, nodes, mib);
    MemoryChoice {
        mib,
        allowed: check.allowed,
        problem: check.problem,
        warning: check.warning,
    }
}

fn firmware_source(
    profile: &super::HostProfile,
    engine: &str,
    build: &origami_machine::Build,
) -> FirmwareSource {
    if profile.user_firmware_engines.contains(&engine) {
        FirmwareSource::UserSupplied
    } else if engine == "iris" {
        FirmwareSource::Bundled
    } else if !crate::create::undownloadable(&build.firmware).is_empty() {
        FirmwareSource::UserSupplied
    } else {
        FirmwareSource::Downloaded
    }
}

/// The Altix models New Machine manages: the CPUs of the one size it offers, and the firmware.
pub(super) fn altix_model(product: &str) -> Option<(u32, &'static str)> {
    match product {
        "altix330" | "altix350" => Some((1, "snprom")),
        "altix4700" | "altix450" => Some((2, "snprom-shub2")),
        "altix3000" => Some((4, "snprom")),
        "altix3700bx2" => Some((8, "snprom")),
        // Built from the same SN2 parts, so managed the same way.
        "prism" => Some((4, "snprom")),
        _ => None,
    }
}

/// Whether `product` is an Altix New Machine manages.
pub fn is_managed_altix(product: &str) -> bool {
    altix_model(product).is_some()
}

fn managed_altix(engine: &str, build: &origami_machine::Build, firmware: FirmwareSource) -> bool {
    engine == "qemu"
        && build.target == "ia64"
        && altix_model(&build.product).is_some()
        // The 450 also comes with more blades; New Machine builds one.
        && (build.product != "altix450" || build.nodes == 1)
        && (build.product != "altix350" || android_machines::altix350_gui_configuration(build))
        && firmware == FirmwareSource::Downloaded
        && build.firmware.iter().any(|image| {
            image.name == "boot-prom"
                && altix_model(&build.product).is_some_and(|(_, kind)| image.kind == kind)
                && image.required
        })
}

pub(super) fn catalogue_firmware(
    profile: &super::HostProfile,
    engine: &str,
    build: &origami_machine::Build,
) -> Option<FirmwareSource> {
    let vocabulary = vocabulary::get();
    let processor = vocabulary.processor_id(&build.processor.id, &build.product);
    if (build.target != "ia64" && vocabulary.unlisted(&build.product))
        || vocabulary.processor(processor).is_some_and(|p| p.unlisted)
        || altix_model(&build.product).is_some_and(|(cpus, _)| build.cpus != cpus)
        || (vocabulary.runs_windows(&build.product) && build.cpus != 1)
    {
        return None;
    }
    let firmware = firmware_source(profile, engine, build);
    (build.target != "ia64" || managed_altix(engine, build, firmware)).then_some(firmware)
}

/// One entry of the machine library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineSummary {
    /// Pass to [`Core::open_machine`].
    pub key: String,
    pub name: String,
    pub product: String,
    /// The product's SGI name, such as "Origin 200", for showing to people.
    pub product_label: String,
    /// The tiles under the machine's name: memory, nodes where several, model.
    pub cards: Vec<super::SummaryCard>,
    /// Whether the machine has a graphics head, from its file.
    pub has_display: bool,
    /// Whether the machine runs IRIX, so Install IRIX applies.
    pub runs_irix: bool,
    pub nodes: u32,
    pub memory_per_node_mib: u32,
    /// Known only for a machine opened through this core.
    pub state: MachineState,
    /// Why the machine file cannot be used, when it cannot.
    pub problem: Option<String>,
    /// Made by an older Origami: [`Core::upgrade_machine`] first, then it opens.
    pub needs_upgrade: bool,
    /// Shown before upgrading when older Origami releases cannot open the result.
    pub upgrade_warning: Option<String>,
    /// What the system disk holds, such as `IRIX 6.5.30`, once read. A first
    /// listing starts the read and a library event follows it.
    pub system_disk: Option<String>,
    /// Why an idle machine cannot start, where the host holds machines to rules;
    /// none when it can.
    pub start_problem: Option<super::StartProblem>,
    /// The machine's network mode, none where its file cannot be read.
    pub network_mode: Option<crate::NetworkMode>,
    /// Whether a click captures the mouse until the person chooses otherwise.
    pub capture_first: bool,
    /// Keep the person's own pointer in view over the picture, and offer neither
    /// capture nor a trackpad; [`own_pointer_note`](super::own_pointer_note) says why.
    pub own_pointer: bool,
}

/// What [`Core::remove_machine`] left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    /// The library entry that was moved: what a toast names.
    pub name: String,
    /// Disk images the machine used in place, outside its folder.
    pub disk_left: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CreateRequest {
    /// The directory name under the library root.
    pub name: String,
    /// An [`OfferingSummary::id`].
    pub offering: String,
    /// An [`EngineSummary::id`] that lists the configuration; without it the
    /// first engine that does.
    pub engine: Option<String>,
    pub memory_per_node_mib: Option<u32>,
    /// A graphics product, or `none`; without it the topology's default pipe.
    pub graphics: Option<String>,
    pub boot_prom: Option<PathBuf>,
    pub io_prom: Option<PathBuf>,
    pub system_disk: Option<SystemDisk>,
    /// The Windows on the image, when the person was asked.
    pub windows: Option<crate::WindowsRelease>,
    /// The machine's ID as typed, 1 to 2999; empty or none takes the lowest free one.
    pub emu_id: Option<String>,
    /// The Ethernet address; without it the one the ID makes.
    pub mac: Option<String>,
}

/// The system disk a new machine starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemDisk {
    /// A new empty disk of this many GB.
    Empty { gb: u32 },
    /// A disk image the user has: used where it is, or copied into the
    /// machine's folder first. `overlay` keeps a CHD's changes apart.
    Image {
        file: PathBuf,
        copy: bool,
        overlay: bool,
    },
    /// A ready-made disk, by `ReadyDisk::name`: downloaded and checked first
    /// when it is not cached, then copied into the machine's folder with its
    /// changes kept apart. The cached file is never written.
    Ready { name: String },
}

fn altix_accepts_system_disk(disk: Option<&SystemDisk>, copy_required: bool) -> bool {
    match disk {
        Some(SystemDisk::Ready { .. }) => true,
        Some(SystemDisk::Image { copy, .. }) => *copy || !copy_required,
        Some(SystemDisk::Empty { .. }) => false,
        None => true,
    }
}

fn system_disk_request(
    product: &str,
    file: &Path,
    overlay: bool,
    windows: Option<crate::WindowsRelease>,
) -> crate::DriveRequest {
    let target = vocabulary::get().system_target(product);
    let at = crate::ScsiAddress { bus: 0, target };
    crate::DriveRequest {
        overlay: overlay && origami_machine::is_chd(file),
        windows,
        ..crate::DriveRequest::new(file, crate::DriveKind::Disk, at)
    }
}

/// The preset `build` is the only one of, or none: with several presets
/// on one configuration (Octane2 IMPACT and VPro) the description's defaults apply.
fn preset_of(machines: &origami_machine::Description, offering: &origami_machine::Build) -> String {
    let mut found = origami_machine::profiles::presets(machines)
        .into_iter()
        .filter(|(_, o)| o.id == offering.id);
    match (found.next(), found.next()) {
        (Some((name, _)), None) => name,
        _ => String::new(),
    }
}

pub(crate) struct CoreInner {
    #[cfg(test)]
    pub(super) open_test_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    #[cfg(test)]
    pub(super) remove_test_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pub(super) config: Config,
    /// The live library root; `config.root` is only where it started.
    root: RwLock<PathBuf>,
    pub(super) engines: Vec<Arc<dyn Engine>>,
    /// What Instigator said its version is; a failed ask is made again.
    pub(super) instigator_version: Mutex<Option<String>>,
    descriptions: Mutex<Vec<Option<Arc<Description>>>>,
    dispatcher: Dispatcher,
    pub(super) slot: Arc<Slot>,
    pub(super) machines: Mutex<HashMap<PathBuf, Machine>>,
    pub(super) machine_epoch: AtomicU64,
    next_operation: Arc<AtomicU64>,
    pub(super) android_memory: super::android_reservations::Reservations,
    /// Install operations, which own child processes and the console lease.
    installs: Mutex<Vec<Operation>>,
    /// Machines an automated install halted: an Instigator before 0.6.0 then
    /// exits 1 when the guest's network goes away, which is not an error.
    halted: Arc<Mutex<std::collections::HashSet<String>>>,
}

impl Drop for CoreInner {
    fn drop(&mut self) {
        let installs = std::mem::take(&mut *self.installs.lock().unwrap());
        for install in &installs {
            install.cancel();
        }
        for install in &installs {
            install.wait(Some(std::time::Duration::from_secs(10)));
        }
    }
}

/// Clones share one core.
#[derive(Clone)]
pub struct Core {
    pub(super) inner: Arc<CoreInner>,
}

impl Core {
    /// A core over `engines`, in order of preference. `observer` hears events
    /// on a thread the core owns.
    pub fn new(
        config: Config,
        engines: Vec<Arc<dyn Engine>>,
        observer: Option<Arc<dyn Observer>>,
    ) -> CoreResult<Core> {
        if engines.is_empty() {
            return Err(CoreError::new(
                ErrorKind::Invalid,
                "a core needs at least one engine",
            ));
        }
        recover_creation_stages(&config.root);
        let dispatcher = Dispatcher::new(observer);
        let slot = dispatcher.slot(None);
        Ok(Core {
            inner: Arc::new(CoreInner {
                root: RwLock::new(config.root.clone()),
                android_memory: super::android_reservations::Reservations::new(
                    config.profile.memory_admission,
                ),
                config,
                descriptions: Mutex::new(vec![None; engines.len()]),
                engines,
                instigator_version: Mutex::new(None),
                dispatcher,
                slot,
                #[cfg(test)]
                open_test_hook: Mutex::new(None),
                #[cfg(test)]
                remove_test_hook: Mutex::new(None),
                machines: Mutex::default(),
                machine_epoch: AtomicU64::new(0),
                next_operation: Arc::new(AtomicU64::new(1)),
                installs: Mutex::default(),
                halted: Arc::default(),
            }),
        })
    }

    /// Stop delivering events and wait for a callback in flight to return, so
    /// do not call it while holding a lock the observer takes. Machines keep
    /// running; calls still work.
    pub fn shutdown(&self) {
        self.inner.dispatcher.shutdown();
    }

    /// The machines whose disks are being copied for a move, which quitting would cut short.
    pub fn copying(&self) -> Vec<String> {
        let copies = self.copies().into_iter();
        copies.map(|(machine, _)| machine.name().into()).collect()
    }

    /// The names of the machines whose disks a power off or Shut down is saving. One
    /// stopped from inside the guest, or by another program, is not seen.
    pub fn saving(&self) -> Vec<String> {
        let machines = self.inner.machines.lock().unwrap();
        let saving = machines.values().filter(|machine| machine.saving());
        let mut names: Vec<String> = saving.map(|machine| machine.name().into()).collect();
        names.sort();
        names
    }

    /// Cancel those copies and wait until each has cleaned up. Not for a UI thread.
    pub fn stop_copying(&self) {
        for (_, copy) in self.copies() {
            copy.cancel();
            copy.wait(None);
        }
    }

    fn copies(&self) -> Vec<(Machine, Operation)> {
        let machines = self.inner.machines.lock().unwrap();
        let copy = |machine: &Machine| Some((machine.clone(), machine.copying()?));
        machines.values().filter_map(copy).collect()
    }

    pub fn root(&self) -> PathBuf {
        self.inner.root()
    }

    /// Point the library at another folder and tell the observer it changed.
    /// Open and running machines are untouched: they keep their own paths.
    pub fn set_root(&self, root: impl Into<PathBuf>) {
        *self.inner.root.write().unwrap() = root.into();
        self.inner.slot.raise(&[EventKind::Library]);
    }

    /// An advisory check for the New Machine name field. Create checks the
    /// name again before reserving and publishing the machine directory.
    pub fn machine_name_problem(&self, name: &str) -> Option<String> {
        machine_name_problem_at(&self.inner.root(), name, cfg!(windows))
    }

    /// Update the latest memory facts supplied by Android's ActivityManager.
    pub fn set_android_memory_info(&self, memory: AndroidHostMemory) {
        self.inner.android_memory.set_memory(memory);
    }

    /// Override host memory facts in tests without probing the host OS.
    pub fn set_host_memory(&self, memory: super::HostMemory) {
        self.inner.android_memory.set_memory(memory);
    }

    /// Check `key`'s configured guest memory against this host's RAM.
    pub fn memory_check(&self, key: &str) -> CoreResult<super::MemoryCheck> {
        Ok(self.open_machine(key)?.memory_check())
    }

    /// Low-memory confirmation alert before starting `key` on desktop, if any.
    pub fn start_memory_alert(&self, key: &str) -> CoreResult<Option<super::AlertKind>> {
        Ok(self.open_machine(key)?.start_memory_alert())
    }

    pub fn engines(&self) -> Vec<EngineSummary> {
        self.inner
            .engines
            .iter()
            .map(|engine| {
                let info = engine.info();
                EngineSummary {
                    name: super::engine_name(&info.id),
                    id: info.id,
                    version: info.version,
                    capabilities: info.capabilities,
                }
            })
            .collect()
    }

    /// The machine ID and Ethernet address a new machine of `build` would
    /// get with the choices so far (`emu_id` as typed), and why they cannot be
    /// used. Reads the library folder; off the UI thread.
    pub fn preview_new_identity(
        &self,
        offering: &str,
        engine: Option<&str>,
        emu_id: &str,
        mac: Option<&str>,
    ) -> CoreResult<super::IdentityPreview> {
        let (index, offer) = self.inner.find_offering(offering, engine)?;
        let machines = self.inner.describe(index)?;
        // Machines are compared by the folder they sit in, so any new name will do.
        let dir = self.inner.root().join(".new-machine");
        Ok(super::network::preview(
            &machines, &dir, &offer, emu_id, mac,
        ))
    }

    /// What can be created: the engines' configurations, neutral fields only.
    /// The first call may start an engine's program.
    pub fn catalogue(&self) -> CoreResult<Vec<OfferingSummary>> {
        let mut out = Vec::new();
        for index in 0..self.inner.engines.len() {
            let engine = self.inner.engines[index].as_ref();
            let id = engine.info().id;
            let android = self.inner.android_memory.enforces(&id);
            let machines = self.inner.describe(index)?;
            for o in &machines.builds {
                let Some(firmware) = catalogue_firmware(&self.inner.config.profile, &id, o) else {
                    continue;
                };
                // An engine with no graphics records says so in its own data.
                let declared = o.engine.get(&id).and_then(|data| data["display"].as_bool());
                // One configuration the description cannot describe must not hide the rest.
                let has_display = match declared.map_or_else(
                    || origami_machine::profiles::has_default_display(&preset_of(&machines, o), o),
                    Ok,
                ) {
                    Ok(shown) => shown && !vocabulary::get().screen_not_yet(&o.product),
                    Err(error) => {
                        eprintln!("origami: skipping offering {}: {error}", o.id);
                        continue;
                    }
                };
                let name = vocabulary::get();
                let processor = name.processor_id(&o.processor.id, &o.product);
                let board = name.system_board(&o.product, processor).unwrap_or("");
                let graphics = o
                    .graphics
                    .iter()
                    .flat_map(|g| &g.slots)
                    .flat_map(|slot| &slot.families)
                    .flat_map(|family| &family.products)
                    .map(|product| product.product.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let problem = android
                    .then(|| android_machines::launch_problem(engine, o))
                    .flatten();
                let memory_choices: Vec<_> = o
                    .memory
                    .accepted
                    .iter()
                    .map(|&mib| {
                        if let Some(problem) = &problem {
                            MemoryChoice {
                                mib,
                                allowed: false,
                                problem: Some(problem.clone()),
                                warning: None,
                            }
                        } else {
                            self.memory_choice(&id, o.nodes, mib)
                        }
                    })
                    .collect();
                let preferred = origami_machine::profiles::default_memory(o);
                let memory_default_mib = if android {
                    memory_choices
                        .iter()
                        .filter(|choice| choice.allowed && choice.mib <= preferred)
                        .map(|choice| choice.mib)
                        .max()
                        .unwrap_or(preferred)
                } else {
                    preferred
                };
                let runs_irix = vocabulary::get().runs_irix(&o.product);
                let processor = origami_machine::listing::processor_label(o);
                out.push(OfferingSummary {
                    id: o.id.to_string(),
                    label: origami_machine::listing::build_label(o),
                    engine: id.clone(),
                    product: o.product.clone(),
                    product_label: name.product_label(&o.product).into(),
                    family: super::new_machine::machine_family(&o.product).into(),
                    search_terms: format!(
                        "{} {processor} {} {} {} {} {}",
                        o.product, o.processor, board, o.target, graphics, o.id
                    ),
                    processor,
                    has_display,
                    runs_irix,
                    screen_note: super::new_machine::screen_note(
                        has_display,
                        runs_irix,
                        vocabulary::get().screen_not_yet(&o.product),
                    ),
                    nodes: o.nodes,
                    cpus: o.cpus,
                    memory_default_mib,
                    memory_accepted_mib: o.memory.accepted.clone(),
                    firmware,
                    memory_choices,
                });
            }
        }
        Ok(out)
    }

    fn memory_choice(&self, engine: &str, nodes: u32, mib: u32) -> MemoryChoice {
        memory_choice(&self.inner.android_memory, engine, nodes, mib)
    }

    /// The machines under the library root, by name. A machine whose file
    /// cannot be read is listed with a `problem`.
    pub fn list_machines(&self) -> CoreResult<Vec<MachineSummary>> {
        let entries = match std::fs::read_dir(self.inner.root()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(error) => return Err(error.into()),
        };
        let mut out = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if is_creation_stage(&path) {
                continue;
            }
            if !path.join("machine.toml").is_file() {
                continue;
            }
            let name = entry_name(&path);
            let key = dunce::canonicalize(&path).unwrap_or_else(|_| path.clone());
            let state = self.inner.machines.lock().unwrap().get(&key).map_or(
                MachineState::NotRunning,
                |m| {
                    let view = m.view();
                    // A guest that powered off or was stopped by us is simply stopped.
                    match (view.state, view.exit_reason) {
                        (
                            MachineState::Exited,
                            Some(ExitReason::GuestPoweredOff | ExitReason::HostStopped),
                        ) => MachineState::NotRunning,
                        (state, _) => state,
                    }
                },
            );
            let state = if state == MachineState::NotRunning && left_running(&path) {
                MachineState::LeftRunning
            } else {
                state
            };
            let key = key.to_string_lossy().into_owned();
            let legacy = is_legacy(&path);
            out.push(match origami_machine::read_machine(&path) {
                Ok(file) => {
                    let product_label = vocabulary::get().product_label(&file.machine.product);
                    let product_label = product_label.to_string();
                    let nodes = file.machine.boards().count() as u32;
                    let memory_per_node_mib = file
                        .machine
                        .memory_per_node
                        .trim_end_matches("MiB")
                        .parse()
                        .unwrap_or(0);
                    let system_disk = self.system_disk_label(&path, &file, state);
                    let start_problem = self.listed_start_problem(&key, state);
                    let has_display = file.has_display();
                    let upgrade_warning = (legacy && origami_machine::migrate::is_one_way(&path))
                        .then(|| super::one_way_upgrade_warning().to_owned());
                    MachineSummary {
                        runs_irix: vocabulary::get().runs_irix(&file.machine.product),
                        capture_first: capture_first(&file),
                        own_pointer: own_pointer(&file),
                        key,
                        name,
                        cards: super::summary_cards(
                            &product_label,
                            nodes,
                            memory_per_node_mib,
                            system_disk.as_deref(),
                        ),
                        system_disk,
                        product_label,
                        product: file.machine.product,
                        has_display,
                        nodes,
                        memory_per_node_mib,
                        state,
                        problem: None,
                        needs_upgrade: legacy,
                        upgrade_warning,
                        network_mode: crate::NetworkMode::parse(&file.network.mode),
                        start_problem,
                    }
                }
                Err(error) => {
                    let error = CoreError::machine(error);
                    let needs_upgrade = error.kind == ErrorKind::NeedsUpgrade;
                    let upgrade_warning = (needs_upgrade
                        && origami_machine::migrate::is_one_way(&path))
                    .then(|| super::one_way_upgrade_warning().to_owned());
                    MachineSummary {
                        key,
                        name,
                        product: String::new(),
                        product_label: String::new(),
                        cards: Vec::new(),
                        has_display: false,
                        runs_irix: false,
                        nodes: 0,
                        memory_per_node_mib: 0,
                        state,
                        needs_upgrade,
                        upgrade_warning,
                        system_disk: None,
                        problem: Some(error.message),
                        start_problem: None,
                        network_mode: None,
                        capture_first: false,
                        own_pointer: false,
                    }
                }
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Why an idle machine cannot start, where the host holds machines to rules.
    fn listed_start_problem(&self, key: &str, state: MachineState) -> Option<super::StartProblem> {
        let profile = &self.inner.config.profile;
        let idle = matches!(state, MachineState::NotRunning | MachineState::Exited);
        if !idle || !(profile.memory_admission || profile.startable_modes.is_some()) {
            return None;
        }
        self.open_machine(key).ok()?.start_problem()
    }

    /// The label of the system disk if it is known. Otherwise a read of it
    /// starts, unless the machine runs, and a library event follows it.
    fn system_disk_label(
        &self,
        dir: &Path,
        file: &origami_machine::MachineFile,
        state: MachineState,
    ) -> Option<String> {
        let drive = system_drive(file)?;
        let image = origami_machine::resolve(dir, &drive.image);
        if let Some(label) = super::disks::cached_label(&image) {
            return super::disks::recognised(label);
        }
        let idle = matches!(state, MachineState::NotRunning | MachineState::Exited);
        // A running guest changes its disk, so keep the last label while it runs.
        if !idle {
            return super::disks::last_label(&image).and_then(super::disks::recognised);
        }
        if let Some(reading) = super::disks::begin_read(&image) {
            let slot = self.inner.slot.clone();
            std::thread::spawn(move || {
                // Only a stored label is news; a failed read would make the apps relist forever.
                if super::disks::label(&image).is_ok() {
                    slot.raise(&[EventKind::Library]);
                }
                drop(reading);
            });
        }
        None
    }

    /// The OS and release on a disk image, such as `IRIX 6.5.30`, or none when
    /// the disk is not recognised.
    pub fn disk_os(&self, path: &Path) -> CoreResult<Option<String>> {
        super::disks::label(path).map(super::disks::recognised)
    }

    /// The size the guest sees for the disk image at `path`: the virtual size
    /// of a qcow2 or CHD, else the file's.
    pub fn disk_size(&self, path: &Path) -> CoreResult<u64> {
        let bytes = super::disks::regular_size(path)?;
        Ok(super::disks::guest_size(path, bytes))
    }

    /// Whether `path` can be attached, and what a copy of it would need.
    /// `machine` is the one it is for; without it the library folder stands in.
    pub fn check_disk_image(
        &self,
        path: &Path,
        machine: Option<&str>,
    ) -> CoreResult<DiskImageCheck> {
        let mut bytes = super::disks::regular_size(path)?;
        let is_chd = origami_machine::is_chd(path);
        let diff = if is_chd {
            super::disks::diff_beside_if_present(path)?
        } else {
            None
        };
        let mut problem = is_chd
            .then(|| origami_machine::check_chd(path).err())
            .flatten()
            .or_else(|| crate::change::check_disk_name_matches_format(path).err())
            .map(|e| e.to_string());
        if let Some(diff) = &diff {
            bytes = bytes.saturating_add(super::disks::regular_size(diff)?);
            if problem.is_none() {
                if self.inner.config.profile.publish_after_copy {
                    problem = Some(super::disks::chd_diff_refusal(path));
                } else {
                    problem = origami_machine::check_chd(diff)
                        .err()
                        .map(|e| e.to_string());
                }
            }
        }
        let mine = machine.map(|key| self.resolve(key)).transpose()?;
        let mut room = mine.clone().unwrap_or_else(|| self.inner.root());
        while !room.exists() && room.pop() {}
        let target = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let used_by = std::fs::read_dir(self.inner.root())
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|dir| mine.as_deref() != dunce::canonicalize(dir).ok().as_deref())
            .find(|dir| {
                origami_machine::read_machine(dir).is_ok_and(|file| {
                    file.drive.iter().any(|d| {
                        dunce::canonicalize(origami_machine::resolve(dir, &d.image))
                            .is_ok_and(|image| image == target)
                    })
                })
            })
            .map(|dir| entry_name(&dir));
        let free_bytes = super::disks::free_space(&room);
        Ok(DiskImageCheck {
            bytes,
            is_chd,
            free_bytes,
            used_by,
            problem,
            windows: super::disks::WindowsOnDisk::of(disk_detect::arc_windows(path)),
        })
    }

    /// Make a machine in the library. Returns at once; the finished
    /// operation's `result_machine` is the new machine's key. The host
    /// profile decides whether images are copied in and whether the machine
    /// appears only once its media are in place.
    pub fn create_machine(&self, request: CreateRequest) -> CoreResult<Operation> {
        if self.inner.config.profile.media_copied_in
            && matches!(
                request.system_disk,
                Some(SystemDisk::Image { copy: false, .. })
            )
        {
            return Err(CoreError::new(
                ErrorKind::Invalid,
                "Choose a catalogue disk, an image to copy, or no system disk.",
            ));
        }
        self.create_machine_inner(request)
    }

    /// Validate imported media before creating a private Android machine.
    pub fn check_android_media(
        &self,
        disk: &Path,
        prom: &Path,
        offering: &str,
        engine: &str,
    ) -> CoreResult<()> {
        let (index, _) = self.inner.find_offering(offering, Some(engine))?;
        check_android_inputs(self.inner.engines[index].as_ref(), disk, Some(prom))
    }

    fn create_machine_inner(&self, request: CreateRequest) -> CoreResult<Operation> {
        let atomic = self.inner.config.profile.publish_after_copy;
        let inner = self.inner.clone();
        let name = request.name.clone();
        {
            let host_memory = inner.android_memory.memory();
            if inner.android_memory.active() {
                let (index, offering) =
                    inner.find_offering(&request.offering, request.engine.as_deref())?;
                let engine = inner.engines[index].as_ref();
                if inner.android_memory.enforces(&engine.info().id) {
                    if let Some(problem) = android_machines::launch_problem(engine, &offering) {
                        return Err(CoreError::new(ErrorKind::Unsupported, problem));
                    }
                    let memory_mib = request
                        .memory_per_node_mib
                        .unwrap_or_else(|| origami_machine::profiles::default_memory(&offering));
                    android_machines::require_memory(
                        host_memory,
                        &name,
                        offering.nodes,
                        memory_mib,
                    )?;
                }
            }
        }
        let root = inner.root();
        let taken = root.join(&name);
        if let Some(problem) = name_problem(&name, cfg!(windows)) {
            return Err(CoreError::new(ErrorKind::Invalid, problem)
                .with_detail("a machine name is one plain directory name"));
        }
        if taken.exists() {
            return Err(CoreError::new(
                ErrorKind::Invalid,
                format!("A machine named {name} already exists. Choose another name."),
            )
            .with_detail(taken.display().to_string()));
        }
        let emu_id = match request
            .emu_id
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            Some(text) => Some(
                text.parse::<u32>()
                    .ok()
                    .filter(|id| origami_machine::emu_id::check_range(*id).is_ok())
                    .ok_or_else(|| {
                        CoreError::new(ErrorKind::Invalid, super::network::not_an_id())
                    })?,
            ),
            None => None,
        };
        let slot = self.inner.slot.clone();
        // Read now: a switch made while this waits must not move the machine.
        let final_dir = root.join(&request.name);
        static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);
        let dir = if atomic {
            root.join(format!(
                ".origami-create-{}-{}",
                std::process::id(),
                NEXT_STAGE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ))
        } else {
            final_dir.clone()
        };
        Ok(self
            .inner
            .operation("Create machine", None, true, slot, move |control| {
                let (index, offering) =
                    inner.find_offering(&request.offering, request.engine.as_deref())?;
                let engine = inner.engines[index].clone();
                if offering.target == "ia64" {
                    let id = engine.info().id;
                    let firmware = firmware_source(&inner.config.profile, &id, &offering);
                    if !managed_altix(&id, &offering, firmware) {
                        return Err(CoreError::new(
                            ErrorKind::Unsupported,
                            "Creating this Itanium machine needs a supported Altix runtime and managed firmware.",
                        ));
                    }
                    if request.boot_prom.is_some() || request.io_prom.is_some() {
                        return Err(CoreError::new(
                            ErrorKind::Invalid,
                            "This Altix uses its managed firmware.",
                        ));
                    }
                    if !altix_accepts_system_disk(
                        request.system_disk.as_ref(),
                        inner.config.profile.media_copied_in,
                    ) {
                        return Err(CoreError::new(
                            ErrorKind::Invalid,
                            if inner.config.profile.media_copied_in {
                                "Choose a ready-made disk, an image to copy, or no system disk for this Altix."
                            } else {
                                "Choose a ready-made disk, an image, or no system disk for this Altix."
                            },
                        ));
                    }
                }
                if control.is_cancelled() {
                    return Err(CoreError::new(
                        ErrorKind::Cancelled,
                        "creation was cancelled",
                    ));
                }
                // Before the machine exists, so a cancelled or failed download leaves nothing.
                let ready_disk = match &request.system_disk {
                    Some(SystemDisk::Ready { name }) => Some(super::ready::acquire(
                        name,
                        (&offering.product, &offering.processor.id),
                        &dir,
                        inner.config.cache_dir.as_deref(),
                        control,
                    )?),
                    _ => None,
                };
                #[cfg(unix)]
                let desktop_ready_chd = ready_disk.as_ref().filter(|disk| {
                    !atomic && engine.info().id == "qemu" && origami_machine::is_chd(&disk.path)
                });
                #[cfg(unix)]
                let private_ready =
                    desktop_ready_chd.is_some() && super::disks::allows_private_ready_media(&root);
                #[cfg(not(unix))]
                let private_ready = false;
                let system_disk = match &ready_disk {
                    Some(disk) => Some(SystemDisk::Image {
                        file: disk.path.clone(),
                        copy: true,
                        overlay: true,
                    }),
                    None => request.system_disk.clone(),
                };
                let check_media = |file: &Path| {
                    check_android_inputs(engine.as_ref(), file, request.boot_prom.as_deref())
                };
                if let (true, Some(SystemDisk::Image { file, .. })) = (atomic, &system_disk) {
                    let checked = check_media(file);
                    if control.is_cancelled() {
                        return Err(CoreError::new(
                            ErrorKind::Cancelled,
                            "creation was cancelled",
                        ));
                    }
                    checked?;
                }
                // The same create the CLI runs, so graphics, the serial
                // console of a headless machine, identity and settings agree.
                let machines = inner.describe(index)?;
                let mut spec = crate::MachineSpec::new(&dir, preset_of(&machines, &offering));
                if inner.config.profile.offline_by_default {
                    spec.network = Some(crate::NetworkChange {
                        mode: crate::NetworkMode::None,
                        endpoint: None,
                        interface: None,
                        share_address: None,
                        subnet: None,
                        mac: None,
                    });
                }
                spec.memory_per_node_mib = request.memory_per_node_mib;
                spec.graphics.product =
                    if vocabulary::get().screen_not_yet(&offering.product) {
                        Some("none".into())
                    } else {
                        request.graphics.clone()
                    };
                spec.identity.emu_id = emu_id;
                spec.identity.mac = request.mac.clone();
                spec.firmware = crate::FirmwareRequest {
                    bios: None,
                    boot_prom: request.boot_prom.clone(),
                    io_prom: request.io_prom.clone(),
                };
                if let Some(SystemDisk::Image {
                    file,
                    copy: false,
                    overlay,
                }) = &system_disk
                {
                    spec.drives.push(system_disk_request(&offering.product, file, *overlay, request.windows));
                }
                let mut stage = if atomic {
                    let stage = CreationStage::reserve(&dir)?;
                    crate::create::create_from_reserved(
                        engine.as_ref(),
                        &machines,
                        &spec,
                        &offering,
                    )
                    .map_err(CoreError::machine)?;
                    Some(stage)
                } else {
                    let create = if private_ready {
                        crate::create::create_from_with_private_media
                    } else {
                        crate::create::create_from
                    };
                    create(engine.as_ref(), &machines, &spec, &offering)
                        .map_err(CoreError::machine)?;
                    None
                };
                if !atomic {
                    inner.slot.raise(&[EventKind::Library]);
                }
                // A machine whose disk could not be made is removed, so Create works again;
                // a cancelled copy keeps it.
                let disk = (|| -> CoreResult<()> {
                    match &system_disk {
                        Some(SystemDisk::Empty { gb }) => {
                            crate::apply_change(
                                engine.as_ref(),
                                &dir,
                                &crate::Change::CreateDisk {
                                    size_mib: u64::from(*gb) * 1024,
                                },
                            )
                            .map_err(CoreError::machine)?;
                            Ok(())
                        }
                        // A cancelled copy leaves the machine without a disk.
                        Some(SystemDisk::Image {
                            file,
                            copy: true,
                            overlay,
                        }) => {
                            let copy = || {
                                if let Some(disk) = &ready_disk {
                                    super::disks::copy_ready_disk(
                                        file,
                                        &dir,
                                        control,
                                        &disk.sha256,
                                        #[cfg(unix)]
                                        private_ready,
                                    )
                                } else {
                                    super::disks::copy_into(file, &dir, control)
                                }
                            };
                            #[cfg(unix)]
                            let copied = if atomic {
                                let checksum = ready_disk.as_ref().map(|disk| disk.sha256.as_str());
                                super::disks::copy_private_disk(file, &dir, control, checksum)?
                            } else {
                                copy()?
                            };
                            #[cfg(not(unix))]
                            let copied = copy()?;
                            if atomic {
                                check_media(&copied)?;
                                if control.is_cancelled() {
                                    return Err(CoreError::new(
                                        ErrorKind::Cancelled,
                                        "creation was cancelled",
                                    ));
                                }
                            }
                            let request =
                                system_disk_request(&offering.product, &copied, *overlay, request.windows);
                            if let Some(login) = ready_disk.as_ref().and_then(|disk| disk.login.as_ref()) {
                                super::saved_sign_in::record(&dir, &copied, request.bus, request.target, login)?;
                            }
                            crate::apply_change(engine.as_ref(), &dir, &crate::Change::AttachDrive(request))
                                .map_err(CoreError::machine)?;
                            // Only a ready-made disk is known to hold a system.
                            if ready_disk.is_some() {
                                crate::first_boot::start_from_disk(engine.as_ref(), &dir)
                                    .map_err(CoreError::machine)?;
                            }
                            Ok(())
                        }
                        _ => Ok(()),
                    }
                })();
                if let Err(error) = disk {
                    if error.kind == ErrorKind::Cancelled && !atomic {
                        control.kept(
                            dunce::canonicalize(&dir)
                                .unwrap_or_else(|_| dir.clone())
                                .to_string_lossy()
                                .into_owned(),
                        );
                    } else if !atomic {
                        let _ = std::fs::remove_dir_all(&dir);
                    }
                    inner.slot.raise(&[EventKind::Library]);
                    return Err(error);
                }
                let dir = if atomic {
                    let _identities =
                        origami_machine::emu_id::lock(&final_dir).map_err(CoreError::machine)?;
                    control.publish(|| publish_stage(&dir, &final_dir))?;
                    if let Some(stage) = stage.as_mut() {
                        stage.published(&final_dir);
                    }
                    final_dir
                } else {
                    dir
                };
                inner.slot.raise(&[EventKind::Library]);
                let key = dunce::canonicalize(&dir).unwrap_or(dir);
                Ok(Some(key.to_string_lossy().into_owned()))
            }))
    }

    /// The directory a key from [`Core::list_machines`], a path or a name under the root names.
    pub(super) fn resolve(&self, key: &str) -> CoreResult<PathBuf> {
        let given = Path::new(key);
        let path = if given.is_absolute() || given.exists() {
            given.to_path_buf()
        } else {
            self.inner.root().join(given)
        };
        dunce::canonicalize(&path)
            .map_err(|_| CoreError::new(ErrorKind::NotFound, format!("there is no machine {key}")))
    }

    /// Upgrade the stopped machine at `key` as `origami config upgrade` does, on the
    /// engine its file names or else the first. May download: off the UI thread.
    pub fn upgrade_machine(&self, key: &str) -> CoreResult<Report> {
        self.upgrade_machine_with(key, None, None)
    }

    /// As [`Core::upgrade_machine`], with firmware files the person chose
    /// instead of a download: the boot PROM and the IO PROM.
    pub fn upgrade_machine_with(
        &self,
        key: &str,
        prom: Option<&Path>,
        io_prom: Option<&Path>,
    ) -> CoreResult<Report> {
        let path = self.resolve(key)?;
        // The CLI's choice: the engine the file names, else the first.
        let named = origami_machine::read_machine(&path)
            .ok()
            .map(|file| file.engine.id);
        let engine = self
            .inner
            .engines
            .iter()
            .find(|e| Some(e.info().id) == named)
            .unwrap_or(&self.inner.engines[0]);
        let done = crate::upgrade(engine.as_ref(), &path, prom, io_prom);
        // A failure after the file was rewritten still changes the listing.
        self.inner.slot.raise(&[EventKind::Library]);
        done.map_err(|incomplete| {
            let error = super::error::plain_upgrade(
                &entry_name(&path),
                CoreError::machine(incomplete.error),
            );
            // The notes so far, for a failure after the rewrite.
            let notes: Vec<_> = incomplete
                .report
                .lines
                .iter()
                .map(|l| l.to_string())
                .collect();
            if notes.is_empty() {
                error
            } else {
                error.with_detail(notes.join("; "))
            }
        })
    }

    /// The library entry for the machine at `key`, its real folder, and what a
    /// removal would leave behind. Only a machine the library lists, never a
    /// folder a path happens to name.
    pub(super) fn removal(&self, key: &str) -> CoreResult<(PathBuf, PathBuf, Removed)> {
        let target = self.resolve(key)?;
        let entry = std::fs::read_dir(self.inner.root())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.join("machine.toml").is_file()
                    && dunce::canonicalize(p).is_ok_and(|real| real == target)
            })
            .ok_or_else(|| {
                CoreError::new(ErrorKind::NotFound, format!("there is no machine {key}"))
            })?;
        let mut disk_left = Vec::new();
        for drive in origami_machine::read_machine(&target).map_or(vec![], |f| f.drive) {
            let image = origami_machine::resolve(&target, &drive.image);
            let image = dunce::canonicalize(&image).unwrap_or(image);
            let image = image.to_string_lossy().into_owned();
            if !Path::new(&image).starts_with(&target) && !disk_left.contains(&image) {
                disk_left.push(image);
            }
        }
        let name = entry_name(&entry);
        Ok((entry, target, Removed { name, disk_left }))
    }

    /// What [`Core::remove_machine`] would move and leave, for the alert that
    /// asks first. Changes nothing.
    pub fn remove_plan(&self, key: &str) -> CoreResult<Removed> {
        self.removal(key).map(|(_, _, plan)| plan)
    }

    /// Move the stopped machine at `key` to the platform's trash: its library
    /// entry (the link, for a symlinked folder) and everything in it. Disk
    /// images used in place outside the folder stay, and are reported.
    pub fn remove_machine(&self, key: &str) -> CoreResult<Removed> {
        if self.inner.config.profile.guarded_removal {
            return self.remove_android_machine(key);
        }
        {
            let (entry, target, removed) = self.removal(key)?;
            let name = &removed.name;
            let held = self
                .inner
                .machines
                .lock()
                .unwrap()
                .get(&target)
                .map(|m| m.view().state);
            let running = !matches!(
                held,
                None | Some(MachineState::NotRunning | MachineState::Exited)
            ) || left_running(&target);
            if running {
                return Err(CoreError::new(
                    ErrorKind::Busy,
                    format!("{name} is running. Power off to remove it."),
                ));
            }
            let failed = |error: String| {
                CoreError::new(
                    ErrorKind::Io,
                    format!("{name} could not be moved to the trash."),
                )
                .with_detail(error)
            };
            // A run or a change from another process holds this lock.
            let lock = origami_machine::control::try_lock_for_edit(&target)
                .map_err(|error| failed(error.to_string()))?
                .ok_or_else(|| being_changed(name))?;
            // Windows will not move a folder that holds an open file.
            #[cfg(windows)]
            drop(lock);
            (self.inner.config.trash)(&entry).map_err(failed)?;
            #[cfg(not(windows))]
            drop(lock);
            self.inner.machines.lock().unwrap().remove(&target);
            self.inner.slot.raise(&[EventKind::Library]);
            Ok(removed)
        }
    }

    pub(super) fn remove_android_machine(&self, key: &str) -> CoreResult<Removed> {
        let epoch = self
            .inner
            .machine_epoch
            .load(std::sync::atomic::Ordering::Relaxed);
        let (entry, target, removed) = self.removal(key)?;
        #[cfg(test)]
        {
            let hook = self.inner.remove_test_hook.lock().unwrap().clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        let canonical_key = target.to_string_lossy().into_owned();
        self.while_no_install(&canonical_key, || {
            let mut machines = self.inner.machines.lock().unwrap();
            if self
                .inner
                .machine_epoch
                .load(std::sync::atomic::Ordering::Relaxed)
                != epoch
            {
                return Err(CoreError::new(
                    ErrorKind::NotFound,
                    "The machine library changed while deleting it.",
                ));
            }
            let machine = machines.get(&target).cloned();
            let remove = || {
                let _lock = origami_machine::control::try_lock_for_edit(&target)
                    .map_err(CoreError::machine)?
                    .ok_or_else(|| being_changed(&removed.name))?;
                (self.inner.config.trash)(&entry).map_err(|error| {
                    CoreError::new(
                        ErrorKind::Io,
                        format!("{} could not be deleted.", removed.name),
                    )
                    .with_detail(error)
                })?;
                Ok(())
            };
            if let Some(machine) = machine {
                machine.while_stopped(remove)?;
            } else {
                remove()?;
            }
            machines.remove(&target);
            self.inner
                .machine_epoch
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.inner.slot.raise(&[EventKind::Library]);
            Ok(removed)
        })
    }

    /// Copy a stopped machine into a new directory under an app-owned staging
    /// parent, including machines waiting for an upgrade.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn export_snapshot(&self, key: &str, destination: &Path) -> CoreResult<Operation> {
        match self.open_machine(key) {
            Ok(machine) => machine.export_snapshot(destination),
            Err(error) if error.kind == ErrorKind::NeedsUpgrade => {
                let source = self.resolve(key)?;
                let key = source.to_string_lossy().into_owned();
                let destination = destination.to_owned();
                let slot = self.inner.dispatcher.slot(Some(key));
                Ok(self
                    .inner
                    .operation("Export machine", None, true, slot, move |control| {
                        super::machine::archive::snapshot(&source, &destination, control)
                            .map(|()| None)
                    }))
            }
            Err(error) => Err(error),
        }
    }

    /// A format 4 file reads, but its machine should be upgraded first.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(in crate::facade) fn is_legacy(dir: &Path) -> bool {
        is_legacy(dir)
    }

    /// The machine at `key`: a key from [`Core::list_machines`], a directory
    /// path, or a name under the library root. The same machine opened twice
    /// is the same machine.
    pub fn open_machine(&self, key: &str) -> CoreResult<Machine> {
        let path = self.resolve(key)?;
        let epoch = {
            let machines = self.inner.machines.lock().unwrap();
            if let Some(machine) = machines.get(&path) {
                return Ok(machine.clone());
            }
            self.inner
                .machine_epoch
                .load(std::sync::atomic::Ordering::Relaxed)
        };
        if is_legacy(&path) {
            return Err(CoreError::new(
                ErrorKind::NeedsUpgrade,
                format!(
                    "{} is from an older Origami; upgrade it once with origami config upgrade -m {}",
                    path.display(),
                    path.display()
                ),
            ));
        }
        let file = read_app_machine(&path)?;
        let (index, mut machine_model) = self.inner.model_of(&file)?;
        let engine = self.inner.engines[index].clone();
        machine_model.engine.id = engine.info().id;
        let key = path.to_string_lossy().into_owned();
        let machine = Machine::new(
            key.clone(),
            MachineDir::new(&path),
            machine_model,
            engine,
            Shared {
                #[cfg(unix)]
                cache_dir: self.inner.config.cache_dir.clone(),
                engines: self.inner.engines.clone(),
                slot: self.inner.dispatcher.slot(Some(key)),
                next_operation: self.inner.next_operation.clone(),
                ring_bytes: self.inner.config.console_ring_bytes,
                stop_patience: self.inner.config.stop_patience,
                save_patience: self.inner.config.save_patience,
                timing: self.inner.config.stage_timing,
                android_memory: self.inner.android_memory.clone(),
                startable_modes: self.inner.config.profile.startable_modes,
                profile: self.inner.config.profile,
                #[cfg(test)]
                fail_watch_spawn: std::sync::atomic::AtomicBool::new(false),
                #[cfg(test)]
                fail_watch_handoff: std::sync::atomic::AtomicBool::new(false),
            },
        );
        // Two threads may open at once; the first one in wins.
        #[cfg(test)]
        {
            let hook = self.inner.open_test_hook.lock().unwrap().clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        let mut machines = self.inner.machines.lock().unwrap();
        if self
            .inner
            .machine_epoch
            .load(std::sync::atomic::Ordering::Relaxed)
            != epoch
        {
            return Err(CoreError::new(
                ErrorKind::NotFound,
                "The machine library changed while opening it.",
            ));
        }
        Ok(machines.entry(path).or_insert(machine).clone())
    }

    /// Open `key` and start it, waiting until it runs. Blocks: not for a UI
    /// thread; [`Machine::start`] is the non-blocking form.
    pub fn start_machine(&self, key: &str) -> CoreResult<Machine> {
        let machine = self.open_machine(key)?;
        match machine.start()?.wait(None) {
            super::operation::OperationState::Failed(error) => Err(error),
            super::operation::OperationState::Cancelled => Err(CoreError::new(
                ErrorKind::Cancelled,
                "the start was cancelled",
            )),
            _ => Ok(machine),
        }
    }

    pub(crate) fn instigator(&self) -> CoreResult<PathBuf> {
        self.inner.config.instigator.clone().ok_or_else(|| {
            CoreError::new(
                ErrorKind::Unsupported,
                "This copy of Origami has no install server.",
            )
        })
    }

    pub(crate) fn halted(&self) -> Arc<Mutex<std::collections::HashSet<String>>> {
        self.inner.halted.clone()
    }

    /// Run `work` with no install operation live on `key`, and none able to
    /// start meanwhile.
    pub(crate) fn while_no_install<T>(
        &self,
        key: &str,
        work: impl FnOnce() -> CoreResult<T>,
    ) -> CoreResult<T> {
        let mut installs = self.inner.installs.lock().unwrap();
        installs.retain(|install| !install.state().is_finished());
        if installs.iter().any(|op| op.machine() == Some(key)) {
            return Err(CoreError::new(
                ErrorKind::Busy,
                "stop the install server before changing the install setup",
            ));
        }
        work()
    }

    /// Start an install operation on `machine` and remember it so dropping
    /// the core cancels it; refused while another of the kind runs there.
    /// The check and the registration share one lock.
    pub(crate) fn install_operation<F>(
        &self,
        machine: &Machine,
        title: &str,
        work: F,
    ) -> CoreResult<Operation>
    where
        F: FnOnce(&operation::Control) -> CoreResult<Option<String>> + Send + 'static,
    {
        let mut installs = self.inner.installs.lock().unwrap();
        machine.check_not_removed()?;
        installs.retain(|install| !install.state().is_finished());
        // A second ask for what already runs is the same work, not a failure.
        if let Some(running) = installs
            .iter()
            .find(|op| op.title() == title && op.machine() == Some(machine.key()))
        {
            return Ok(running.clone());
        }
        let operation = self.inner.operation(
            title,
            Some(machine.key().to_owned()),
            true,
            machine.slot(),
            work,
        );
        installs.push(operation.clone());
        Ok(operation)
    }

    /// The menu and toolbar commands.
    pub fn commands(&self) -> Vec<Command> {
        commands::table()
    }
}

/// Another holder has the machine's edit lock.
fn being_changed(name: &str) -> CoreError {
    CoreError::new(
        ErrorKind::Busy,
        format!("{name} is being changed. Try again when that is finished."),
    )
}

pub(super) fn read_app_machine(dir: &Path) -> CoreResult<origami_machine::MachineFile> {
    let file = origami_machine::read_machine(dir).map_err(CoreError::machine)?;
    check_app_machine(&file)?;
    Ok(file)
}

pub(super) fn check_app_machine(file: &origami_machine::MachineFile) -> CoreResult<()> {
    if file.engine.has_developer_options() {
        return Err(CoreError::new(
            ErrorKind::Unsupported,
            "This machine uses developer options. Open it with the Origami command line.",
        ));
    }
    Ok(())
}

/// Another process's runner holds the lock and has a run record; an edit
/// holds the lock with no record.
pub(super) fn left_running(dir: &Path) -> bool {
    origami_machine::control::is_locked(dir).unwrap_or(false)
        && origami_machine::control::read(dir).is_ok()
}

/// A format 4 file reads, but its machine should be upgraded first.
fn is_legacy(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("machine.toml"))
        .ok()
        .and_then(|text| origami_machine::migrate::format(&text))
        == Some(i64::from(origami_machine::FORMAT_WITH_QEMU_TABLE))
}

/// Windows on a Visual Workstation hides its pointer's place over text, so its
/// relative mouse cannot be led to where the person points.
fn capture_first(file: &origami_machine::MachineFile) -> bool {
    vocabulary::get().runs_windows(&file.machine.product) && !own_pointer(file)
}

/// Windows 2000 gets a tablet, which takes positions only, and its own pointer
/// is not always drawn.
fn own_pointer(file: &origami_machine::MachineFile) -> bool {
    vocabulary::get().runs_windows(&file.machine.product)
        && file.machine.windows == Some(crate::WindowsRelease::Windows2000)
}

/// The disk a machine boots from: the one at the system target, else the first disk.
pub(crate) fn system_drive(file: &origami_machine::MachineFile) -> Option<&origami_machine::Drive> {
    file.system_drive()
}

fn entry_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

impl CoreInner {
    fn root(&self) -> PathBuf {
        self.root.read().unwrap().clone()
    }

    pub(super) fn describe(&self, index: usize) -> CoreResult<Arc<Description>> {
        let mut cache = self.descriptions.lock().unwrap();
        if let Some(found) = &cache[index] {
            return Ok(found.clone());
        }
        // The first call may start a program, so do not hold the lock for it.
        drop(cache);
        let loaded = self.engines[index].describe().map_err(CoreError::engine)?;
        cache = self.descriptions.lock().unwrap();
        Ok(cache[index].get_or_insert(loaded).clone())
    }

    pub(super) fn find_offering(
        &self,
        id: &str,
        engine: Option<&str>,
    ) -> CoreResult<(usize, origami_machine::Build)> {
        // A saved id may name iris's Octane2 in the way it was once spelled.
        let engine = engine.or(id.ends_with(".iris").then_some("iris"));
        let indexes: Vec<usize> = match engine {
            None => (0..self.engines.len()).collect(),
            Some(wanted) => match self.engines.iter().position(|e| e.info().id == wanted) {
                Some(index) => vec![index],
                None => {
                    return Err(CoreError::new(
                        ErrorKind::NotFound,
                        format!("there is no engine {wanted}"),
                    )
                    .with_detail("engine"))
                }
            },
        };
        if let Ok(id) = id.parse() {
            for index in indexes {
                if let Some(build) = self.describe(index)?.configuration(&id) {
                    return Ok((index, build));
                }
            }
        }
        let message = match engine {
            Some(engine) => format!("{engine} does not offer {id}"),
            None => format!("no engine offers {id}"),
        };
        Err(CoreError::new(ErrorKind::NotFound, message).with_detail("offering"))
    }

    /// The model of `file` and the index of the first engine that offers it.
    fn model_of(&self, file: &origami_machine::MachineFile) -> CoreResult<(usize, model::Machine)> {
        let mut first = None;
        // The engine the file names goes first: two engines may list the
        // same product and topology, and its reason is the one to show.
        let mut order: Vec<usize> = (0..self.engines.len()).collect();
        order.sort_by_key(|&index| self.engines[index].info().id != file.engine.id);
        for index in order {
            let machines = self.describe(index)?;
            match model::Machine::from_file(&machines, file) {
                Ok(machine) => return Ok((index, machine)),
                Err(error) => first = first.or(Some(CoreError::machine(error))),
            }
        }
        Err(first.expect("a core has an engine"))
    }

    pub(super) fn operation<F>(
        &self,
        title: &str,
        machine: Option<String>,
        cancellable: bool,
        slot: Arc<Slot>,
        work: F,
    ) -> Operation
    where
        F: FnOnce(&operation::Control) -> CoreResult<Option<String>> + Send + 'static,
    {
        let id = self
            .next_operation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        operation::spawn(id, title, machine, cancellable, slot, work)
    }
}

fn check_android_inputs(engine: &dyn Engine, disk: &Path, prom: Option<&Path>) -> CoreResult<()> {
    let prom_bytes = prom.map(super::disks::regular_size).transpose()?;
    if prom_bytes == Some(0) {
        return Err(CoreError::new(
            ErrorKind::Invalid,
            "The firmware file is empty.",
        ));
    }
    let info = engine.info();
    let formats = info
        .capabilities
        .disk_formats
        .iter()
        .find(|f| f.kind == origami_engine::DriveKind::Disk)
        .map_or(&[][..], |f| f.formats.as_slice());
    check_private_disk(disk, formats)
}

/// Why `name` cannot be a machine's folder, as a sentence for the person.
/// `windows` adds the characters and endings that platform refuses.
pub(super) fn check_private_disk(
    disk: &Path,
    formats: &[origami_engine::DiskFormat],
) -> CoreResult<()> {
    let bytes = super::disks::regular_size(disk)?;
    if bytes == 0 {
        return Err(CoreError::new(
            ErrorKind::Invalid,
            "The disk image is empty.",
        ));
    }
    let ext = disk
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "qcow2"
        && disk
            .extension()
            .is_some_and(|extension| extension != "qcow2")
    {
        return Err(CoreError::new(
            ErrorKind::Invalid,
            "Use the lowercase .qcow2 filename extension.",
        ));
    }
    let format = match ext.as_str() {
        "raw" | "img" => origami_engine::DiskFormat::Raw,
        "chd" => origami_engine::DiskFormat::Chd,
        "qcow2" => origami_engine::DiskFormat::Qcow2,
        _ => {
            return Err(CoreError::new(
                ErrorKind::Invalid,
                "Choose a raw, CHD or qcow2 disk image.",
            ))
        }
    };
    let supported = formats.contains(&format);
    if !supported {
        return Err(CoreError::new(
            ErrorKind::Unsupported,
            "This engine does not support that disk format.",
        ));
    }
    if format == origami_engine::DiskFormat::Chd {
        origami_machine::check_chd(disk).map_err(CoreError::machine)?;
        if super::disks::diff_beside_if_present(disk)?.is_some() {
            return Err(CoreError::new(
                ErrorKind::Unsupported,
                super::disks::chd_diff_refusal(disk),
            ));
        }
    }
    crate::change::check_disk_name_matches_format(disk).map_err(CoreError::machine)?;
    let mut header = [0u8; 124];
    use std::io::Read;
    let n = bytes.min(header.len() as u64) as usize;
    std::fs::File::open(disk)
        .and_then(|mut f| f.read_exact(&mut header[..n]))
        .map_err(|e| CoreError::new(ErrorKind::Io, e.to_string()))?;
    let qcow = n >= 4 && &header[..4] == b"QFI\xfb";
    let be32 = |offset: usize| u32::from_be_bytes(header[offset..offset + 4].try_into().unwrap());
    let be64 = |offset: usize| u64::from_be_bytes(header[offset..offset + 8].try_into().unwrap());
    let invalid = || {
        CoreError::new(
            ErrorKind::Invalid,
            "The disk image header or layout is invalid.",
        )
    };
    if format == origami_engine::DiskFormat::Chd {
        if n < 124 || be32(8) != 124 || header[104..124].iter().any(|b| *b != 0) {
            return Err(invalid());
        }
        let logical = be64(32);
        let hunk = u64::from(be32(56));
        if logical == 0 || logical % 512 != 0 || !(512..=1 << 20).contains(&hunk) || hunk % 512 != 0
        {
            return Err(invalid());
        }
        let hunks = logical.div_ceil(hunk);
        let map = be64(40);
        if hunks > (1 << 23) || map < 124 || map >= bytes {
            return Err(invalid());
        }
        disk_detect::image::ChdDev::open(disk).map_err(|e| {
            CoreError::new(
                ErrorKind::Invalid,
                format!("The CHD image cannot be opened: {e}"),
            )
        })?;
    }
    if format == origami_engine::DiskFormat::Qcow2 {
        if !qcow || n < 72 {
            return Err(CoreError::new(
                ErrorKind::Invalid,
                "The qcow2 header is invalid.",
            ));
        }
        let version = u32::from_be_bytes(header[4..8].try_into().unwrap());
        if !(2..=3).contains(&version) || (version == 3 && n < 104) {
            return Err(CoreError::new(
                ErrorKind::Invalid,
                "The qcow2 version or header is invalid.",
            ));
        }
        let bits = be32(20);
        if !(9..=21).contains(&bits) {
            return Err(invalid());
        }
        let cluster = 1u64 << bits;
        let size = be64(24);
        let l1_entries = u64::from(be32(36));
        let l1_offset = be64(40);
        let refs_offset = be64(48);
        let refs_size = u64::from(be32(56)) * cluster;
        let table_in_file = |offset: u64, length: u64| {
            offset >= cluster
                && offset.is_multiple_of(cluster)
                && offset.checked_add(length).is_some_and(|end| end <= bytes)
        };
        let features = if version == 3 { be64(72) } else { 0 };
        let l2_entry_size = if features & 0x10 != 0 { 16 } else { 8 };
        let l1_needed = size.div_ceil(cluster * (cluster / l2_entry_size));
        if size == 0
            || size % 512 != 0
            || be32(32) != 0
            || l1_entries < l1_needed
            || l1_entries > (32 << 20) / 8
            || !table_in_file(l1_offset, l1_entries * 8)
            || refs_size == 0
            || refs_size > (8 << 20)
            || !table_in_file(refs_offset, refs_size)
            || (l1_offset < refs_offset + refs_size && refs_offset < l1_offset + l1_entries * 8)
            || (features & 0x10 != 0 && bits < 14)
            || (version == 3 && (be32(96) > 6 || be32(100) < 104 || u64::from(be32(100)) > cluster))
        {
            return Err(invalid());
        }
        let backing = u64::from_be_bytes(header[8..16].try_into().unwrap());
        let backing_len = u32::from_be_bytes(header[16..20].try_into().unwrap());
        if features & 2 != 0 || features & !0x1f != 0 {
            return Err(invalid());
        }
        if backing != 0 || backing_len != 0 || features & 4 != 0 {
            return Err(CoreError::new(
                ErrorKind::Invalid,
                "The qcow2 image must not use a backing or external data file.",
            ));
        }
    }
    Ok(())
}

pub(crate) const STAGE_MARKER: &str = ".origami-creation";
const STAGE_MAGIC: &[u8] = b"origami-private-create-v1\n";

fn is_creation_stage(path: &Path) -> bool {
    let marker = path.join(STAGE_MARKER);
    entry_name(path).starts_with(".origami-create-")
        && std::fs::symlink_metadata(&marker).is_ok_and(|m| m.file_type().is_file())
        // Windows cannot read the marker while its owner holds the lock.
        && std::fs::read(marker).map_or(cfg!(windows), |bytes| bytes == STAGE_MAGIC)
}

pub(crate) struct CreationStage {
    path: Option<PathBuf>,
    lock: Option<std::fs::File>,
}

impl CreationStage {
    pub(crate) fn reserve(path: &Path) -> CoreResult<Self> {
        use std::io::Write;
        std::fs::create_dir_all(path.parent().unwrap())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().mode(0o700).create(path)?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir(path)?;
        let marker = path.join(STAGE_MARKER);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(marker);
        let result = (|| -> CoreResult<std::fs::File> {
            let mut file = file?;
            file.lock()?;
            file.write_all(STAGE_MAGIC)?;
            Ok(file)
        })();
        match result {
            Ok(file) => Ok(Self {
                path: Some(path.into()),
                lock: Some(file),
            }),
            Err(error) => {
                let _ = std::fs::remove_dir_all(path);
                Err(error)
            }
        }
    }

    pub(super) fn published(&mut self, dest: &Path) {
        self.path = None;
        let _ = std::fs::remove_file(dest.join(STAGE_MARKER));
    }

    /// Move a finished stage to `dest`, which must not exist.
    pub(crate) fn publish(&mut self, stage: &Path, dest: &Path) -> std::io::Result<()> {
        // Windows will not move a folder that holds an open file.
        #[cfg(windows)]
        {
            self.lock = None;
        }
        rename_new(stage, dest)?;
        // The marker and its lock stay until the folder is in place.
        self.published(dest);
        self.lock = None;
        Ok(())
    }
}

impl Drop for CreationStage {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

pub(super) fn recover_creation_stages(root: &Path) {
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) || !is_creation_stage(&path) {
            continue;
        }
        let marker = path.join(STAGE_MARKER);
        if !std::fs::symlink_metadata(&marker).is_ok_and(|m| m.file_type().is_file()) {
            continue;
        }
        let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(marker)
        else {
            continue;
        };
        if file.try_lock().is_ok() && is_creation_stage(&path) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Rename `from` to `to` without replacing what is there.
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes());
        let (old, new) = (c(from)?, c(to)?);
        // SAFETY: both paths are NUL-terminated and valid for the duration of the call.
        #[cfg(not(target_os = "macos"))]
        let result = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                libc::AT_FDCWD,
                old.as_ptr(),
                libc::AT_FDCWD,
                new.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        // SAFETY: as above.
        #[cfg(target_os = "macos")]
        let result = unsafe { libc::renamex_np(old.as_ptr(), new.as_ptr(), libc::RENAME_EXCL) };
        if result == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        // Some filesystems have no such rename.
        if !matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOTSUP)) {
            return Err(error);
        }
    }
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn publish_stage(stage: &Path, dest: &Path) -> CoreResult<()> {
    use std::os::unix::ffi::OsStrExt;
    let stage = std::ffi::CString::new(stage.as_os_str().as_bytes())
        .map_err(|_| CoreError::new(ErrorKind::Invalid, "Invalid staging path."))?;
    let dest = std::ffi::CString::new(dest.as_os_str().as_bytes())
        .map_err(|_| CoreError::new(ErrorKind::Invalid, "Invalid destination path."))?;
    // SAFETY: both paths are NUL-terminated and valid for the duration of the call.
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            stage.as_ptr(),
            libc::AT_FDCWD,
            dest.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn publish_stage(_: &Path, _: &Path) -> CoreResult<()> {
    Err(CoreError::new(
        ErrorKind::Unsupported,
        "Private creation is not supported on this platform.",
    ))
}

pub(crate) fn name_problem(name: &str, windows: bool) -> Option<&'static str> {
    if name.starts_with(".origami-create-") {
        Some("Choose a name that does not start with .origami-create-.")
    } else if name.trim().is_empty() {
        Some("Give the machine a name.")
    } else if name.contains(['/', '\\']) {
        Some("Use a name without slashes.")
    } else if name == "." || name == ".." {
        Some("Choose a name other than one or two dots.")
    } else if windows
        && (name.contains(['<', '>', ':', '"', '|', '?', '*']) || name.ends_with([' ', '.']))
    {
        Some("Use a name without < > : \" | ? * that does not end in a space or a dot.")
    } else if windows && reserved_on_windows(name) {
        Some("Windows keeps that name for a device. Choose another name.")
    } else {
        None
    }
}

/// CON, NUL, COM1 and the like name devices, with or without an extension.
fn reserved_on_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    let stem = stem.trim_end().to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| matches!(n.as_bytes(), [b'0'..=b'9']))
}

fn machine_name_problem_at(root: &Path, name: &str, windows: bool) -> Option<String> {
    if let Some(problem) = name_problem(name, windows) {
        return Some(problem.to_owned());
    }
    root.join(name)
        .exists()
        .then(|| format!("A machine named {name} already exists. Choose another name."))
}

#[cfg(test)]
mod name_tests {
    use super::name_problem;

    #[test]
    fn windows_device_names_are_refused_there() {
        for name in ["CON", "nul.txt", "Com1", "LPT9"] {
            assert!(name_problem(name, true).is_some(), "{name}");
            assert_eq!(name_problem(name, false), None, "{name}");
        }
        assert_eq!(name_problem("Console", true), None);
    }
}

#[cfg(test)]
mod altix_tests {
    use super::*;
    use origami_engine::fake::FakeEngine;

    fn engine() -> Arc<FakeEngine> {
        Arc::new(FakeEngine::second("qemu", |machines| {
            let mut machine = machines.machines[0].clone();
            machine.name = "altix330".into();
            machine.target = "ia64".into();
            machines.machines.push(machine.clone());
            machine.name = "altix350".into();
            machines.machines.push(machine);
            let mut altix = machines.builds[0].clone();
            altix.id = "altix330.1".parse().unwrap();
            altix.product = "altix330".into();
            altix.target = "ia64".into();
            altix.firmware = vec![origami_machine::describe::Firmware {
                name: "boot-prom".into(),
                kind: "snprom".into(),
                size: Some(6 * 1024 * 1024),
                required: true,
                property: None,
            }];
            let mut altix350 = altix.clone();
            altix350.cpus = 1;
            altix350.id = "altix350.1".parse().unwrap();
            altix350.product = "altix350".into();
            let mut prism = altix.clone();
            prism.id = "prism.1".parse().unwrap();
            prism.product = "prism".into();
            machines.builds.extend([altix, altix350, prism]);
        }))
    }

    #[test]
    fn each_altix_needs_managed_firmware_and_matches_its_own_ready_media() {
        let described = engine().describe().unwrap();
        for (model, other) in [("altix330", "altix350"), ("altix350", "altix330")] {
            let mut build = described
                .builds
                .iter()
                .find(|b| b.product == model)
                .unwrap()
                .clone();
            assert!(managed_altix("qemu", &build, FirmwareSource::Downloaded));
            assert!(!managed_altix("qemu", &build, FirmwareSource::UserSupplied));
            assert!(!managed_altix("iris", &build, FirmwareSource::Downloaded));
            let fits = |disk: &origami_machine::ready::Disk| {
                super::super::ready::fits(disk, (model, &build.processor.id))
            };

            let mut disk: origami_machine::ready::Disk =
                serde_json::from_value(serde_json::json!({
                    "name": "fixture",
                    "url": "",
                    "sha256": "",
                    "size": 1,
                    "version": "",
                    "board": "",
                    "machines": [other],
                }))
                .unwrap();
            assert!(!fits(&disk));
            disk.machines = vec!["altix".into()];
            assert!(!fits(&disk));
            disk.machines = vec![model.to_ascii_uppercase()];
            assert!(fits(&disk));

            build.product = "altix3700".into();
            assert!(!managed_altix("qemu", &build, FirmwareSource::Downloaded));
            build.product = model.into();
            build.target = "mips64".into();
            assert!(!managed_altix("qemu", &build, FirmwareSource::Downloaded));
            build.target = "ia64".into();
            build.firmware.clear();
            assert!(!managed_altix("qemu", &build, FirmwareSource::Downloaded));
        }
    }

    #[test]
    fn the_350_app_gate_rejects_other_configurations_and_cpu_counts() {
        let described = engine().describe().unwrap();
        let mut build = described
            .builds
            .iter()
            .find(|build| build.product == "altix350")
            .unwrap()
            .clone();
        assert!(managed_altix("qemu", &build, FirmwareSource::Downloaded));
        build.cpus = 2;
        assert!(!managed_altix("qemu", &build, FirmwareSource::Downloaded));
        build.cpus = 1;
        build.id = "altix350.2".parse().unwrap();
        assert!(!managed_altix("qemu", &build, FirmwareSource::Downloaded));
    }

    #[test]
    fn new_machine_offers_each_altix_with_one_processor_only() {
        let described = engine().describe().unwrap();
        let profile = super::super::HostProfile::android();
        for model in ["altix330", "altix350"] {
            let mut build = described
                .builds
                .iter()
                .find(|build| build.product == model)
                .unwrap()
                .clone();
            assert!(catalogue_firmware(&profile, "qemu", &build).is_some());
            build.cpus = 2;
            assert!(catalogue_firmware(&profile, "qemu", &build).is_none());
        }
    }

    #[test]
    fn altix_system_disk_choices_follow_the_host_copy_rules() {
        let ready = SystemDisk::Ready {
            name: "fixture".into(),
        };
        let empty = SystemDisk::Empty { gb: 8 };
        let image = |copy| SystemDisk::Image {
            file: "fixture.img".into(),
            copy,
            overlay: false,
        };
        for copy_required in [false, true] {
            assert!(altix_accepts_system_disk(Some(&ready), copy_required));
            assert!(altix_accepts_system_disk(Some(&image(true)), copy_required));
            assert!(!altix_accepts_system_disk(Some(&empty), copy_required));
            assert_eq!(
                altix_accepts_system_disk(Some(&image(false)), copy_required),
                !copy_required
            );
            assert!(altix_accepts_system_disk(None, copy_required));
        }
    }

    #[test]
    fn android_can_create_managed_altix_without_a_catalogue_disk() {
        let temp = tempfile::tempdir().unwrap();
        let mut config = Config::new(temp.path().join("library"));
        config.profile = super::super::HostProfile::android();
        config.cache_dir = Some(temp.path().join("absent-cache"));
        let core = Core::new(config, vec![engine()], None).unwrap();
        core.set_android_memory_info(AndroidHostMemory {
            total_bytes: 8 << 30,
            available_bytes: 8 << 30,
            low_memory: false,
        });
        let catalogue = core.catalogue().unwrap();
        for product in ["altix330", "altix350"] {
            let offer = catalogue.iter().find(|o| o.product == product).unwrap();
            assert!(!offer.runs_irix);
            #[cfg(any(target_os = "linux", target_os = "android"))]
            {
                let operation = core
                    .create_machine(CreateRequest {
                        name: product.into(),
                        offering: offer.id.to_string(),
                        engine: Some("qemu".into()),
                        ..Default::default()
                    })
                    .unwrap();
                assert_eq!(
                    operation.wait(Some(std::time::Duration::from_secs(5))),
                    super::super::OperationState::Succeeded
                );
                let key = operation.result_machine().unwrap();
                assert!(core
                    .open_machine(&key)
                    .unwrap()
                    .settings()
                    .unwrap()
                    .drives
                    .is_empty());
            }
        }
    }

    #[test]
    fn an_altix_without_managed_firmware_is_hidden_and_create_leaves_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("library");
        let cache = temp.path().join("cache");
        let mut config = Config::new(&library);
        config.profile.user_firmware_engines = &["qemu"];
        config.cache_dir = Some(cache.clone());
        let core = Core::new(config, vec![engine()], None).unwrap();
        let catalogue = core.catalogue().unwrap();
        assert!(!catalogue.is_empty());
        assert!(catalogue
            .iter()
            .all(|o| !matches!(o.product.as_str(), "altix330" | "altix350")));
        let local_prom = temp.path().join("synthetic.bin");
        std::fs::write(&local_prom, vec![0x5a; 6 * 1024 * 1024]).unwrap();
        for model in ["altix330", "altix350"] {
            let operation = core
                .create_machine(CreateRequest {
                    name: model.into(),
                    boot_prom: Some(local_prom.clone()),
                    engine: Some("qemu".into()),
                    offering: format!("{model}.1"),
                    system_disk: Some(SystemDisk::Ready {
                        name: "fixture".into(),
                    }),
                    ..Default::default()
                })
                .unwrap();
            let super::super::OperationState::Failed(error) =
                operation.wait(Some(std::time::Duration::from_secs(5)))
            else {
                panic!("creation did not fail for a missing prerequisite");
            };
            assert_eq!(error.kind, ErrorKind::Unsupported);
            assert!(error.to_string().contains("managed firmware"), "{error}");
            assert!(!library.join(model).exists());
        }
        assert!(!cache.exists());
    }

    #[test]
    fn bulk_ready_media_lists_multiple_linux_disks_for_each_managed_altix() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let mut config = Config::new(root.path().join("library"));
        config.profile = super::super::HostProfile::android();
        config.cache_dir = Some(cache.clone());
        let base = origami_machine::assets::manifest().unwrap().base_url;
        let entry = |product: &str, release: &str, size: u64, user: &str| {
            let name = format!("fixtures/{product}-{release}.chd");
            serde_json::json!({
                "name": name,
                "url": format!("{base}{name}"),
                "sha256": format!("{size:064x}"),
                "size": size,
                "os": "Linux",
                "version": release,
                "board": "sn",
                "machines": [product],
                "login": {
                    "user": user,
                    "password": "none",
                    "screen": "console",
                    "verified": "synthetic catalogue fixture"
                }
            })
        };
        std::fs::create_dir_all(cache.join("disks")).unwrap();
        std::fs::write(
            cache.join("disks/index.json"),
            serde_json::json!({
                "format": 1,
                "disks": [
                    entry("altix330", "1", 512, "root"),
                    entry("altix350", "2", 1024, "root"),
                    entry("altix330", "3", 1536, "guest"),
                    entry("prism", "4", 2048, "root"),
                    entry("altix350", "5", 2560, "admin")
                ]
            })
            .to_string(),
        )
        .unwrap();
        let core = Core::new(config, vec![engine()], None).unwrap();
        let media = core.new_machine_media(false).unwrap();
        assert_eq!(media.offerings.len(), 2);
        for (product, expected) in [
            ("altix330", [("1", 512, "root"), ("3", 1536, "guest")]),
            ("altix350", [("2", 1024, "root"), ("5", 2560, "admin")]),
        ] {
            let offering = format!("{product}.1");
            let ready = media
                .offerings
                .iter()
                .find(|entry| entry.offering == offering && entry.engine == "qemu")
                .unwrap();
            assert_eq!(ready.disks.len(), expected.len());
            for (disk, (release, size, user)) in ready.disks.iter().zip(expected) {
                assert_eq!(disk.name, format!("fixtures/{product}-{release}.chd"));
                assert_eq!(disk.version, release);
                assert_eq!(disk.bytes, size);
                assert_eq!(
                    disk.label,
                    format!("Linux {release}, {}", super::super::size_label(size))
                );
                assert_eq!(
                    disk.login_hint.as_deref(),
                    Some(
                        format!(
                            "At the console, sign in as {user}. The disk came with no password."
                        )
                        .as_str()
                    )
                );
            }
        }
    }

    /// A QEMU that also has the SHub 2 blade machines, the 450 in one and four blades.
    fn blade_engine() -> Arc<FakeEngine> {
        Arc::new(FakeEngine::second("qemu", |machines| {
            let template = machines.builds[0].clone();
            let blades = [("altix4700", 1), ("altix450", 4), ("altix450", 1)];
            for (product, nodes) in blades {
                let mut machine = machines.machines[0].clone();
                machine.name = product.into();
                machine.target = "ia64".into();
                if machines.machine(product).is_none() {
                    machines.machines.push(machine);
                }
                let mut build = template.clone();
                build.cpus = 2 * nodes;
                build.nodes = nodes;
                build.id = format!("{product}.{}", vec!["2"; nodes as usize].join("-"))
                    .parse()
                    .unwrap();
                build.product = product.into();
                build.target = "ia64".into();
                build.memory.accepted = vec![2048];
                build.memory.default = 2048;
                build.firmware = vec![origami_machine::describe::Firmware {
                    name: "boot-prom".into(),
                    kind: "snprom-shub2".into(),
                    size: Some(12 * 1024 * 1024),
                    required: true,
                    property: None,
                }];
                machines.builds.push(build);
            }
        }))
    }

    fn offered(product: &str) -> Vec<super::super::OfferingSummary> {
        let temp = tempfile::tempdir().unwrap();
        let config = Config::new(temp.path().join("library"));
        let core = Core::new(config, vec![blade_engine()], None).unwrap();
        let mut offered = core.catalogue().unwrap();
        offered.retain(|offer| offer.product == product);
        offered
    }

    #[test]
    fn new_machine_offers_the_altix_4700_in_one_size() {
        let [offer] = &offered("altix4700")[..] else {
            panic!("expected one Altix 4700");
        };
        assert_eq!(offer.product_label, "Altix 4700");
        assert_eq!((offer.cpus, offer.nodes), (2, 1));
        assert_eq!(offer.firmware, FirmwareSource::Downloaded);
        assert!(!offer.runs_irix);
    }

    #[test]
    fn new_machine_offers_the_altix_450_with_one_blade_only() {
        let [offer] = &offered("altix450")[..] else {
            panic!("expected one Altix 450");
        };
        assert_eq!(offer.product_label, "Altix 450");
        assert_eq!((offer.cpus, offer.nodes), (2, 1));
        assert_eq!(offer.firmware, FirmwareSource::Downloaded);
        let builds = blade_engine().describe().unwrap().builds.clone();
        let four = builds.iter().find(|build| build.nodes == 4).unwrap();
        assert!(!managed_altix("qemu", four, FirmwareSource::Downloaded));
    }

    #[test]
    fn the_shub2_altix_machines_refuse_the_shub1_firmware() {
        for build in &blade_engine().describe().unwrap().builds {
            if build.product != "altix4700" && build.product != "altix450" {
                continue;
            }
            let mut build = build.clone();
            if build.nodes == 1 {
                assert!(managed_altix("qemu", &build, FirmwareSource::Downloaded));
            }
            build.firmware[0].kind = "snprom".into();
            assert!(!managed_altix("qemu", &build, FirmwareSource::Downloaded));
        }
    }

    #[test]
    fn a_listed_linux_disk_reaches_the_blade_altixes_and_short_memory_blocks_them() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let mut config = Config::new(root.path().join("library"));
        config.profile = super::super::HostProfile::android();
        config.cache_dir = Some(cache.clone());
        let base = origami_machine::assets::manifest().unwrap().base_url;
        let disk = serde_json::json!({
            "name": "fixtures/linux.chd", "url": format!("{base}fixtures/linux.chd"),
            "sha256": "0".repeat(64), "size": 512, "os": "Linux", "version": "7", "board": "sn",
            "machines": ["altix4700", "altix450"],
            "login": {"user": "root", "password": "none", "screen": "console", "verified": "synthetic"}
        });
        std::fs::create_dir_all(cache.join("disks")).unwrap();
        std::fs::write(
            cache.join("disks/index.json"),
            serde_json::json!({"format": 1, "disks": [disk]}).to_string(),
        )
        .unwrap();
        let core = Core::new(config, vec![blade_engine()], None).unwrap();
        let media = core.new_machine_media(false).unwrap();
        let listed = ["altix4700", "altix450"];
        for product in listed {
            let offer = media
                .offerings
                .iter()
                .find(|entry| entry.offering.starts_with(&format!("{product}.")))
                .unwrap();
            assert_eq!(
                offer.disks[0].login_hint.as_deref(),
                Some("At the console, sign in as root. The disk came with no password.")
            );
        }
        core.set_android_memory_info(AndroidHostMemory {
            total_bytes: 3 << 30,
            available_bytes: 3 << 30,
            low_memory: false,
        });
        for offer in core.catalogue().unwrap() {
            if offer.product.starts_with("altix4") {
                assert_eq!(
                    offer.memory_choices[0].problem.as_deref(),
                    Some("Needs more memory than this device has")
                );
            }
        }
    }

    #[test]
    fn new_machine_offers_a_visual_workstation_with_one_processor() {
        let engine = Arc::new(FakeEngine::second("qemu", |machines| {
            machines.machines.retain(|m| m.name != "visws320");
            machines.builds.retain(|b| b.product != "visws320");
            let mut machine = machines.machines[0].clone();
            machine.name = "visws320".into();
            machine.target = "i386".into();
            machines.machines.push(machine);
            for cpus in [1, 2] {
                let mut build = machines.builds[0].clone();
                build.cpus = cpus;
                build.id = format!("visws320.{cpus}").parse().unwrap();
                build.product = "visws320".into();
                build.target = "i386".into();
                build.firmware = vec![origami_machine::describe::Firmware {
                    name: "boot-prom".into(),
                    kind: "visws-prom".into(),
                    size: Some(512 * 1024),
                    required: true,
                    property: None,
                }];
                machines.builds.push(build);
            }
        }));
        let temp = tempfile::tempdir().unwrap();
        let config = Config::new(temp.path().join("library"));
        let core = Core::new(config, vec![engine], None).unwrap();
        let mut offered = core.catalogue().unwrap();
        offered.retain(|offer| offer.product == "visws320");
        let [offer] = &offered[..] else {
            panic!("expected one Visual Workstation 320");
        };
        assert_eq!(offer.product_label, "Visual Workstation 320");
        assert_eq!(offer.cpus, 1);
        assert_eq!(offer.firmware, FirmwareSource::Downloaded);
        assert_eq!(offer.family, "Visual Workstation (Windows)");
        assert!(!offer.runs_irix && offer.has_display && offer.screen_note.is_none());
        let ready = core.chooser_disks(&offer.id, "qemu", None).unwrap();
        assert!(ready.entries.is_empty() && ready.fetched);
    }

    #[test]
    fn new_machine_offers_the_altix_3300_with_its_ready_disk() {
        // The disk list uses the SGI name, not the machine's id.
        offers_a_large_altix("altix3000", "Altix 3300", "altix3300", 2);
    }

    #[test]
    fn new_machine_offers_the_prism_with_its_ready_disk() {
        offers_a_large_altix("prism", "Prism", "prism", 2);
    }

    #[test]
    fn new_machine_offers_the_altix_3700_bx2_with_its_ready_disk() {
        offers_a_large_altix("altix3700bx2", "Altix 3700 Bx2", "altix3700bx2", 4);
    }

    /// One fixed size of `nodes` nodes, two processors and 2 GB each.
    fn offers_a_large_altix(product: &'static str, label: &str, listed: &str, nodes: u32) {
        let engine = Arc::new(FakeEngine::second("qemu", move |machines| {
            let mut machine = machines.machines[0].clone();
            machine.name = product.into();
            machine.target = "ia64".into();
            machines.machines.push(machine);
            let mut build = machines.builds[0].clone();
            (build.nodes, build.cpus) = (nodes, 2 * nodes);
            let id = format!("{product}.{}", vec!["2"; nodes as usize].join("-"));
            build.id = id.parse().unwrap();
            build.product = product.into();
            build.target = "ia64".into();
            build.memory.accepted = vec![2048];
            build.memory.default = 2048;
            build.firmware = vec![origami_machine::describe::Firmware {
                name: "boot-prom".into(),
                kind: "snprom".into(),
                size: Some(6 * 1024 * 1024),
                required: true,
                property: None,
            }];
            machines.builds.push(build);
        }));
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let mut config = Config::new(root.path().join("library"));
        config.profile = super::super::HostProfile::android();
        config.cache_dir = Some(cache.clone());
        let base = origami_machine::assets::manifest().unwrap().base_url;
        let disk = serde_json::json!({
            "name": "fixtures/linux.chd", "url": format!("{base}fixtures/linux.chd"),
            "sha256": "0".repeat(64), "size": 512, "os": "Linux", "version": "7", "board": "sn",
            "machines": [listed],
            "login": {"user": "root", "password": "none", "screen": "console", "verified": "synthetic"}
        });
        std::fs::create_dir_all(cache.join("disks")).unwrap();
        std::fs::write(
            cache.join("disks/index.json"),
            serde_json::json!({"format": 1, "disks": [disk]}).to_string(),
        )
        .unwrap();
        let core = Core::new(config, vec![engine], None).unwrap();
        core.set_android_memory_info(AndroidHostMemory {
            total_bytes: 3 << 30,
            available_bytes: 3 << 30,
            low_memory: false,
        });
        let mut offered = core.catalogue().unwrap();
        offered.retain(|offer| offer.product == product);
        let [offer] = &offered[..] else {
            panic!("expected one {label}");
        };
        assert_eq!(offer.product_label, label);
        assert_eq!(core.suggested_machine_name(&offer.product), listed);
        assert_eq!((offer.nodes, offer.cpus), (nodes, 2 * nodes));
        assert_eq!(offer.memory_accepted_mib, [2048]);
        assert_eq!(offer.firmware, FirmwareSource::Downloaded);
        assert!(!offer.runs_irix && !offer.has_display);
        assert_eq!(
            offer.memory_choices[0].problem.as_deref(),
            Some("Needs more memory than this device has")
        );
        let media = core.new_machine_media(false).unwrap();
        let ready = media
            .offerings
            .iter()
            .find(|entry| entry.offering == offer.id)
            .unwrap();
        assert_eq!(
            ready.disks[0].login_hint.as_deref(),
            Some("At the console, sign in as root. The disk came with no password.")
        );
    }

    #[test]
    fn new_machine_makes_the_prism_without_a_screen() {
        let engine = Arc::new(FakeEngine::second("qemu", |machines| {
            let mut machine = machines.machines[0].clone();
            machine.name = "prism".into();
            machine.target = "ia64".into();
            machines.machines.push(machine);
            let mut build = machines.builds[0].clone();
            (build.nodes, build.cpus) = (2, 4);
            build.id = "prism.2-2".parse().unwrap();
            build.product = "prism".into();
            build.target = "ia64".into();
            build.memory.accepted = vec![2048];
            build.memory.default = 2048;
            build.graphics = Some(
                serde_json::from_str(
                    r#"{"max-pipes":1,"headless":true,"slots":[{"name":"g1","description":"Graphics","placement":[{"name":"slot","value":"g1"}],"default":{"family":"voyager","product":"x3","settings":[]},"changeable":true,"families":[{"family":"voyager","device":"sgi-voyager","products":[{"product":"x3","description":"FireGL X3-256","fidelity":"high","settings":[]}]}]}]}"#,
                )
                .unwrap(),
            );
            build.firmware = vec![origami_machine::describe::Firmware {
                name: "boot-prom".into(),
                kind: "snprom".into(),
                size: Some(6 * 1024 * 1024),
                required: true,
                property: None,
            }];
            machines.builds.push(build);
        }));
        let root = tempfile::tempdir().unwrap();
        let config = Config::new(root.path().join("library"));
        let core = Core::new(config, vec![engine], None).unwrap();
        let mut offered = core.catalogue().unwrap();
        offered.retain(|offer| offer.product == "prism");
        let [offer] = &offered[..] else {
            panic!("expected one Prism");
        };
        assert!(!offer.has_display && !offer.runs_irix);
        assert_eq!(
            offer.screen_note.as_deref(),
            Some("This machine has no screen in Origami yet. It runs Linux, not IRIX.")
        );
        let operation = core
            .create_machine(CreateRequest {
                name: "prism".into(),
                offering: offer.id.clone(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            operation.wait(Some(std::time::Duration::from_secs(5))),
            super::super::OperationState::Succeeded
        );
        let key = operation.result_machine().unwrap();
        assert!(!core.list_machines().unwrap()[0].has_display);
        let machine = core.open_machine(&key).unwrap();
        assert!(!machine.view().has_display);
        assert_eq!(
            machine.stage(super::super::Platform::Linux).tooltip,
            "This machine has no screen in Origami yet."
        );
    }

    #[test]
    fn managed_altix_refuses_a_manual_prom_before_fetch() {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("library");
        let cache = temp.path().join("cache");
        let mut config = Config::new(&library);
        config.cache_dir = Some(cache.clone());
        let core = Core::new(config, vec![engine()], None).unwrap();
        let local_prom = temp.path().join("synthetic.bin");
        std::fs::write(&local_prom, [0x5a; 16]).unwrap();

        let operation = core
            .create_machine(CreateRequest {
                name: "altix".into(),
                offering: "altix350.1".into(),
                engine: Some("qemu".into()),
                boot_prom: Some(local_prom),
                ..Default::default()
            })
            .unwrap();
        let super::super::OperationState::Failed(error) =
            operation.wait(Some(std::time::Duration::from_secs(5)))
        else {
            panic!("creation accepted an override for managed firmware");
        };
        assert_eq!(error.kind, ErrorKind::Invalid);
        assert!(error.to_string().contains("managed firmware"));
        assert!(!library.join("altix").exists());
        assert!(!cache.exists());
    }
}

#[cfg(test)]
mod firmware_source_tests {
    use super::{firmware_source, FirmwareSource};
    use crate::facade::{HostProfile, Platform};
    use serde_json::json;

    #[test]
    fn ia64_snprom_machines_report_downloaded_firmware_on_desktop_and_android() {
        let processor = json!({
            "id": "madison-1600-3m", "default": true, "cpu-type": "MADISON",
            "cpus-per-node": [2], "clock-hz": 1_600_000_000u64, "cache-mib": 3,
            "memory": {"accepted-mib": [2048], "default-mib": 2048},
        });
        let products = [
            ("altix330", vec![1]),
            ("altix350", vec![1]),
            ("prism", vec![2, 2]),
        ];
        let machines: Vec<_> = products
            .iter()
            .map(|(name, _)| {
                json!({
                    "name": name, "target": "ia64", "processors": [&processor],
                    "sizes": [], "usb-input": false, "hostid-source": "",
                })
            })
            .collect();
        let configurations: Vec<_> = products
            .iter()
            .map(|(name, population)| {
                json!({
                    "machine": name, "processor": "madison-1600-3m", "population": population,
                    "firmware": [{
                        "name": "boot-prom", "kind": "snprom", "required": true, "size": 6_291_456
                    }],
                })
            })
            .collect();
        let reply = json!({"machines": machines, "configurations": configurations});
        let described = origami_machine::Description::read("qemu", reply).unwrap();
        let profiles = [
            HostProfile::desktop(),
            HostProfile::for_platform(Platform::Macos),
            HostProfile::for_platform(Platform::Windows),
            HostProfile::android(),
        ];
        assert_eq!(described.builds.len(), products.len());
        for build in &described.builds {
            assert!(
                crate::create::undownloadable(&build.firmware).is_empty(),
                "{}",
                build.product
            );
            for profile in profiles {
                assert_eq!(
                    firmware_source(&profile, "qemu", build),
                    FirmwareSource::Downloaded,
                    "{} on {:?}",
                    build.product,
                    profile.platform
                );
            }
        }
    }
}
