//! Renaming and cloning a machine. A machine is named by its folder, and both
//! keep the paths recorded inside that folder pointing into it.

use crate::facade::{name_problem, CreationStage, STAGE_MARKER};
use crate::report::{Kind, Report};
use origami_engine::Engine;
#[cfg(unix)]
use origami_machine::protected_media::BaseIdentity;
use origami_machine::{control, mac, read_machine, write_machine, MachineFile, Result};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const TRANSIENT_STATE: &[&str] = &[
    "console-attached",
    "display.sock",
    "exit.json",
    "interrupted.json",
    "iris-launch.toml",
    "machine.lock",
    "run.json",
    "run.json.tmp",
    "runner.pid",
    "start-cancelled",
    "stop-request",
    "stopping",
];

/// Why `name` cannot be the name of a machine in the folder `parent`, in
/// words for a person. `machine` is the one being renamed, which holds its own.
pub(crate) fn new_name_problem(
    parent: &Path,
    name: &str,
    machine: Option<&Path>,
) -> Option<String> {
    if let Some(problem) = name_problem(name, cfg!(windows)) {
        return Some(problem.to_owned());
    }
    if name.len() > 200 {
        return Some("Use a shorter name.".into());
    }
    let taken = parent.join(name);
    (fs::symlink_metadata(&taken).is_ok() && !machine.is_some_and(|m| same_entry(m, &taken)))
        .then(|| format!("A machine named {name} already exists. Choose another name."))
}

/// Whether two paths are one directory entry: a case-only rename on a
/// filesystem that ignores case.
fn same_entry(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        matches!((fs::symlink_metadata(a), fs::symlink_metadata(b)),
            (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino())
    }
    #[cfg(not(unix))]
    {
        matches!((dunce::canonicalize(a), dunce::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
    }
}

/// The name offered for a copy of `name`: the first one free in `parent`.
pub(crate) fn copy_name(parent: &Path, name: &str) -> String {
    let mut copy = format!("{name} copy");
    let mut n = 2;
    while fs::symlink_metadata(parent.join(&copy)).is_ok() {
        copy = format!("{name} copy {n}");
        n += 1;
    }
    copy
}

/// The names of the machines beside `folder` that use a disk kept in it.
fn users_of(folder: &Path) -> Vec<String> {
    let Ok(folder) = dunce::canonicalize(folder) else {
        return Vec::new();
    };
    let entries = folder.parent().map(fs::read_dir);
    let mut names: Vec<String> = entries
        .into_iter()
        .flatten()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|dir| dunce::canonicalize(dir).is_ok_and(|real| real != folder))
        .filter(|dir| {
            read_machine(dir).is_ok_and(|file| {
                file.drive.iter().any(|drive| {
                    dunce::canonicalize(origami_machine::resolve(dir, &drive.image))
                        .is_ok_and(|image| image.starts_with(&folder))
                })
            })
        })
        .filter_map(|dir| Some(dir.file_name()?.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names
}

/// What a rename of the machine at `dir` would break, in words for a person.
pub fn rename_warning(dir: &Path) -> Option<String> {
    // A library entry that links elsewhere is renamed alone; nothing moves.
    if fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return None;
    }
    let users = users_of(dir);
    let (uses, them) = match users.len() {
        0 => return None,
        1 => ("uses", "it"),
        _ => ("use", "them"),
    };
    Some(format!(
        "{} {uses} a disk kept in this machine's folder. After a rename, choose that disk again before starting {them}.",
        users.join(", ")
    ))
}

/// Rename the stopped machine whose folder is `dir`, keeping it in the same
/// parent folder. Returns the new folder.
pub fn rename_machine(dir: &Path, name: &str) -> Result<PathBuf> {
    // `.` and a trailing slash still name the folder.
    let dir: PathBuf = match dir.file_name() {
        Some(_) => dir.components().collect(),
        None => dunce::canonicalize(dir)?,
    };
    let dir = dir.as_path();
    if !dir.join("machine.toml").is_file() {
        return Err(format!("missing machine.toml in {}", dir.display()).into());
    }
    let old_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let parent = dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if name == old_name {
        return Ok(dir.to_path_buf());
    }
    if let Some(problem) = new_name_problem(parent, name, Some(dir)) {
        return Err(problem.into());
    }
    let new = parent.join(name);
    let src = dunce::canonicalize(dir)?;
    let lock = control::lock_for_edit(&src, "renaming it")?;
    // Windows will not move a folder that holds an open file.
    #[cfg(windows)]
    drop(lock);
    // A library entry that links elsewhere is renamed alone; its folder stays.
    let linked = fs::symlink_metadata(dir)?.file_type().is_symlink();
    if !linked {
        relative_drives(&src)?;
    }
    fs::rename(dir, &new)?;
    if !linked {
        if let Err(error) = move_recorded_paths(&new, &src) {
            if let Err(back) = fs::rename(&new, dir) {
                return Err(format!(
                    "{error}. The machine is now at {} and could not be moved back: {back}",
                    new.display()
                )
                .into());
            }
            return Err(error);
        }
    }
    #[cfg(not(windows))]
    drop(lock);
    sync_dir(parent);
    Ok(new)
}

/// Name the disks inside `dir` relative to it, which holds before a move and
/// after. Saved changes over them are repointed at the next start.
fn relative_drives(dir: &Path) -> Result<()> {
    // An unreadable file has no paths this release can rewrite.
    let Ok(mut file) = read_machine(dir) else {
        return Ok(());
    };
    let mut dirty = false;
    for drive in &mut file.drive {
        let path = Path::new(&drive.image);
        if !path.is_absolute() {
            continue;
        }
        let real = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Ok(rel) = path.strip_prefix(dir).or_else(|_| real.strip_prefix(dir)) {
            drive.image = rel_slash(rel);
            dirty = true;
        }
    }
    // The other paths are matched by spelling once the old folder is gone.
    dirty |= move_host_paths(&mut file, &|path| inside(dir, &[], path), dir);
    if dirty {
        write_machine(dir, &file)?;
    }
    Ok(())
}

/// Rewrite the other paths the machine now at `new` recorded under `old`.
fn move_recorded_paths(new: &Path, old: &Path) -> Result<()> {
    let new = dunce::canonicalize(new)?;
    let Ok(mut file) = read_machine(&new) else {
        return Ok(());
    };
    if move_host_paths(&mut file, &|path| inside(old, &[], path), &new) {
        write_machine(&new, &file)?;
    }
    Ok(())
}

/// Where `path` is inside the machine folder `src`, or inside a folder it links
/// to: `links` holds each target and where the link is.
fn inside(src: &Path, links: &[(PathBuf, PathBuf)], path: &Path) -> Option<PathBuf> {
    inside_as_spelt(src, links, path).or_else(|| inside_as_spelt(src, links, &resolved(path)?))
}

/// An absolute `path` with the links in it followed. A socket need not exist
/// yet, so then its folder is what is followed.
fn resolved(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    dunce::canonicalize(path).ok().or_else(|| {
        let folder = dunce::canonicalize(path.parent()?).ok()?;
        Some(folder.join(path.file_name()?))
    })
}

fn inside_as_spelt(src: &Path, links: &[(PathBuf, PathBuf)], path: &Path) -> Option<PathBuf> {
    if let Ok(rel) = path.strip_prefix(src) {
        return Some(rel.to_path_buf());
    }
    links.iter().find_map(|(target, link)| {
        let rel = path.strip_prefix(target).ok()?;
        Some(if rel.as_os_str().is_empty() {
            link.clone()
        } else {
            link.join(rel)
        })
    })
}

/// Move the share folders, port sockets and input files that are `inside` the
/// machine to the same places under `new`.
fn move_host_paths(
    file: &mut MachineFile,
    inside: &dyn Fn(&Path) -> Option<PathBuf>,
    new: &Path,
) -> bool {
    let mut moved = false;
    for share in &mut file.share {
        if let Some(to) = inside(&share.path).map(|rel| new.join(rel)) {
            moved |= to != share.path;
            share.path = to;
        }
    }
    let sockets = file.port.iter_mut().map(|port| &mut port.socket);
    for value in sockets.chain(file.machine.inputs.values_mut()) {
        let (prefix, path) = match value.strip_prefix("unix:") {
            Some(path) => ("unix:", path),
            None => ("", value.as_str()),
        };
        if let Some(rel) = inside(Path::new(path)) {
            let to = format!("{prefix}{}", new.join(rel).to_string_lossy());
            moved |= to != *value;
            *value = to;
        }
    }
    moved
}

/// What the caller of a clone chooses and hears.
pub(crate) struct CloneOptions<'a> {
    pub keep_mac: bool,
    /// Bytes copied so far, of how many.
    pub progress: &'a dyn Fn(u64, u64),
    pub cancelled: &'a dyn Fn() -> bool,
}

/// Clone a stopped machine from `src` into a new standalone directory `dst`.
pub fn clone_machine(
    engine: &dyn Engine,
    src: &Path,
    dst: &Path,
    keep_mac: bool,
) -> Result<Report> {
    let options = CloneOptions {
        keep_mac,
        progress: &|_, _| {},
        cancelled: &|| false,
    };
    clone_machine_with(engine, src, dst, &options)
}

pub(crate) fn clone_machine_with(
    engine: &dyn Engine,
    src: &Path,
    dst: &Path,
    options: &CloneOptions,
) -> Result<Report> {
    let src = dunce::canonicalize(src)?;
    if !src.join("machine.toml").is_file() {
        return Err(format!("missing machine.toml in {}", src.display()).into());
    }
    // Held for the whole copy, so the machine cannot start under it.
    let _lock = control::lock_for_edit(&src, "cloning it")?;
    match fs::symlink_metadata(dst) {
        Ok(_) => return Err(format!("destination already exists: {}", dst.display()).into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    origami_machine::peripherals::check_number_files(&src, &read_machine(&src)?)?;
    let name = dst
        .file_name()
        .ok_or_else(|| format!("invalid destination path: {}", dst.display()))?;
    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let parent = dunce::canonicalize(parent)?;
    let final_dst = parent.join(name);
    if final_dst.starts_with(&src) {
        return Err("destination cannot be inside the source machine directory".into());
    }

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let stage = parent.join(format!(
        ".origami-create-clone-{}-{nanos}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    // Hidden from the library, and removed on drop or at the next start.
    let mut guard = CreationStage::reserve(&stage)?;

    let mut file = read_machine(&src)?;
    let mut links = Vec::new();
    let tree = tree_size(
        &src,
        Path::new(""),
        false,
        &mut vec![src.clone()],
        &mut links,
    )?;
    // Only the private overlays of Unix keep guest writes apart from a base.
    let mut outside = outside_disks(&src, &file, &links, cfg!(unix))?;
    let originals = drive_files(&src, &file);
    for disk in &originals {
        if inside(&src, &links, disk).is_some() || outside.iter().any(|d| d.real == *disk) {
            check_backing(&src, &links, disk)?;
        }
    }
    let mut copy = Copier {
        done: 0,
        total: tree + outside.iter().map(|d| d.bytes).sum::<u64>(),
        reflinked: 0,
        copied: 0,
        options,
    };
    copy.tree(&src, &stage, false, &mut vec![src.clone()])?;

    // Where each disk the clone now holds came from, relative to its folder.
    let mut held = HashMap::new();
    for disk in &mut outside {
        let rel = copy.outside_disk(&stage, disk)?;
        for index in &disk.drives {
            file.drive[*index].image = rel_slash(&rel);
        }
        held.insert(disk.real.clone(), rel);
    }
    let mut drive_paths = Vec::new();
    for drive in &mut file.drive {
        let p = Path::new(&drive.image);
        // `src` is resolved, but the file may name the disk through a symlink.
        let real = dunce::canonicalize(origami_machine::resolve(&src, &drive.image))
            .unwrap_or_else(|_| p.to_path_buf());
        if p.is_absolute() {
            let rel = inside(&src, &links, p).or_else(|| inside(&src, &links, &real));
            if let Some(rel) = rel {
                drive.image = rel_slash(&rel);
            }
        } else if !stage.join(p).exists() && real.is_file() {
            // A link the copy could not recreate: name the shared disk itself.
            drive.image = real.to_string_lossy().into_owned();
        }
        drive_paths.push(drive.image.clone());
    }

    // Where a file of the original is in the clone.
    let place = |path: &Path| inside(&src, &links, path).or_else(|| held.get(path).cloned());
    rebind_overlays_and_receipts(
        engine,
        &place,
        &stage,
        &final_dst,
        &drive_paths,
        &originals,
        options,
    )?;

    // Two running machines cannot listen on one host port, socket or address.
    let mut left_out = Vec::new();
    if !file.network.forward.is_empty() {
        file.network.forward.clear();
        left_out
            .push("The clone has no port forwards, which two machines cannot share.".to_string());
    }
    let before = file.port.len();
    file.port
        .retain(|port| own_socket(&port.socket, &src, &links));
    if file.port.len() != before {
        left_out.push(
            "The clone has no TCP ports, or sockets outside its folder, which two machines cannot share."
                .to_string(),
        );
    }
    move_host_paths(&mut file, &|path| inside(&src, &links, path), &final_dst);
    if file.network.share_address.take().is_some() {
        // Shares on a bridged network need an address, so they go with it.
        let bridged = matches!(file.network.mode.as_str(), "tap" | "vmnet");
        left_out.push(if bridged && !file.share.is_empty() {
            file.share.clear();
            "The clone has no shared folders. Each machine needs its own address for them.".into()
        } else {
            "The clone has no address for shared folders. Give it one of its own before adding any."
                .into()
        });
    }

    let machines = engine.describe()?;
    let offer = &machines.build(&file.machine)?;
    let _emu_lock = origami_machine::emu_id::lock(&final_dst)?;
    if !options.keep_mac {
        let removed: Vec<_> = origami_machine::settings::IDENTITY
            .iter()
            .filter(|set| file.machine.inputs.remove(**set).is_some())
            .map(|set| match *set {
                "hostid" => "host ID",
                _ => "serial number",
            })
            .collect();
        if !removed.is_empty() {
            left_out.push(format!(
                "The clone has no {} override. Software licensed to the original's host ID, such as Flame, will not run in it.",
                removed.join(" or ")
            ));
        }
        file.identity = Some(mac::fresh_identity(
            &machines,
            &final_dst,
            offer,
            file.identity.as_ref(),
        )?);
    }
    write_machine(&stage, &file)?;

    origami_machine::validate(&machines, &stage, &file)?;
    if (options.cancelled)() {
        return Err(cancelled());
    }
    sync_dir(&stage);
    guard.publish(&stage, &final_dst)?;
    sync_dir(&parent);

    let mode = if copy.reflinked > 0 && copy.copied == 0 {
        "reflink"
    } else if copy.reflinked > 0 {
        "reflink+copy"
    } else {
        "copy"
    };
    let mut report = Report::one(format!(
        "cloned {} to {} ({mode})",
        src.display(),
        final_dst.display()
    ));
    for note in left_out {
        report.push(Kind::Note, note);
    }
    Ok(report)
}

fn cancelled() -> origami_machine::Error {
    io::Error::new(io::ErrorKind::Interrupted, "the clone was cancelled").into()
}

/// A disk outside the machine folder that the guest writes to, or writes beside.
struct OutsideDisk {
    real: PathBuf,
    /// The drives that name it.
    drives: Vec<usize>,
    /// The CHD diff beside it that takes the guest's writes.
    diff: Option<PathBuf>,
    bytes: u64,
}

/// The disks a clone needs its own copy of: those this machine's guest changes
/// that are kept outside its folder. One kept as a read-only base is shared.
fn outside_disks(
    src: &Path,
    file: &MachineFile,
    links: &[(PathBuf, PathBuf)],
    private_overlays: bool,
) -> Result<Vec<OutsideDisk>> {
    let mut found: Vec<OutsideDisk> = Vec::new();
    for (index, drive) in file.drive.iter().enumerate() {
        if drive.kind == "cdrom" || drive.read_only {
            continue;
        }
        let Ok(real) = dunce::canonicalize(origami_machine::resolve(src, &drive.image)) else {
            continue;
        };
        if inside(src, links, &real).is_some() || !real.is_file() {
            continue;
        }
        let diff = origami_machine::is_chd(&real)
            .then(|| suffixed(&real, ".diff.chd"))
            .filter(|diff| diff.is_file());
        if drive.overlay && diff.is_none() && private_overlays {
            continue;
        }
        if let Some(disk) = found.iter_mut().find(|d| d.real == real) {
            disk.drives.push(index);
            continue;
        }
        let mut bytes = fs::metadata(&real)?.len();
        if let Some(diff) = &diff {
            bytes += fs::metadata(diff)?.len();
        }
        found.push(OutsideDisk {
            real,
            drives: vec![index],
            diff,
            bytes,
        });
    }
    Ok(found)
}

/// The files the drives of the machine at `src` name.
fn drive_files(src: &Path, file: &MachineFile) -> Vec<PathBuf> {
    file.drive
        .iter()
        // An empty drive would resolve to the machine folder, which Windows cannot open.
        .filter(|d| !d.image.is_empty())
        .filter_map(|d| dunce::canonicalize(origami_machine::resolve(src, &d.image)).ok())
        .collect()
}

/// Whether a clone may keep this port: a socket that is its own.
fn own_socket(socket: &str, src: &Path, links: &[(PathBuf, PathBuf)]) -> bool {
    let path = socket.strip_prefix("unix:").unwrap_or(socket);
    if socket.starts_with("tcp:") || path.parse::<std::net::SocketAddr>().is_ok() {
        return false;
    }
    let path = Path::new(path);
    if path.is_absolute() {
        inside(src, links, path).is_some()
    } else {
        !path.components().any(|c| c == Component::ParentDir)
    }
}

/// The file a qcow2 image reads what it does not hold from, as written in it.
fn backing_name(path: &Path) -> io::Result<Option<String>> {
    let mut file = File::open(path)?;
    let mut head = [0u8; 20];
    if file.read_exact(&mut head).is_err() || head[..4] != *b"QFI\xfb" {
        return Ok(None);
    }
    let offset = u64::from_be_bytes(head[8..16].try_into().unwrap());
    let size = u32::from_be_bytes(head[16..20].try_into().unwrap());
    // The format allows no longer a name.
    if offset == 0 || size == 0 || size > 1023 {
        return Ok(None);
    }
    let mut name = vec![0; size as usize];
    file.seek(io::SeekFrom::Start(offset))?;
    file.read_exact(&mut name)?;
    Ok(Some(String::from_utf8_lossy(&name).into_owned()))
}

/// Refuse a disk whose copy would read the wrong file, or the original's.
fn check_backing(src: &Path, links: &[(PathBuf, PathBuf)], disk: &Path) -> Result<()> {
    let mut at = disk.to_path_buf();
    for _ in 0..32 {
        let Some(name) = backing_name(&at)? else {
            return Ok(());
        };
        let named = Path::new(&name);
        let folder = at.parent().unwrap_or(Path::new("."));
        let target = dunce::canonicalize(folder.join(named)).ok();
        let there = target.as_ref().and_then(|t| inside(src, links, t));
        let apart = if named.is_absolute() {
            // A file outside the machine stays where it is and is only read.
            if there.is_none() {
                return Ok(());
            }
            false
        } else {
            // Both must be copied, and keep their places beside each other.
            inside(src, links, &at)
                .zip(there)
                .is_some_and(|(here, there)| {
                    lexical(&here.parent().unwrap_or(Path::new("")).join(named)) == Some(there)
                })
        };
        let Some(target) = target.filter(|_| apart) else {
            return Err(format!(
                "This machine cannot be cloned: {} is built on {name}, and the clone could not keep a copy of its own. Make it a standalone disk image first.",
                disk.display()
            )
            .into());
        };
        at = target;
    }
    Err(format!(
        "the backing files of {} go round in a circle",
        disk.display()
    )
    .into())
}

/// `path` with its `..` steps taken, unless they leave where it starts.
fn lexical(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::CurDir => (),
            _ => return None,
        }
    }
    Some(out)
}

fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    name.into()
}

fn rel_slash(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The folders holding an overlay, and whether QEMU made it.
#[cfg(unix)]
fn overlay_folders(dir: &Path) -> Result<Vec<(PathBuf, bool)>> {
    let mut found = Vec::new();
    for (root, is_qemu) in [
        ("state/overlays", true),
        ("state/iris-overlays", false),
        ("state/disks", false),
    ] {
        let Ok(entries) = fs::read_dir(dir.join(root)) else {
            continue;
        };
        for entry in entries {
            let folder = entry?.path();
            if folder.join("base.json").is_file() {
                found.push((folder, is_qemu));
            }
        }
    }
    Ok(found)
}

#[cfg(unix)]
fn rebind_overlays_and_receipts(
    engine: &dyn Engine,
    place: &dyn Fn(&Path) -> Option<PathBuf>,
    stage: &Path,
    final_dst: &Path,
    drive_images: &[String],
    originals: &[PathBuf],
    options: &CloneOptions,
) -> Result<()> {
    origami_machine::protected_media::drop_empty_overlays(stage)?;
    let mut receipt_targets: HashSet<PathBuf> = HashSet::new();
    for image in drive_images {
        let p = Path::new(image);
        if p.is_absolute() {
            continue;
        }
        let mut comps = p.components();
        if comps.next() == Some(Component::Normal("drives".as_ref()))
            && comps.all(|c| matches!(c, Component::Normal(_)))
        {
            receipt_targets.insert(stage.join(p));
        }
    }

    let mut rebound_bases: HashSet<PathBuf> = HashSet::new();
    for (folder, is_qemu_overlay) in overlay_folders(stage)? {
        let meta_path = folder.join("base.json");
        let old: BaseIdentity = serde_json::from_slice(&fs::read(&meta_path)?)?;
        // A machine renamed and not started since records its base by the old name.
        let Some(rel) = place(&old.path).or_else(|| {
            originals
                .iter()
                .find(|disk| old.moved(disk).is_ok_and(|moved| moved.is_some()))
                .and_then(|disk| place(disk))
        }) else {
            continue;
        };
        let new_base = stage.join(&rel);
        if !new_base.is_file() {
            return Err(format!("missing cloned overlay base: {}", rel.display()).into());
        }
        let overlay = folder.join("disk.qcow2");
        let qemu = is_qemu_overlay && overlay.is_file();
        if qemu && !rel.starts_with("drives") {
            return Err(format!(
                "This machine cannot be cloned: its disk {} has saved changes and is not in its drives folder.",
                rel.display()
            )
            .into());
        }
        let rebound = old.rebind_copy_checked(&new_base, &final_dst.join(&rel), || {
            if (options.cancelled)() {
                return Err(cancelled());
            }
            Ok(())
        })?;
        if qemu {
            engine.rebind_imported_overlay(&overlay, &old.path, &new_base)?;
        }
        write_private_file(&meta_path, &serde_json::to_vec(&rebound)?)?;
        let _ = rebound.reissue_managed_receipt(stage, &new_base)?;
        rebound_bases.insert(new_base);
    }

    let receipt = stage.join("drives/.origami-base-receipt.json");
    if receipt.is_file() {
        let mut reissued = !rebound_bases.is_empty();
        for base in receipt_targets {
            if !rebound_bases.contains(&base) && base.is_file() {
                let identity = BaseIdentity::read(&base)?;
                reissued |= identity.reissue_managed_receipt(stage, &base)?;
            }
        }
        if !reissued {
            let _ = fs::remove_file(&receipt);
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn rebind_overlays_and_receipts(
    _engine: &dyn Engine,
    _place: &dyn Fn(&Path) -> Option<PathBuf>,
    _stage: &Path,
    _final_dst: &Path,
    _drive_images: &[String],
    _originals: &[PathBuf],
    _options: &CloneOptions,
) -> Result<()> {
    Ok(())
}

/// The folder a directory symlink leads to, unless it leads back to one
/// already being copied.
fn linked_folder(link: &Path, seen: &[PathBuf]) -> Option<PathBuf> {
    let target = dunce::canonicalize(link).ok()?;
    (target.is_dir() && !seen.iter().any(|s| s.starts_with(&target))).then_some(target)
}

/// The marker of an unfinished creation is not part of the machine.
fn left_behind(name: &std::ffi::OsStr, rel: &Path, is_state: bool) -> bool {
    (rel.as_os_str().is_empty() && name == STAGE_MARKER)
        || (is_state && name.to_str().is_some_and(|n| TRANSIENT_STATE.contains(&n)))
}

/// The bytes a copy of `src` takes, noting in `links` the folders it links to.
fn tree_size(
    src: &Path,
    rel: &Path,
    is_state: bool,
    seen: &mut Vec<PathBuf>,
    links: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<u64> {
    let mut bytes = 0;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if left_behind(&name, rel, is_state) {
            continue;
        }
        let ft = entry.file_type()?;
        // A link iris was given its disk through is made again at each start.
        let child_is_state = name == "state" || is_state;
        let child = rel.join(&name);
        if ft.is_dir() {
            bytes += tree_size(&entry.path(), &child, child_is_state, seen, links)?;
        } else if ft.is_file() {
            bytes += entry.metadata()?.len();
        } else if let Some(target) = linked_folder(&entry.path(), seen) {
            links.push((target.clone(), child.clone()));
            seen.push(target.clone());
            bytes += tree_size(&target, &child, child_is_state, seen, links)?;
            seen.pop();
        }
    }
    Ok(bytes)
}

struct Copier<'a> {
    done: u64,
    total: u64,
    reflinked: usize,
    copied: usize,
    options: &'a CloneOptions<'a>,
}

impl Copier<'_> {
    fn tree(
        &mut self,
        src: &Path,
        dst: &Path,
        is_state: bool,
        seen: &mut Vec<PathBuf>,
    ) -> Result<()> {
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let name = entry.file_name();
            // The new folder has a marker of its own.
            if (is_state && name.to_str().is_some_and(|n| TRANSIENT_STATE.contains(&n)))
                || (name == STAGE_MARKER && dst.join(&name).exists())
            {
                continue;
            }
            let from = entry.path();
            let to = dst.join(&name);
            let ft = fs::symlink_metadata(&from)?.file_type();
            // A link iris was given its disk through is made again at each start.
            let child_is_state = name == "state" || is_state;
            if ft.is_dir() {
                create_private_dir(&to)?;
                self.tree(&from, &to, child_is_state, seen)?;
                sync_dir(&to);
            } else if ft.is_file() {
                self.file(&from, &to)?;
                if is_state {
                    // Both engines may keep a copy of a clock's RAM, and the later one counts.
                    let time = fs::metadata(&from)?.modified()?;
                    let copy = OpenOptions::new().write(true).open(&to)?;
                    copy.set_modified(time)?;
                }
            } else if let Some(target) = linked_folder(&from, seen) {
                // A linked folder is copied: the guest writes to what is in it.
                create_private_dir(&to)?;
                seen.push(target.clone());
                self.tree(&target, &to, child_is_state, seen)?;
                seen.pop();
                sync_dir(&to);
            } else if ft.is_symlink() && !is_state {
                // A file kept elsewhere is shared, unless it is a disk the guest writes.
                #[cfg(unix)]
                if let Ok(target) = fs::canonicalize(&from) {
                    std::os::unix::fs::symlink(target, &to)?;
                }
            }
        }
        Ok(())
    }

    /// Copy `disk` into the machine folder `stage`; its path there.
    fn outside_disk(&mut self, stage: &Path, disk: &OutsideDisk) -> Result<PathBuf> {
        let name = disk.real.file_name().unwrap_or_default();
        let drives = Path::new("drives");
        match fs::create_dir(stage.join(drives)) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => (),
        }
        let mut rel = drives.join(name);
        let mut n = 2;
        while fs::symlink_metadata(stage.join(&rel)).is_ok() {
            // The tree copy left a link to this very disk: replace it.
            if dunce::canonicalize(stage.join(&rel)).is_ok_and(|real| real == disk.real) {
                fs::remove_file(stage.join(&rel))?;
                break;
            }
            rel = drives.join(format!("{n}-{}", name.to_string_lossy()));
            n += 1;
        }
        self.file(&disk.real, &stage.join(&rel))?;
        if let Some(diff) = &disk.diff {
            self.file(diff, &suffixed(&stage.join(&rel), ".diff.chd"))?;
        }
        Ok(rel)
    }

    fn file(&mut self, src: &Path, dst: &Path) -> Result<()> {
        let (start, total, options) = (self.done, self.total, self.options);
        let reflinked = clone_file(src, dst, &mut |bytes| {
            (options.progress)(start + bytes, total);
            !(options.cancelled)()
        })
        .map_err(|e| match e.kind() {
            io::ErrorKind::Interrupted => cancelled(),
            io::ErrorKind::StorageFull => {
                "There is not enough free space to clone the machine.".into()
            }
            _ => origami_machine::Error::from(e),
        })?;
        if reflinked {
            self.reflinked += 1;
        } else {
            self.copied += 1;
        }
        self.done += fs::metadata(dst)?.len();
        (options.progress)(self.done, total);
        Ok(())
    }
}

/// Copy `src` to `dst`, preferring an OS reflink. Returns true if reflinked.
/// `going` hears the bytes copied and stops the copy by returning false.
fn clone_file(src: &Path, dst: &Path, going: &mut dyn FnMut(u64) -> bool) -> io::Result<bool> {
    let stopped = || io::Error::from(io::ErrorKind::Interrupted);
    if !going(0) {
        return Err(stopped());
    }
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        if let (Ok(s), Ok(d)) = (
            CString::new(src.as_os_str().as_bytes()),
            CString::new(dst.as_os_str().as_bytes()),
        ) {
            // SAFETY: both pointers are NUL-terminated strings valid for the call.
            if unsafe { libc::clonefile(s.as_ptr(), d.as_ptr(), 0) } == 0 {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(dst, fs::Permissions::from_mode(0o600));
                }
                return Ok(true);
            }
        }
    }

    let mut input = File::open(src)?;
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut output = opts.open(dst)?;

    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        const FICLONE: libc::c_ulong = 0x4004_9409;
        // SAFETY: both descriptors are open regular files valid for the call.
        if unsafe { libc::ioctl(output.as_raw_fd(), FICLONE as _, input.as_raw_fd()) } == 0 {
            output.sync_all()?;
            return Ok(true);
        }
    }

    let mut buffer = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        // Disks are mostly empty: leave the zeros as holes.
        if buffer[..n].iter().all(|&b| b == 0) {
            output.seek(io::SeekFrom::Current(n as i64))?;
        } else {
            output.write_all(&buffer[..n])?;
        }
        done += n as u64;
        if !going(done) {
            return Err(stopped());
        }
    }
    output.set_len(done)?;
    output.sync_all()?;
    Ok(false)
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir(path)
    }
}

fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let written = write_and_rename(&tmp, path, bytes);
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

fn write_and_rename(tmp: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(tmp, path)
}

fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Ok(dir) = File::open(path) {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use origami_engine::fake::FakeEngine;
    use origami_machine::protected_media::ImportDigest;

    #[test]
    fn an_empty_drive_names_no_file_to_clone() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        let prom = root.path().join("prom.bin");
        fs::write(&prom, [0u8; 16]).unwrap();
        let engine = FakeEngine::new();
        let machines = engine.describe().unwrap();
        let (preset, _) = origami_machine::profiles::presets(&machines).remove(0);
        let mut spec = crate::MachineSpec::new(&src, &preset);
        spec.firmware.boot_prom = Some(prom);
        crate::create(&engine, &spec).unwrap();
        let mut file = read_machine(&src).unwrap();
        file.drive = vec![origami_machine::Drive {
            name: "cdrom".into(),
            kind: "cdrom".into(),
            bus: 0,
            target: 4,
            image: String::new(),
            read_only: true,
            overlay: false,
            vendor: None,
            product: None,
            serial: None,
            vendor_specific: None,
        }];
        assert_eq!(drive_files(&src, &file), Vec::<PathBuf>::new());
    }

    struct RebindEngine {
        inner: FakeEngine,
        rebound: std::sync::Mutex<Vec<(PathBuf, PathBuf, PathBuf)>>,
    }

    impl Engine for RebindEngine {
        fn info(&self) -> origami_engine::EngineInfo {
            self.inner.info()
        }
        fn describe(&self) -> Result<std::sync::Arc<origami_engine::Description>> {
            self.inner.describe()
        }
        fn firmware(
            &self,
            build: &origami_machine::Build,
            boot_prom: Option<&Path>,
            io_prom: Option<&Path>,
        ) -> Result<origami_machine::stores::FirmwareSet> {
            self.inner.firmware(build, boot_prom, io_prom)
        }
        fn validate(
            &self,
            m: &origami_machine::model::Machine,
            dir: &origami_machine::dir::MachineDir,
        ) -> origami_engine::Report {
            self.inner.validate(m, dir)
        }
        fn prepare_stores(
            &self,
            build: &origami_machine::Build,
            proms: &origami_machine::stores::FirmwareSet,
            state: &Path,
        ) -> Result<()> {
            self.inner.prepare_stores(build, proms, state)
        }
        fn create_disk(&self, stem: &Path, size_mib: u64) -> Result<PathBuf> {
            self.inner.create_disk(stem, size_mib)
        }
        fn plan(
            &self,
            m: &origami_machine::model::Machine,
            dir: &origami_machine::dir::MachineDir,
            w: &origami_engine::Wiring,
        ) -> Result<origami_engine::LaunchPlan> {
            self.inner.plan(m, dir, w)
        }
        fn launch(
            &self,
            plan: origami_engine::LaunchPlan,
            wake: origami_engine::Wake,
        ) -> Result<std::sync::Arc<dyn origami_engine::Session>> {
            self.inner.launch(plan, wake)
        }
        fn rebind_imported_overlay(
            &self,
            overlay: &Path,
            old_base: &Path,
            base: &Path,
        ) -> Result<()> {
            self.rebound.lock().unwrap().push((
                overlay.to_path_buf(),
                old_base.to_path_buf(),
                base.to_path_buf(),
            ));
            Ok(())
        }
    }

    /// A fake engine that takes overlays to a copy, as QEMU does.
    fn rebinding() -> RebindEngine {
        RebindEngine {
            inner: FakeEngine::new(),
            rebound: Default::default(),
        }
    }

    #[test]
    fn a_linked_disk_is_still_there_in_the_copy() {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = (root.path().join("src"), root.path().join("dst"));
        fs::create_dir_all(src.join("drives")).unwrap();
        fs::create_dir(&dst).unwrap();
        fs::write(root.path().join("big.raw"), b"irix").unwrap();
        std::os::unix::fs::symlink("../../big.raw", src.join("drives/disk.raw")).unwrap();
        let options = CloneOptions {
            keep_mac: false,
            progress: &|_, _| {},
            cancelled: &|| false,
        };
        let mut copy = Copier {
            done: 0,
            total: 4,
            reflinked: 0,
            copied: 0,
            options: &options,
        };
        copy.tree(&src, &dst, false, &mut vec![src.clone()])
            .unwrap();
        assert_eq!(fs::read(dst.join("drives/disk.raw")).unwrap(), b"irix");

        // The one an iris was given its disk through would name the source's.
        let disks = src.join("state/disks");
        fs::create_dir_all(&disks).unwrap();
        std::os::unix::fs::symlink(src.join("drives/disk.raw"), disks.join("disk-1.raw")).unwrap();
        fs::write(disks.join("disk-1.raw.overlay"), b"writes").unwrap();
        fs::remove_dir_all(&dst).unwrap();
        fs::create_dir(&dst).unwrap();
        copy.tree(&src, &dst, false, &mut vec![src.clone()])
            .unwrap();
        assert_eq!(fs::read_dir(dst.join("state/disks")).unwrap().count(), 1);
    }

    #[test]
    fn a_disk_named_through_a_symlink_becomes_the_clones_own() {
        let root = tempfile::tempdir().unwrap();
        let link = root.path().join("link");
        fs::create_dir(root.path().join("real")).unwrap();
        std::os::unix::fs::symlink(root.path().join("real"), &link).unwrap();
        let (src, dst) = (link.join("src"), link.join("dst"));
        let prom = root.path().join("prom.bin");
        fs::write(&prom, [0u8; 16]).unwrap();

        let engine = FakeEngine::new();
        let cat = engine.describe().unwrap();
        let (preset, _) = origami_machine::profiles::presets(&cat)
            .into_iter()
            .next()
            .unwrap();
        let mut spec = crate::MachineSpec::new(&src, &preset);
        spec.firmware.boot_prom = Some(prom);
        crate::create(&engine, &spec).unwrap();
        fs::create_dir_all(src.join("drives")).unwrap();
        let disk = src.join("drives/disk.raw");
        fs::write(&disk, [0u8; 4096]).unwrap();
        let mut file = read_machine(&src).unwrap();
        file.drive.push(origami_machine::Drive {
            name: "disk1".into(),
            kind: "disk".into(),
            bus: 0,
            target: 1,
            image: disk.to_string_lossy().into_owned(),
            read_only: false,
            overlay: false,
            vendor: None,
            product: None,
            serial: None,
            vendor_specific: None,
        });
        write_machine(&src, &file).unwrap();

        clone_machine(&engine, &src, &dst, false).unwrap();
        assert_eq!(
            read_machine(&dst).unwrap().drive[0].image,
            "drives/disk.raw"
        );
    }

    #[test]
    fn a_clone_uses_the_same_dongle_number_file() {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = (root.path().join("src"), root.path().join("dst"));
        let prom = root.path().join("prom.bin");
        fs::write(&prom, [0u8; 16]).unwrap();
        let engine = FakeEngine::new();
        let machines = engine.describe().unwrap();
        let (preset, _) = origami_machine::profiles::presets(&machines).remove(0);
        let mut spec = crate::MachineSpec::new(&src, &preset);
        spec.firmware.boot_prom = Some(prom);
        crate::create(&engine, &spec).unwrap();
        let mut file = read_machine(&src).unwrap();
        let mut number_in = |dir: &Path| {
            let number = dir.join("dongle-number");
            fs::write(&number, b"6502").unwrap();
            file.peripheral = vec![origami_machine::peripherals::Peripheral {
                line: "ttyS1".into(),
                devices: vec!["discreet-dongle".into()],
                options: Default::default(),
            }];
            file.number_file = vec![origami_machine::peripherals::NumberFile {
                line: "ttyS1".into(),
                number_file: number.display().to_string(),
            }];
            write_machine(&src, &file).unwrap();
            file.number_file.clone()
        };
        number_in(&src);
        let refused = clone_machine(&engine, &src, &dst, false).unwrap_err();
        assert!(refused.to_string().contains("outside the machine's folder"));
        fs::remove_file(src.join("dongle-number")).unwrap();
        let outside = number_in(root.path());
        clone_machine(&engine, &src, &dst, false).unwrap();
        assert_eq!(read_machine(&dst).unwrap().number_file, outside);
        assert!(!dst.join("dongle-number").exists());
    }

    #[test]
    fn clone_machine_rebinds_overlay_reissues_receipt_and_updates_mac() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        let dst = root.path().join("dst");
        let kept = root.path().join("kept");
        let prom = root.path().join("prom.bin");
        fs::write(&prom, [0u8; 16]).unwrap();

        let engine = RebindEngine {
            inner: FakeEngine::new(),
            rebound: Default::default(),
        };
        let cat = engine.describe().unwrap();
        let preset_name = origami_machine::profiles::presets(&cat)
            .into_iter()
            .next()
            .unwrap()
            .0;
        let mut spec = crate::MachineSpec::new(&src, &preset_name);
        spec.firmware.boot_prom = Some(prom);
        crate::create(&engine, &spec).unwrap();

        fs::create_dir_all(src.join("drives")).unwrap();
        let base = src.join("drives/disk.raw");
        let base_bytes = vec![0x42u8; 4096];
        fs::write(&base, &base_bytes).unwrap();
        let mut digest = ImportDigest::new();
        digest.update(&base_bytes);
        digest
            .finish(&src, &base, &fs::File::open(&base).unwrap())
            .unwrap();
        let mut file = read_machine(&src).unwrap();
        let old_mac = file.identity.as_ref().unwrap().mac.clone();
        file.drive.push(origami_machine::Drive {
            name: "disk1".into(),
            kind: "disk".into(),
            bus: 0,
            target: 1,
            image: base.to_string_lossy().into_owned(),
            read_only: false,
            overlay: true,
            vendor: Some("SGI".into()),
            product: Some("ST39103LC".into()),
            serial: Some("LS123".into()),
            vendor_specific: Some("SGI-1".into()),
        });
        write_machine(&src, &file).unwrap();

        let slot = src
            .join("state/overlays")
            .join(origami_machine::sha256_hex(b"0:1"));
        fs::create_dir_all(slot.parent().unwrap()).unwrap();
        create_private_dir(&slot).unwrap();
        let id = BaseIdentity::read(&base).unwrap();
        write_private_file(&slot.join("base.json"), &serde_json::to_vec(&id).unwrap()).unwrap();
        write_private_file(&slot.join("disk.qcow2"), b"overlay").unwrap();
        // The built-in iris records the image of a raw disk's saved writes here.
        let raw = src.join("state/disks/disk-1.raw.base");
        fs::create_dir_all(&raw).unwrap();
        fs::copy(slot.join("base.json"), raw.join("base.json")).unwrap();
        fs::write(src.join("state/disks/disk-1.raw.overlay"), b"raw writes").unwrap();

        // State files keep their modified time across copies (e.g. clock/NVRAM RAM).
        let chip = "state/nvram0-clock.raw";
        fs::write(src.join(chip), b"iris").unwrap();
        let saved = std::time::UNIX_EPOCH + std::time::Duration::from_secs(9);
        let file_of = |dir: &Path| fs::File::options().write(true).open(dir.join(chip));
        file_of(&src).unwrap().set_modified(saved).unwrap();

        // An overlay without guest data, whose image iris has written to since.
        let empty = src.join("state/overlays/empty");
        create_private_dir(&empty).unwrap();
        let mut qcow2 = [0; 80];
        qcow2[..4].copy_from_slice(b"QFI\xfb");
        (qcow2[39], qcow2[47]) = (1, 72);
        fs::write(empty.join("disk.qcow2"), qcow2).unwrap();
        let record = fs::read_to_string(slot.join("base.json")).unwrap();
        let old = record.replace(r#""sha256":""#, r#""sha256":"0"#);
        assert_ne!(old, record);
        fs::write(empty.join("base.json"), old).unwrap();

        // Clone with fresh MAC, then verify it survives removing src.
        clone_machine(&engine, &src, &dst, false).unwrap();
        let copied = file_of(&dst).unwrap().metadata().unwrap();
        assert_eq!(copied.modified().unwrap(), saved);
        assert_eq!(engine.rebound.lock().unwrap().len(), 1);
        assert!(!dst.join("state/overlays/empty").exists() && empty.exists());
        let cloned_file = read_machine(&dst).unwrap();
        assert_ne!(cloned_file.identity.as_ref().unwrap().mac, old_mac);
        file.drive[0].image = "drives/disk.raw".into();
        assert_eq!(cloned_file.drive, file.drive);

        // A header without a table says nothing of the guest's writes: keep and refuse.
        let torn = root.path().join("torn");
        qcow2[39] = 0;
        fs::write(empty.join("disk.qcow2"), qcow2).unwrap();
        let refused = clone_machine(&engine, &src, &torn, false).unwrap_err();
        assert!(refused.to_string().ends_with("identity"), "{refused}");
        assert!(!torn.exists());
        fs::remove_dir_all(&empty).unwrap();

        // Clone with --keep-mac preserves MAC and emu-id.
        clone_machine(&engine, &src, &kept, true).unwrap();
        assert_eq!(read_machine(&kept).unwrap().identity, file.identity);

        // Remove source and validate standalone clone.
        fs::remove_dir_all(&src).unwrap();
        let cat = engine.describe().unwrap();
        let dst_file = read_machine(&dst).unwrap();
        origami_machine::validate(&cat, &dst, &dst_file).unwrap();
        let dst_base = dst.join("drives/disk.raw");
        let dst_slot = dst
            .join("state/overlays")
            .join(origami_machine::sha256_hex(b"0:1"));
        for folder in [dst_slot, dst.join("state/disks/disk-1.raw.base")] {
            let rebound: BaseIdentity =
                serde_json::from_slice(&fs::read(folder.join("base.json")).unwrap()).unwrap();
            assert!(rebound.matches(&dst_base).unwrap());
        }
        assert_eq!(
            fs::read(dst.join("state/disks/disk-1.raw.overlay")).unwrap(),
            b"raw writes"
        );
        assert!(BaseIdentity::read_managed(&dst, &dst_base)
            .unwrap()
            .is_some());
    }

    /// A machine `octane` in a fresh library, with one disk at `image`.
    fn machine_with_disk(root: &Path, engine: &FakeEngine, image: &str, overlay: bool) -> PathBuf {
        let dir = root.join("octane");
        let prom = root.join("prom.bin");
        fs::write(&prom, [0u8; 16]).unwrap();
        let cat = engine.describe().unwrap();
        let (preset, _) = origami_machine::profiles::presets(&cat).remove(0);
        let mut spec = crate::MachineSpec::new(&dir, &preset);
        spec.firmware.boot_prom = Some(prom);
        crate::create(engine, &spec).unwrap();
        let disk = origami_machine::resolve(&dir, image);
        fs::create_dir_all(disk.parent().unwrap()).unwrap();
        fs::write(&disk, [7u8; 4096]).unwrap();
        let mut file = read_machine(&dir).unwrap();
        file.drive.push(origami_machine::Drive {
            name: "disk1".into(),
            kind: "disk".into(),
            bus: 0,
            target: 1,
            image: image.into(),
            read_only: false,
            overlay,
            vendor: None,
            product: None,
            serial: None,
            vendor_specific: None,
        });
        write_machine(&dir, &file).unwrap();
        dir
    }

    #[test]
    fn a_rename_keeps_the_disk_and_its_overlay() {
        let root = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(root.path()).unwrap();
        let engine = FakeEngine::new();
        let disk = base.join("octane/drives/disk.raw");
        let dir = machine_with_disk(&base, &engine, disk.to_str().unwrap(), true);
        let slot = dir.join("state/overlays/slot");
        fs::create_dir_all(&slot).unwrap();
        let id = BaseIdentity::read(&disk).unwrap();
        fs::write(slot.join("base.json"), serde_json::to_vec(&id).unwrap()).unwrap();
        let mac = read_machine(&dir).unwrap().identity;

        let new = rename_machine(&dir, "Studio Octane").unwrap();

        assert_eq!(new, base.join("Studio Octane"));
        assert!(!dir.exists());
        let file = read_machine(&new).unwrap();
        assert_eq!(file.drive[0].image, "drives/disk.raw");
        assert_eq!(file.identity, mac);
        let moved: BaseIdentity =
            serde_json::from_slice(&fs::read(new.join("state/overlays/slot/base.json")).unwrap())
                .unwrap();
        // The next start repoints the overlay at the same file under its new path.
        assert!(moved.moved(&new.join("drives/disk.raw")).unwrap().is_some());
    }

    #[test]
    fn a_rename_refuses_a_bad_name_a_taken_one_and_a_running_machine() {
        let root = tempfile::tempdir().unwrap();
        let engine = FakeEngine::new();
        let dir = machine_with_disk(root.path(), &engine, "drives/disk.raw", false);
        fs::create_dir(root.path().join("o2")).unwrap();
        let said = |name: &str| rename_machine(&dir, name).unwrap_err().to_string();
        assert_eq!(said(""), "Give the machine a name.");
        assert_eq!(said("a/b"), "Use a name without slashes.");
        assert_eq!(said(&"x".repeat(201)), "Use a shorter name.");
        assert_eq!(
            said("o2"),
            "A machine named o2 already exists. Choose another name."
        );
        let running = control::lock_for_edit(&dir, "running").unwrap();
        assert_eq!(said("indy"), "stop the machine before renaming it");
        drop(running);
        assert!(dir.join("machine.toml").is_file());
    }

    #[test]
    fn a_clone_shares_nothing_the_guest_writes_or_the_network_needs_unique() {
        let root = tempfile::tempdir().unwrap();
        let engine = FakeEngine::new();
        let library = root.path().join("library");
        fs::create_dir(&library).unwrap();
        // A disk used where it is, outside the machine folder.
        let outside = root.path().join("irix.raw");
        let dir = machine_with_disk(&library, &engine, outside.to_str().unwrap(), false);
        let mut file = read_machine(&dir).unwrap();
        file.network.forward.push(origami_machine::PortForward {
            name: "telnet".into(),
            protocol: "tcp".into(),
            host_port: 2323,
            guest_port: 23,
        });
        file.machine
            .inputs
            .insert("hostid".into(), "69100887".into());
        for socket in ["127.0.0.1:5000", "tcp:[::1]:5001", "/run/other.sock"] {
            file.port.push(port(socket));
        }
        file.port.push(port(dir.join("own.sock").to_str().unwrap()));
        file.network.share_address = Some("192.168.1.5".into());
        write_machine(&dir, &file).unwrap();

        let copy = library.join("copy");
        let report = clone_machine(&engine, &dir, &copy, false).unwrap();

        let cloned = read_machine(&copy).unwrap();
        assert_eq!(cloned.drive[0].image, "drives/irix.raw");
        fs::write(copy.join("drives/irix.raw"), b"written by the clone").unwrap();
        assert_eq!(fs::read(&outside).unwrap(), [7u8; 4096]);
        assert!(cloned.network.forward.is_empty());
        assert_eq!(cloned.network.share_address, None);
        let sockets: Vec<_> = cloned.port.iter().map(|p| p.socket.clone()).collect();
        let own = dunce::canonicalize(&copy).unwrap().join("own.sock");
        assert_eq!(sockets, [own.to_str().unwrap()]);
        assert!(cloned.machine.inputs.is_empty());
        assert_ne!(cloned.identity, file.identity);
        assert!(report
            .lines
            .iter()
            .any(|l| l.text.starts_with("The clone has no port forwards")));
        assert!(report
            .lines
            .iter()
            .any(|l| l.text.contains("host ID override")));
    }

    #[test]
    fn a_cancelled_clone_leaves_nothing_behind() {
        let root = tempfile::tempdir().unwrap();
        let engine = FakeEngine::new();
        let dir = machine_with_disk(root.path(), &engine, "drives/disk.raw", false);
        let seen = std::cell::Cell::new(false);
        let options = CloneOptions {
            keep_mac: false,
            progress: &|_, _| seen.set(true),
            cancelled: &|| seen.get(),
        };
        let error = clone_machine_with(&engine, &dir, &root.path().join("copy"), &options);
        assert!(error.is_err());
        assert!(!root.path().join("copy").exists());
        assert!(!fs::read_dir(root.path()).unwrap().any(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".origami-create-")
        }));
        control::lock_for_edit(&dir, "editing").unwrap();
    }

    #[test]
    fn the_core_renames_and_clones_by_key() {
        use crate::facade::{Config, Core, OperationState};
        let root = tempfile::tempdir().unwrap();
        let engine = std::sync::Arc::new(FakeEngine::new());
        machine_with_disk(root.path(), &engine, "drives/disk.raw", false);
        let core = Core::new(Config::new(root.path()), vec![engine], None).unwrap();
        let key = core.list_machines().unwrap().remove(0).key;
        let held = core.open_machine(&key).unwrap();

        assert_eq!(core.rename_dialog(&key).unwrap().name, "octane");
        assert_eq!(core.rename_problem(&key, "octane"), None);
        assert!(!core.can_rename(&key, " octane "));
        assert!(!core.can_rename(&key, ""));
        assert!(core.can_rename(&key, "Octane"));
        let key = core.rename_machine(&key, " fuel ").unwrap();
        assert!(held.start().is_err(), "the old handle is dead");

        let dialog = core.clone_dialog(&key).unwrap();
        assert_eq!(dialog.name, "fuel copy");
        assert_eq!(
            core.clone_problem("fuel").unwrap(),
            "A machine named fuel already exists. Choose another name."
        );
        let done = core.clone_machine(&key, &dialog.name).unwrap();
        assert_eq!(done.wait(None), OperationState::Succeeded);
        assert_eq!(done.fraction(), Some(1.0));
        let names: Vec<_> = core
            .list_machines()
            .unwrap()
            .into_iter()
            .map(|m| m.name)
            .collect();
        assert_eq!(names, ["fuel", "fuel copy"]);
    }

    fn port(socket: &str) -> origami_machine::PortBinding {
        origami_machine::PortBinding {
            name: "ttyS1".into(),
            socket: socket.into(),
            protocol: "raw".into(),
        }
    }

    /// An overlay of `base`, as a start leaves it.
    fn overlay_of(dir: &Path, base: &Path) -> PathBuf {
        let slot = dir.join("state/overlays/slot");
        fs::create_dir_all(&slot).unwrap();
        let id = BaseIdentity::read(base).unwrap();
        fs::write(slot.join("base.json"), serde_json::to_vec(&id).unwrap()).unwrap();
        fs::write(slot.join("disk.qcow2"), b"overlay").unwrap();
        slot
    }

    fn recorded(dir: &Path) -> BaseIdentity {
        serde_json::from_slice(&fs::read(dir.join("state/overlays/slot/base.json")).unwrap())
            .unwrap()
    }

    #[test]
    fn a_rename_that_cannot_finish_is_undone() {
        let root = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(root.path()).unwrap();
        let dir = machine_with_disk(&base, &FakeEngine::new(), "drives/disk.raw", false);
        let mut file = read_machine(&dir).unwrap();
        file.share.push(origami_machine::Share {
            name: "src".into(),
            path: dir.join("shared"),
        });
        write_machine(&dir, &file).unwrap();
        // The settings file cannot be replaced after the move.
        fs::create_dir(dir.join("machine.toml.new")).unwrap();

        assert!(rename_machine(&dir, "indy").is_err());

        assert!(!base.join("indy").exists());
        assert_eq!(
            read_machine(&dir).unwrap().share[0].path,
            dir.join("shared")
        );
    }

    #[test]
    fn a_change_of_case_is_a_rename() {
        let root = tempfile::tempdir().unwrap();
        let dir = machine_with_disk(root.path(), &FakeEngine::new(), "drives/disk.raw", false);
        let new = rename_machine(&dir, "Octane").unwrap();
        assert!(new.join("machine.toml").is_file());
        assert_eq!(new.file_name().unwrap(), "Octane");
    }

    #[test]
    fn a_machine_renamed_and_not_started_still_clones() {
        let root = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(root.path()).unwrap();
        let engine = rebinding();
        let dir = machine_with_disk(&base, &engine.inner, "drives/disk.raw", true);
        overlay_of(&dir, &dir.join("drives/disk.raw"));
        let new = rename_machine(&dir, "indy").unwrap();

        clone_machine(&engine, &new, &base.join("copy"), false).unwrap();

        assert!(recorded(&base.join("copy"))
            .matches(&base.join("copy/drives/disk.raw"))
            .unwrap());
    }

    #[test]
    fn a_linked_drives_folder_is_copied_once_and_its_overlay_follows() {
        let root = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(root.path()).unwrap();
        let engine = rebinding();
        for (n, overlay) in [true, false].into_iter().enumerate() {
            let parent = base.join(n.to_string());
            fs::create_dir(&parent).unwrap();
            let dir = machine_with_disk(&parent, &engine.inner, "drives/disk.raw", overlay);
            let elsewhere = parent.join("elsewhere");
            fs::rename(dir.join("drives"), &elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, dir.join("drives")).unwrap();
            if overlay {
                overlay_of(&dir, &elsewhere.join("disk.raw"));
            }

            let copy = parent.join("copy");
            clone_machine(&engine, &dir, &copy, false).unwrap();

            assert_eq!(fs::read_dir(copy.join("drives")).unwrap().count(), 1);
            if overlay {
                assert!(recorded(&copy)
                    .matches(&copy.join("drives/disk.raw"))
                    .unwrap());
            }
        }
    }

    #[test]
    fn saved_changes_over_a_disk_outside_drives_are_refused_in_plain_words() {
        let root = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(root.path()).unwrap();
        let engine = FakeEngine::new();
        let dir = machine_with_disk(&base, &engine, "disk.raw", true);
        overlay_of(&dir, &dir.join("disk.raw"));

        let error = clone_machine(&engine, &dir, &base.join("copy"), false).unwrap_err();

        assert!(
            error.to_string().contains("not in its drives folder"),
            "{error}"
        );
        assert!(!base.join("copy").exists());
        rename_machine(&dir, "indy").unwrap();
    }

    #[test]
    fn a_disk_whose_copy_would_read_another_file_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(root.path()).unwrap();
        let engine = FakeEngine::new();
        let qcow2 = |backing: &str| {
            let mut bytes = vec![0u8; 512];
            bytes[..4].copy_from_slice(b"QFI\xfb");
            bytes[15] = 100;
            bytes[19] = backing.len() as u8;
            bytes[100..100 + backing.len()].copy_from_slice(backing.as_bytes());
            bytes
        };
        let outside = base.join("top.qcow2");
        let dir = machine_with_disk(&base, &engine, outside.to_str().unwrap(), false);
        fs::write(base.join("base.raw"), [0u8; 512]).unwrap();
        fs::write(&outside, qcow2("base.raw")).unwrap();
        let error = clone_machine(&engine, &dir, &base.join("copy"), false).unwrap_err();
        assert!(error.to_string().contains("standalone"), "{error}");
        assert!(!base.join("copy").exists());

        // Both files inside the machine keep their places.
        fs::create_dir_all(dir.join("drives")).unwrap();
        fs::write(dir.join("drives/base.raw"), [0u8; 512]).unwrap();
        fs::write(dir.join("drives/top.qcow2"), qcow2("base.raw")).unwrap();
        let mut file = read_machine(&dir).unwrap();
        file.drive[0].image = "drives/top.qcow2".into();
        write_machine(&dir, &file).unwrap();
        clone_machine(&engine, &dir, &base.join("copy"), false).unwrap();
    }

    #[test]
    fn without_private_overlays_an_overlay_disk_is_copied_too() {
        let root = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(root.path()).unwrap();
        let library = base.join("library");
        fs::create_dir(&library).unwrap();
        let disk = base.join("irix.raw");
        let dir = machine_with_disk(&library, &FakeEngine::new(), disk.to_str().unwrap(), true);
        let file = read_machine(&dir).unwrap();
        // As on Windows, where QEMU writes a CHD's changes beside it.
        assert_eq!(outside_disks(&dir, &file, &[], false).unwrap().len(), 1);
        assert_eq!(outside_disks(&dir, &file, &[], true).unwrap().len(), 0);
    }

    #[test]
    fn a_rename_warns_when_another_machine_uses_a_disk_in_the_folder() {
        use crate::facade::{Config, Core};
        let root = tempfile::tempdir().unwrap();
        let engine = std::sync::Arc::new(FakeEngine::new());
        let dir = machine_with_disk(root.path(), &engine, "drives/disk.raw", false);
        assert_eq!(rename_warning(&dir), None);
        let other = root.path().join("other");
        fs::create_dir(&other).unwrap();
        let mut file = read_machine(&dir).unwrap();
        file.drive[0].image = dir.join("drives/disk.raw").to_string_lossy().into_owned();
        write_machine(&other, &file).unwrap();

        let core = Core::new(Config::new(root.path()), vec![engine], None).unwrap();
        let key = dunce::canonicalize(&dir).unwrap();
        let note = core.rename_dialog(key.to_str().unwrap()).unwrap().note;
        assert!(note.is_some_and(|n| n.starts_with("other uses a disk")));
    }

    #[test]
    fn a_clone_is_not_published_over_another_folder() {
        let root = tempfile::tempdir().unwrap();
        let stage = root.path().join(".origami-create-clone-x");
        let taken = root.path().join("taken");
        fs::create_dir(&taken).unwrap();
        let mut guard = CreationStage::reserve(&stage).unwrap();
        assert!(guard.publish(&stage, &taken).is_err());
        assert!(stage.join(STAGE_MARKER).is_file());
        drop(guard);
        assert!(!stage.exists() && fs::read_dir(&taken).unwrap().next().is_none());
    }

    #[test]
    fn a_share_recorded_through_a_link_follows_the_rename() {
        let root = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(root.path()).unwrap();
        let link = base.join("link");
        std::os::unix::fs::symlink(&base, &link).unwrap();
        let dir = machine_with_disk(&base, &FakeEngine::new(), "drives/disk.raw", false);
        let mut file = read_machine(&dir).unwrap();
        file.share.push(origami_machine::Share {
            name: "src".into(),
            path: link.join("octane/shared"),
        });
        write_machine(&dir, &file).unwrap();

        let new = rename_machine(&dir, "indy").unwrap();

        assert_eq!(
            read_machine(&new).unwrap().share[0].path,
            new.join("shared")
        );
    }
}
