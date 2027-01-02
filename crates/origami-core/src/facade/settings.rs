//! What a machine's file says, as plain data for a settings pane.

use super::network::NetworkSetting;
use crate::Loaded;
use origami_machine::{serial, shares, PortForward, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipeSetting {
    pub slot: String,
    pub product: String,
    pub family: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveSetting {
    pub name: String,
    /// `disk`, `cdrom` or `tape`.
    pub kind: String,
    pub bus: u32,
    pub target: u32,
    pub image: String,
    pub read_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareSetting {
    pub name: String,
    pub host_dir: String,
    /// What to run as root in the guest to mount it; empty when `mount_problem` says why not.
    pub mount_lines: Vec<String>,
    pub mount_problem: Option<String>,
    /// Whether the problem is fixed by an address for shared folders in the Network settings.
    pub needs_address: bool,
}

/// Whether this machine's guest OS supports shared folders, and the note to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharesPolicy {
    pub can_add: bool,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsolePortSetting {
    pub name: String,
    /// What a picker shows, the same in every app, with the default marked.
    pub label: String,
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MachineSettings {
    pub nodes: u32,
    /// The processor module and its part, such as `R12000`. Fixed at creation.
    pub processor: String,
    pub processor_part: String,
    pub cpus_per_node: u32,
    /// The CPU counts per node the machine takes with its processor module.
    pub cpus_per_node_allowed: Vec<u32>,
    pub memory_per_node_mib: u32,
    pub memory_allowed_mib: Vec<u32>,
    /// Each allowed memory size and whether this host can run it beside what runs now.
    pub memory_choices: Vec<super::MemoryChoice>,
    pub pipes: Vec<PipeSetting>,
    pub drives: Vec<DriveSetting>,
    /// The first free place for a disk added in Settings, on any SCSI bus.
    pub disk_target: Option<crate::ScsiAddress>,
    /// The last free target of a bus, for a CD-ROM, so disks keep the low numbers.
    pub cd_target: Option<crate::ScsiAddress>,
    /// Whether the machine has a network card. Without one a pane shows only
    /// [`UiString::MachineHasNoNetwork`](super::UiString::MachineHasNoNetwork).
    pub has_network: bool,
    pub network: NetworkSetting,
    pub forwards: Vec<PortForward>,
    pub shares: Vec<ShareSetting>,
    pub shares_policy: SharesPolicy,
    /// The serial line in use: the file's choice, else the machine's default.
    pub console_port: String,
    pub console_ports: Vec<ConsolePortSetting>,
    /// Whether the machine draws on the host GPU; None where no board it
    /// has can, so a pane shows
    /// [`UiString::GpuAcceleratedGraphics`](super::UiString::GpuAcceleratedGraphics) only for Some.
    pub host_gpu: Option<bool>,
}

/// One row of the Drives list: its title and what is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveRow {
    /// The drive's name in the machine file, for `DetachDrive`.
    pub name: String,
    /// `System disk`, `Disk 2`, `CD drive` or `Tape drive`.
    pub title: String,
    /// The file, its size, the OS on it when known, and `changes kept apart`.
    pub caption: String,
    /// A CD drive that Eject is offered for.
    pub can_eject: bool,
}

/// What one engine makes of a machine, as its settings show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineRow {
    pub id: String,
    pub name: String,
    /// Whether the machine is on it now.
    pub current: bool,
    /// Whether a person may pick it as it is.
    pub selectable: bool,
    /// Why it cannot run the machine, else what it leaves out or replaces.
    pub notes: Vec<String>,
    /// The parts to pass to [`start_on`](super::Machine::start_on) once the
    /// person accepts the engine's own; empty where that is not needed or not enough.
    pub stand_ins: Vec<Named>,
    /// The drives to pass to [`fold_and_move`](super::Machine::fold_and_move)
    /// once the person agrees; empty where that is not needed or not enough.
    /// The engine the machine is on has some where it does not see their changes.
    pub drives: Vec<Named>,
    /// What the button that copies `drives` says.
    pub copy_label: String,
}

/// Something with an id, and the title a person knows it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub id: String,
    pub title: String,
}

impl EngineRow {
    pub(super) fn new(option: crate::EngineOption, drives: &[Named]) -> Self {
        let part = |id: String| Named {
            title: origami_machine::describe::part_name(&id),
            id,
        };
        let folded = option.drives_to_fold();
        let copy = match option.remembered {
            true => super::UiString::CopyTheDisks,
            false => super::UiString::CopyTheDisksAndMove,
        };
        let drives = drives.iter().filter(|drive| folded.contains(&drive.id));
        Self {
            name: super::engine_name(&option.engine),
            current: option.remembered,
            selectable: option.selectable(),
            notes: option.notes(),
            stand_ins: option.stand_ins_needed().into_iter().map(part).collect(),
            drives: drives.cloned().collect(),
            copy_label: copy.text().into(),
            id: option.engine,
        }
    }
}

/// The rows for `file`'s drives. Blocking: it opens each image for its size
/// and, when `read`, for the OS on it, which a running machine's disks must not get.
pub(crate) fn drive_rows(
    dir: &std::path::Path,
    file: &origami_machine::MachineFile,
    read: bool,
) -> Vec<DriveRow> {
    file.drive
        .iter()
        .map(|d| {
            let image = origami_machine::resolve(dir, &d.image);
            let mut parts = vec![image
                .file_name()
                .map_or_else(|| d.image.clone(), |n| n.to_string_lossy().into_owned())];
            if d.image.is_empty() && d.kind == "cdrom" {
                // Joined to the machine's folder, no image would name the folder.
                parts = vec!["Empty".into()];
            } else if let Ok(bytes) = std::fs::metadata(&image).map(|m| m.len()) {
                parts.push(super::size_label(super::disks::guest_size(&image, bytes)));
            }
            if d.kind == "disk" {
                let os = super::disks::cached_label(&image)
                    .or_else(|| read.then(|| super::disks::label(&image).ok()).flatten());
                parts.extend(os.and_then(super::disks::recognised));
            }
            if d.overlay {
                parts.push("changes kept apart".into());
            }
            if crate::inspect::lost_cd(dir, d) && !d.image.is_empty() {
                parts.push("file not found".into());
            }
            DriveRow {
                name: d.name.clone(),
                title: drive_title(file, d),
                caption: parts.join(", "),
                can_eject: false,
            }
        })
        .collect()
}

/// What a person knows one of `file`'s drives by.
pub(crate) fn drive_title(
    file: &origami_machine::MachineFile,
    drive: &origami_machine::Drive,
) -> String {
    let system = super::core::system_drive(file).map(|d| &d.name);
    let other = |d: &&origami_machine::Drive| {
        !matches!(d.kind.as_str(), "cdrom" | "tape") && Some(&d.name) != system
    };
    match drive.kind.as_str() {
        "cdrom" => "CD drive".into(),
        "tape" => "Tape drive".into(),
        _ if Some(&drive.name) == system => "System disk".into(),
        _ => {
            let before = file.drive.iter().filter(other);
            let before = before.take_while(|d| d.name != drive.name).count();
            format!("Disk {}", before + 2)
        }
    }
}

/// What the startup line says: `Screen` or `Console`, after
/// [`UiString::StartupMessagesOn`](super::UiString::StartupMessagesOn).
pub fn startup_value(console: super::BootConsole) -> &'static str {
    match console {
        super::BootConsole::Screen => "Screen",
        super::BootConsole::Serial => "Console",
    }
}

fn port_label(name: &str) -> String {
    if let Some((at, own)) = name.split_once('/') {
        return format!("{at} {}", port_label(own));
    }
    match name {
        "l1" => "L1 system controller",
        "ioc3_a" => "Serial port A (IOC3)",
        "ioc3_b" => "Serial port B (IOC3)",
        other => other,
    }
    .into()
}

/// The free places on the first bus that has any, of those `suits` takes.
fn free_targets(
    file: &origami_machine::MachineFile,
    offer: &origami_machine::Build,
    suits: impl Fn(&origami_machine::ScsiBus) -> bool,
) -> Vec<crate::ScsiAddress> {
    let used = |bus, target| {
        file.drive
            .iter()
            .any(|d| (d.bus, d.target) == (bus, target))
    };
    (0..)
        .zip(&offer.scsi_buses)
        .filter(|(_, b)| suits(b))
        .map(|(bus, b)| {
            let free = b.targets.iter().filter(|t| !used(bus, **t));
            free.map(|&target| crate::ScsiAddress { bus, target })
                .collect::<Vec<_>>()
        })
        .find(|free| !free.is_empty())
        .unwrap_or_default()
}

fn detected_guest_os(label: Option<&str>) -> Option<shares::GuestOs> {
    let label = label?;
    if label.starts_with("IRIX") {
        Some(shares::GuestOs::Irix)
    } else if label.starts_with("Linux") {
        Some(shares::GuestOs::Linux)
    } else if label.starts_with("Windows") {
        Some(shares::GuestOs::Windows)
    } else {
        None
    }
}

pub(crate) fn shares_guest_os(
    dir: &std::path::Path,
    file: &origami_machine::MachineFile,
    read_disk: bool,
) -> shares::GuestOs {
    let label = super::core::system_drive(file).and_then(|d| {
        let image = origami_machine::resolve(dir, &d.image);
        super::disks::cached_label(&image)
            .or_else(|| {
                read_disk
                    .then(|| super::disks::label(&image).ok())
                    .flatten()
            })
            .or_else(|| {
                (!read_disk)
                    .then(|| super::disks::last_label(&image))
                    .flatten()
            })
    });
    shares::resolve_guest_os(&file.machine.product, detected_guest_os(label.as_deref()))
}

pub(crate) fn shares_policy_for(guest: shares::GuestOs) -> SharesPolicy {
    match guest {
        shares::GuestOs::Irix => SharesPolicy {
            can_add: true,
            note: super::UiString::RunTheseAsRootIn.text().into(),
        },
        shares::GuestOs::Linux => SharesPolicy {
            can_add: true,
            note: "Run these as root in Linux once it is up with NFS client support installed. Files you write land on this computer as you.".into(),
        },
        shares::GuestOs::Windows => SharesPolicy {
            can_add: false,
            note: shares::WINDOWS_UNSUPPORTED.into(),
        },
    }
}

fn share_setting(
    file: &origami_machine::MachineFile,
    share: &origami_machine::Share,
    guest: shares::GuestOs,
) -> ShareSetting {
    if guest == shares::GuestOs::Windows {
        return ShareSetting {
            name: share.name.clone(),
            host_dir: share.path.to_string_lossy().into_owned(),
            mount_lines: vec![],
            mount_problem: Some(shares::WINDOWS_UNSUPPORTED.into()),
            needs_address: false,
        };
    }
    let bridged = matches!(file.network.mode.as_str(), "tap" | "vmnet");
    let needs_address = bridged && file.network.share_address.is_none();
    let problem = |text: &str| (vec![], Some(text.to_string()));
    let (mount_lines, mount_problem) = match shares::mount_lines_for(file, share, guest) {
        Ok(lines) => (lines.to_vec(), None),
        Err(_) if file.network.mode == "none" => {
            problem("Turn the network on to use shared folders.")
        }
        Err(_) if needs_address => problem("Set an address for shared folders in Network."),
        Err(error) => problem(&error.to_string()),
    };
    ShareSetting {
        name: share.name.clone(),
        host_dir: share.path.to_string_lossy().into_owned(),
        mount_lines,
        mount_problem,
        needs_address,
    }
}

/// Refuses a share name the guest cannot type, in the core's words.
pub fn check_share_name(name: &str) -> super::CoreResult<()> {
    shares::check_name(name).map_err(|error| {
        super::CoreError::new(
            super::ErrorKind::Invalid,
            "Use letters, digits, hyphens and underscores.",
        )
        .with_detail(error.to_string())
    })
}

/// The share name the guest would see for the host folder `dir`: its own
/// name with what a share name refuses turned into hyphens.
pub fn suggest_share_name(dir: &str) -> String {
    let leaf = dir
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("");
    let clean: String = leaf
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let clean: String = clean.trim_start_matches('.').chars().take(64).collect();
    if clean.is_empty() {
        "share".into()
    } else {
        clean
    }
}

pub(crate) fn read_for(loaded: &Loaded, read_disk: bool) -> Result<MachineSettings> {
    let (file, offer) = (&loaded.file, loaded.build()?);
    let guest = shares_guest_os(&loaded.dir, file, read_disk);
    Ok(MachineSettings {
        nodes: offer.nodes,
        processor: offer.processor.id.clone(),
        processor_part: offer.processor.part.clone(),
        cpus_per_node: file.machine.cpus_per_node(),
        cpus_per_node_allowed: crate::change::cpu_counts(&loaded.machines, &offer),
        memory_per_node_mib: file
            .machine
            .memory_per_node
            .trim_end_matches("MiB")
            .parse()
            .unwrap_or(0),
        memory_allowed_mib: offer.memory.accepted.clone(),
        memory_choices: vec![],
        pipes: file
            .pipe
            .iter()
            .map(|p| PipeSetting {
                slot: p.slot.clone(),
                product: p.product.clone(),
                family: p.family.clone(),
            })
            .collect(),
        drives: file
            .drive
            .iter()
            .map(|d| DriveSetting {
                name: d.name.clone(),
                kind: d.kind.clone(),
                bus: d.bus,
                target: d.target,
                image: d.image.clone(),
                read_only: d.read_only,
            })
            .collect(),
        disk_target: free_targets(file, &offer, |_| true).first().copied(),
        cd_target: free_targets(file, &offer, |b| b.kind != "fc-loop")
            .last()
            .copied(),
        has_network: !offer.networks.is_empty(),
        network: NetworkSetting::read(file, &offer)?,
        forwards: file.network.forward.clone(),
        shares: file
            .share
            .iter()
            .map(|s| share_setting(file, s, guest))
            .collect(),
        shares_policy: shares_policy_for(guest),
        console_port: match &file.machine.console {
            Some(port) => port.clone(),
            None => serial::default_console(&offer)?.into(),
        },
        console_ports: serial::console_choices(&offer)
            .into_iter()
            .map(|p| ConsolePortSetting {
                label: match p.primary {
                    true => format!("{} (default)", port_label(&p.name)),
                    false => port_label(&p.name),
                },
                name: p.name,
                is_default: p.primary,
            })
            .collect(),
        host_gpu: crate::change::host_gpu_offered(&offer, file).then(|| file.engine.host_gpu()),
    })
}
