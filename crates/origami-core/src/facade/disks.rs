//! Disk images: what a file holds, whether it can be attached, and copying
//! one into a machine's folder.

use super::error::{CoreError, CoreResult, ErrorKind};
use super::operation::Control;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

/// What `Core::check_disk_image` says about a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskImageCheck {
    pub bytes: u64,
    pub is_chd: bool,
    /// Bytes free where a copy would go.
    pub free_bytes: u64,
    /// The name of another machine that already uses this file.
    pub used_by: Option<String>,
    /// Why the file cannot be attached, in the core's words.
    pub problem: Option<String>,
    pub windows: WindowsOnDisk,
}

/// Whether a disk has Windows for a Visual Workstation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowsOnDisk {
    #[default]
    NotFound,
    /// It has, and does not say which.
    Unnamed,
    Found,
}

impl WindowsOnDisk {
    /// For an image that is open and has no path, as a document on Android.
    pub fn in_file(file: std::fs::File) -> Self {
        Self::of(disk_detect::arc_windows_in(file, Path::new("")))
    }

    pub(super) fn of(disk: std::io::Result<Option<disk_detect::ArcWindows>>) -> Self {
        match disk.ok().flatten() {
            None => Self::NotFound,
            Some(disk) if crate::start_up::release_on(&disk).is_none() => Self::Unnamed,
            Some(_) => Self::Found,
        }
    }
}

/// What to say and ask about the Windows on a chosen image.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowsQuestion {
    pub warning: Option<&'static str>,
    /// Ask which Windows it is, and wait with Create or Add for the answer.
    pub ask: bool,
}

pub fn windows_question(product: &str, windows: WindowsOnDisk) -> WindowsQuestion {
    if !origami_machine::vocabulary::get().runs_windows(product) {
        return WindowsQuestion::default();
    }
    WindowsQuestion {
        warning: (windows == WindowsOnDisk::NotFound).then_some(
            "Origami didn't find Visual Workstation Windows on this disk. It may not start.",
        ),
        ask: windows != WindowsOnDisk::Found,
    }
}

/// The same for a disk that Settings adds `at` a place, which asks only about the one it starts from.
pub fn windows_question_at(
    product: &str,
    windows: WindowsOnDisk,
    at: crate::ScsiAddress,
) -> WindowsQuestion {
    let system = origami_machine::vocabulary::get().system_target(product);
    if (at.bus, at.target) != (0, system) {
        return WindowsQuestion::default();
    }
    windows_question(product, windows)
}

/// What to say under the choices for an image, and whether it can be added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageVerdict {
    pub note: Option<String>,
    /// The note is a warning rather than reassurance.
    pub warning: bool,
    pub ready: bool,
}

/// The same words and the same rules in every app, given whether the image is copied in.
pub fn image_verdict(check: &DiskImageCheck, copy: bool) -> ImageVerdict {
    let no_room = copy && check.bytes > check.free_bytes;
    let ready = check.problem.is_none() && !no_room;
    let (note, warning) = if let Some(p) = &check.problem {
        (Some(p.clone()), true)
    } else if let Some(name) = &check.used_by {
        let text = format!(
            "{name} already uses this file. Two machines writing to one disk will corrupt it."
        );
        (Some(text), true)
    } else if no_room {
        let text = format!(
            "A copy needs {} and {} is free. Use the disk where it is.",
            size_label(check.bytes),
            size_label(check.free_bytes)
        );
        (Some(text), true)
    } else if copy {
        (
            Some("The machine writes to this disk. The copy keeps your original safe.".into()),
            false,
        )
    } else if !check.is_chd {
        (
            Some("The machine will write into this file. Keep a copy of the original.".into()),
            true,
        )
    } else {
        (None, false)
    };
    ImageVerdict {
        note,
        warning,
        ready,
    }
}

/// The choices New Machine offers and how an image is kept. Index 0 of `place` is the
/// copy and index 0 of `keep` keeps a CHD's changes apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskLabels {
    /// No disk, an empty disk, your own image.
    pub choices: Vec<String>,
    pub place: Vec<String>,
    pub keep: Vec<String>,
    pub same_kind: String,
    /// The choice that a ready-made disk adds after the others, and the title
    /// of the list of releases under it.
    pub ready: String,
    pub release: String,
    /// The empty disk's size to start with, in GB.
    pub default_gb: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskChoice {
    Ready,
    Install,
    Empty,
    Image,
    NoDisk,
}

/// One way to give a new machine its disk, with the words for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskOption {
    pub choice: DiskChoice,
    pub title: String,
    pub caption: String,
}

/// The disk choices in the order to list them; the first is the default. A
/// ready-made disk leads when the catalogue offers one for the model and engine.
pub fn disk_options(ready_available: bool) -> Vec<DiskOption> {
    disk_options_for(ready_available, true)
}

/// The disk choices for an IRIX or non-IRIX machine, in listing order.
pub fn disk_options_for(ready_available: bool, runs_irix: bool) -> Vec<DiskOption> {
    let option = |choice, title: &str, caption: &str| DiskOption {
        choice,
        title: title.into(),
        caption: caption.into(),
    };
    let ready = if runs_irix {
        option(
            DiskChoice::Ready,
            "Ready-made IRIX disk",
            "IRIX installed and ready to start.",
        )
    } else {
        option(
            DiskChoice::Ready,
            "Ready-made disk",
            "An operating system installed and ready to start.",
        )
    };
    let second = if runs_irix {
        option(
            DiskChoice::Install,
            "Install IRIX from discs",
            "Start with an empty disk and run the install assistant.",
        )
    } else {
        option(
            DiskChoice::Empty,
            "Empty disk",
            "Start with an empty disk to install an operating system from a CD or image.",
        )
    };
    let all = [
        ready,
        second,
        option(
            DiskChoice::Image,
            "Use a disk image I already have",
            "A .chd, .qcow2, .img or .raw file.",
        ),
        option(DiskChoice::NoDisk, "No disk", "Add one later in Settings."),
    ];
    all.into_iter()
        .filter(|o| ready_available || o.choice != DiskChoice::Ready)
        .collect()
}

pub fn disk_options_for_machine(
    ready_available: bool,
    product: &str,
    runs_irix: bool,
    platform: super::Platform,
) -> Vec<DiskOption> {
    let vocabulary = origami_machine::vocabulary::get();
    if vocabulary.runs_windows(product) {
        let mut options = disk_options_for(false, false);
        options.retain(|option| match option.choice {
            DiskChoice::NoDisk => platform != super::Platform::Android,
            choice => choice == DiskChoice::Image,
        });
        options[0].caption = format!(
            "Use a disk that already has Windows NT 4.0 or Windows 2000 installed for a {}. \
             Windows from an ordinary PC won't start on this machine.",
            vocabulary.product_label(product)
        );
        return options;
    }
    let altix = super::core::is_managed_altix(product);
    let mut options = disk_options_for(ready_available, runs_irix && !altix);
    if altix {
        options.retain(|option| option.choice != DiskChoice::Empty);
        for option in &mut options {
            match option.choice {
                DiskChoice::Ready => {
                    option.title = "Ready-made Linux disk".into();
                    option.caption = "Linux installed and ready to start.".into();
                }
                DiskChoice::NoDisk => option.caption = "Start at the EFI shell.".into(),
                _ => {}
            }
        }
    } else if platform == super::Platform::Android {
        options.retain(|option| matches!(option.choice, DiskChoice::Ready | DiskChoice::Image));
    }
    options
}

pub fn disk_labels() -> DiskLabels {
    let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect();
    DiskLabels {
        choices: list(&["No disk", "Empty disk", "Your own image"]),
        place: list(&["Copy it into the machine's folder", "Use it where it is"]),
        keep: list(&["Keep changes apart", "Save into the image"]),
        same_kind: "Use a disk made for the same kind of machine.".into(),
        ready: "Ready-made disk".into(),
        release: "Release".into(),
        default_gb: 4,
    }
}

type Key = (SystemTime, u64);

fn cache() -> &'static Mutex<HashMap<PathBuf, (Key, String)>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (Key, String)>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

fn key_of(path: &Path) -> Option<Key> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The last label read for `path`, whatever the file looks like now.
pub(crate) fn last_label(path: &Path) -> Option<String> {
    cache()
        .lock()
        .unwrap()
        .get(path)
        .map(|(_, label)| label.clone())
}

/// The badge text for `path` if it was read since the file last changed.
pub(crate) fn cached_label(path: &Path) -> Option<String> {
    let key = key_of(path)?;
    let cache = cache().lock().unwrap();
    cache
        .get(path)
        .filter(|(seen, _)| *seen == key)
        .map(|(_, label)| label.clone())
}

#[cfg(test)]
pub(crate) fn seed_label_for_test(path: &Path, label: &str) {
    let key = key_of(path).unwrap();
    cache()
        .lock()
        .unwrap()
        .insert(path.to_path_buf(), (key, label.into()));
}

const UNKNOWN: &str = "Unknown";

/// A label for people, or none when the disk was not recognised.
pub(crate) fn recognised(label: String) -> Option<String> {
    (label != UNKNOWN).then_some(label)
}

/// The release without its stream letter: `6.5.30m` is `6.5.30`.
fn release(version: &str) -> &str {
    version.trim_end_matches(|c: char| c.is_ascii_alphabetic())
}

pub(super) fn label_of(detected: &disk_detect::Detected) -> String {
    use disk_detect::Detected::*;
    match detected {
        Irix { version } => format!("IRIX {}", release(version)),
        Linux {
            name,
            version: Some(v),
        } => format!("Linux ({} {v})", name.trim_end_matches(" GNU/Linux")),
        Linux {
            name,
            version: None,
        } => format!("Linux ({})", name.trim_end_matches(" GNU/Linux")),
        OpenBsd { version } => format!("OpenBSD {version}"),
        NetBsd { version } => format!("NetBSD {version}"),
        Windows { version: Some(v) } => format!("Windows {v}"),
        Windows { version: None } => "Windows".into(),
        Unknown => UNKNOWN.into(),
    }
}

/// The OS and release on the image, such as `IRIX 6.5.30`, or `Unknown`
/// when it cannot be told. Reads the file once per size and change time.
pub(crate) fn label(path: &Path) -> CoreResult<String> {
    if let Some(label) = cached_label(path) {
        return Ok(label);
    }
    let key = key_of(path).ok_or_else(|| {
        CoreError::new(
            ErrorKind::NotFound,
            format!("cannot read {}", path.display()),
        )
    })?;
    let label = disk_detect::detect_path(path).map_or_else(|_| UNKNOWN.into(), |d| label_of(&d));
    cache()
        .lock()
        .unwrap()
        .insert(path.to_path_buf(), (key, label.clone()));
    Ok(label)
}

/// Files being read for the library listing, so each is read once.
static READING: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

/// Held while a file is read, even through a panic; None when it is unreadable or already being read.
pub(crate) struct Reading(PathBuf);

pub(crate) fn begin_read(path: &Path) -> Option<Reading> {
    key_of(path)?;
    let fresh = READING
        .get_or_init(Mutex::default)
        .lock()
        .unwrap()
        .insert(path.to_path_buf());
    fresh.then(|| Reading(path.to_path_buf()))
}

impl Drop for Reading {
    fn drop(&mut self) {
        if let Some(reading) = READING.get() {
            reading
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.0);
        }
    }
}

/// Bytes available to this user on the volume holding `path`.
pub(crate) fn free_space(path: &Path) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return 0;
        };
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a valid C string and `s` a valid out-pointer.
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
            return 0;
        }
        (s.f_bavail as u64).saturating_mul(s.f_frsize as u64)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;
        // SAFETY: `wide` is NUL-terminated and `free` a valid out-pointer.
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            0
        } else {
            free
        }
    }
}

/// Decimal gigabytes or megabytes, such as `3.3 GB`, the same in every app.
pub fn size_label(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{} MB", bytes / 1_000_000)
    }
}

/// The size the guest sees: the logical size of a qcow2 or CHD, else `file_bytes`.
pub(crate) fn guest_size(path: &Path, file_bytes: u64) -> u64 {
    disk_detect::image::open(path).map_or(file_bytes, |(_, size)| size)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropKind {
    CdImage,
    DiskImage,
    Other,
}

/// What a dropped file is, by its header and then its extension: a CD image
/// changes the CD, a disk image makes a machine.
pub fn classify_drop(path: &Path) -> DropKind {
    let file = path
        .is_file()
        .then(|| std::fs::File::open(path).ok())
        .flatten();
    let Some(mut file) = file else {
        return DropKind::Other;
    };
    let mut magic = [0u8; 8];
    let container =
        file.read_exact(&mut magic).is_ok() && (magic == *b"MComprHD" || magic[..4] == *b"QFI\xfb");
    let iso9660 = (|| {
        use std::io::{Seek, SeekFrom};
        file.seek(SeekFrom::Start(0x8001)).ok()?;
        let mut id = [0u8; 5];
        file.read_exact(&mut id).ok()?;
        Some(&id == b"CD001")
    })()
    .unwrap_or(false);
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_deref() {
        _ if container => DropKind::DiskImage,
        _ if iso9660 => DropKind::CdImage,
        Some("iso") => DropKind::CdImage,
        Some("chd" | "qcow2" | "img" | "raw") => DropKind::DiskImage,
        _ => DropKind::Other,
    }
}

/// The words for a drop target: what dropping that kind of file does.
pub fn drop_caption(kind: DropKind) -> Option<&'static str> {
    match kind {
        DropKind::CdImage => Some("Change CD"),
        DropKind::DiskImage => Some("New machine from this disk"),
        DropKind::Other => None,
    }
}

/// The size of a regular file, after following links; a pipe, device or folder would
/// block a copy or never end.
pub(crate) fn regular_size(path: &Path) -> CoreResult<u64> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(CoreError::new(
            ErrorKind::Invalid,
            format!("{} is not a regular file", path.display()),
        ));
    }
    Ok(meta.len())
}

pub(crate) struct CopiedDisk {
    pub path: PathBuf,
    pub diff: Option<PathBuf>,
}

pub(crate) fn diff_beside(path: &Path) -> PathBuf {
    let mut diff = path.as_os_str().to_os_string();
    diff.push(".diff.chd");
    PathBuf::from(diff)
}

fn path_present(path: &Path) -> CoreResult<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn diff_beside_if_present(path: &Path) -> CoreResult<Option<PathBuf>> {
    let diff = diff_beside(path);
    Ok(path_present(&diff)?.then_some(diff))
}

pub(crate) fn chd_diff_refusal(path: &Path) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    format!("{name}.diff.chd holds saved changes beside {name}. Fold them into {name} first.")
}

#[cfg(unix)]
pub(crate) fn allows_private_ready_media(library: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    let Ok(meta) = std::fs::symlink_metadata(library) else {
        return false;
    };
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    let mode = meta.mode();
    meta.is_dir() && meta.uid() == uid && mode & 0o700 == 0o700 && mode & 0o022 == 0
}

#[cfg(unix)]
enum Receipt {
    None,
    Required,
    Optional,
}

/// Copy `src` to a new file in `dir/drives`, reporting progress and stopping
/// when cancelled. A failed or cancelled copy leaves no file behind.
pub(crate) fn copy_into(src: &Path, dir: &Path, control: &Control) -> CoreResult<PathBuf> {
    copy_disk_into(src, dir, control).map(|copied| copied.path)
}

pub(crate) fn copy_disk_into(src: &Path, dir: &Path, control: &Control) -> CoreResult<CopiedDisk> {
    copy_into_inner(
        src,
        dir,
        control,
        #[cfg(unix)]
        Receipt::None,
        None,
    )
}

#[cfg(unix)]
pub(crate) fn copy_private_disk(
    src: &Path,
    dir: &Path,
    control: &Control,
    expected_sha256: Option<&str>,
) -> CoreResult<PathBuf> {
    let managed = origami_machine::is_chd(src);
    if managed {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join("drives"), std::fs::Permissions::from_mode(0o700))?;
    }
    let receipt = if managed {
        Receipt::Required
    } else {
        Receipt::None
    };
    copy_into_inner(src, dir, control, receipt, expected_sha256).map(|copied| copied.path)
}

pub(crate) fn copy_ready_disk(
    src: &Path,
    dir: &Path,
    control: &Control,
    expected_sha256: &str,
    #[cfg(unix)] private_media: bool,
) -> CoreResult<PathBuf> {
    #[cfg(unix)]
    let receipt = if private_media {
        Receipt::Optional
    } else {
        Receipt::None
    };
    copy_into_inner(
        src,
        dir,
        control,
        #[cfg(unix)]
        receipt,
        Some(expected_sha256),
    )
    .map(|copied| copied.path)
}

fn open_dest(path: &Path, managed: bool) -> CoreResult<std::fs::File> {
    // A file that was not made here is not ours to delete.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if managed {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(path)?)
}

fn copy_into_inner(
    src: &Path,
    dir: &Path,
    control: &Control,
    #[cfg(unix)] receipt: Receipt,
    expected_sha256: Option<&str>,
) -> CoreResult<CopiedDisk> {
    #[cfg(unix)]
    let managed = !matches!(receipt, Receipt::None);
    #[cfg(not(unix))]
    let managed = false;
    let src_bytes = regular_size(src)?;
    let diff_src = if origami_machine::is_chd(src) {
        diff_beside_if_present(src)?
    } else {
        None
    };
    if (managed || expected_sha256.is_some()) && diff_src.is_some() {
        return Err(CoreError::new(
            ErrorKind::Unsupported,
            chd_diff_refusal(src),
        ));
    }
    let diff_bytes = diff_src.as_deref().map(regular_size).transpose()?;
    let total = src_bytes.saturating_add(diff_bytes.unwrap_or(0));
    let drives = dir.join("drives");
    std::fs::create_dir_all(&drives)?;
    let free = free_space(&drives);
    if total > free {
        return Err(CoreError::new(
            ErrorKind::Io,
            format!(
                "A copy needs {} and {} is free",
                size_label(total),
                size_label(free)
            ),
        ));
    }
    let stem = src
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let ext = src
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut dest = drives.join(format!("{stem}{ext}"));
    let mut dest_diff = diff_beside(&dest);
    for n in 2.. {
        if !path_present(&dest)? && !path_present(&dest_diff)? {
            break;
        }
        dest = drives.join(format!("{stem}-{n}{ext}"));
        dest_diff = diff_beside(&dest);
    }
    let from = std::fs::File::open(src)?;
    let mut to = open_dest(&dest, managed)?;
    let mut digest =
        (managed || expected_sha256.is_some()).then(origami_machine::ImportDigest::new);
    let mut copied_diff = None;
    let result = copy_file(
        from,
        &mut to,
        src_bytes,
        0,
        total,
        control,
        digest.as_mut(),
    )
    .and_then(|()| {
        if let Some(digest) = digest {
            if expected_sha256.is_some_and(|expected| !digest.matches_sha256(expected)) {
                return Err(CoreError::new(
                    ErrorKind::Invalid,
                    "The downloaded disk is damaged. Remove it in Preferences under Storage, then try again.",
                ));
            }
            #[cfg(unix)]
            match receipt {
                Receipt::None => {}
                Receipt::Required => digest.finish(dir, &dest, &to).map_err(CoreError::machine)?,
                Receipt::Optional => {
                    let _ = digest.finish_staged(dir, &dest, &to);
                }
            }
        }
        if let (Some(diff_src), Some(diff_total)) = (diff_src.as_deref(), diff_bytes) {
            let diff_from = std::fs::File::open(diff_src)?;
            let mut diff_to = open_dest(&dest_diff, managed)?;
            copied_diff = Some(dest_diff.clone());
            copy_file(
                diff_from,
                &mut diff_to,
                diff_total,
                src_bytes,
                total,
                control,
                None,
            )?;
        }
        Ok(())
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&dest);
        if let Some(diff) = &copied_diff {
            let _ = std::fs::remove_file(diff);
        }
    }
    result.map(|()| CopiedDisk {
        path: dest,
        diff: copied_diff,
    })
}

fn copy_file(
    mut from: std::fs::File,
    to: &mut std::fs::File,
    file_total: u64,
    offset: u64,
    grand_total: u64,
    control: &Control,
    mut digest: Option<&mut origami_machine::ImportDigest>,
) -> CoreResult<()> {
    let full = |e: &std::io::Error| e.kind() == std::io::ErrorKind::StorageFull;
    let mut buf = vec![0u8; 4 << 20];
    let mut done = 0u64;
    loop {
        if control.is_cancelled() {
            return Err(CoreError::new(
                ErrorKind::Cancelled,
                "the copy was cancelled",
            ));
        }
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        to.write_all(&buf[..n]).map_err(|e| {
            if full(&e) {
                CoreError::new(
                    ErrorKind::Io,
                    "The copy stopped because the disk is full. The partial file was deleted.",
                )
            } else {
                e.into()
            }
        })?;
        if let Some(digest) = digest.as_deref_mut() {
            digest.update(&buf[..n]);
        }
        done += n as u64;
        let overall = offset.saturating_add(done);
        control.progress(format!(
            "{} of {}",
            size_label(overall),
            size_label(grand_total)
        ));
        control.fraction(overall as f32 / grand_total.max(1) as f32);
    }
    to.sync_all()?;
    if control.is_cancelled() {
        return Err(CoreError::new(
            ErrorKind::Cancelled,
            "the copy was cancelled",
        ));
    }
    if done != file_total {
        return Err(CoreError::new(
            ErrorKind::Io,
            "The source disk changed during copying.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_file_is_a_cd_or_a_disk_by_its_header_then_its_extension() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let mut iso = vec![0u8; 0x8006];
        iso[0x8001..0x8006].copy_from_slice(b"CD001");
        let mut qcow = vec![0u8; 64];
        qcow[..4].copy_from_slice(b"QFI\xfb");
        qcow[24..32].copy_from_slice(&(4u64 << 30).to_be_bytes());
        assert_eq!(classify_drop(&write("any.img", &iso)), DropKind::CdImage);
        assert_eq!(
            classify_drop(&write("disc.iso", b"short")),
            DropKind::CdImage
        );
        // A CD image named like a disk, and a disk with no recognisable header.
        assert_eq!(
            classify_drop(&write("disk.qcow2", &qcow)),
            DropKind::DiskImage
        );
        assert_eq!(
            classify_drop(&write("blank.raw", &[0u8; 64])),
            DropKind::DiskImage
        );
        assert_eq!(
            classify_drop(&write("notes.txt", b"hello")),
            DropKind::Other
        );
        assert_eq!(
            classify_drop(&dir.path().join("missing.iso")),
            DropKind::Other
        );
        assert_eq!(classify_drop(dir.path()), DropKind::Other);
        assert_eq!(drop_caption(DropKind::CdImage), Some("Change CD"));
        assert_eq!(drop_caption(DropKind::Other), None);
        assert_eq!(guest_size(&write("plain.img", &[0u8; 64]), 64), 64);
    }

    #[test]
    fn a_ready_made_disk_leads_only_when_one_is_offered() {
        let with = disk_options(true);
        assert_eq!(with[0].choice, DiskChoice::Ready);
        let without = disk_options(false);
        assert_eq!(without[0].choice, DiskChoice::Install);
        let non_irix = disk_options_for(true, false);
        assert_eq!(
            non_irix.iter().map(|o| o.choice).collect::<Vec<_>>(),
            [
                DiskChoice::Ready,
                DiskChoice::Empty,
                DiskChoice::Image,
                DiskChoice::NoDisk,
            ]
        );
        assert_eq!(non_irix[0].title, "Ready-made disk");
        assert_eq!(non_irix[1].title, "Empty disk");
        let non_irix_no_ready = disk_options_for(false, false);
        assert_eq!(non_irix_no_ready[0].choice, DiskChoice::Empty);
    }

    #[test]
    fn altix_choices_offer_linux_images_and_diskless_creation() {
        for platform in [
            crate::facade::Platform::Linux,
            crate::facade::Platform::Android,
        ] {
            for product in [
                "altix330",
                "altix350",
                "altix4700",
                "altix450",
                "altix3000",
                "altix3700bx2",
                "prism",
            ] {
                let options = disk_options_for_machine(true, product, false, platform);
                assert_eq!(
                    options
                        .iter()
                        .map(|option| option.choice)
                        .collect::<Vec<_>>(),
                    [DiskChoice::Ready, DiskChoice::Image, DiskChoice::NoDisk]
                );
                assert_eq!(options[0].title, "Ready-made Linux disk");
                assert_eq!(
                    disk_options_for_machine(false, product, false, platform),
                    &options[1..]
                );
            }
        }
    }

    #[test]
    fn a_visual_workstation_takes_a_disk_image_that_has_its_windows() {
        use crate::facade::Platform;
        for (product, name) in [
            ("visws320", "Visual Workstation 320"),
            ("visws540", "Visual Workstation 540"),
        ] {
            let desktop = disk_options_for_machine(false, product, false, Platform::Windows);
            let choices: Vec<_> = desktop.iter().map(|option| option.choice).collect();
            assert_eq!(choices, [DiskChoice::Image, DiskChoice::NoDisk]);
            assert_eq!(desktop[0].title, "Use a disk image I already have");
            assert_eq!(
                desktop[0].caption,
                format!(
                    "Use a disk that already has Windows NT 4.0 or Windows 2000 installed for a \
                     {name}. Windows from an ordinary PC won't start on this machine."
                )
            );
            assert_eq!(
                disk_options_for_machine(false, product, false, Platform::Android),
                &desktop[..1]
            );
        }
    }

    #[test]
    fn a_visual_workstations_system_disk_is_asked_about_only_when_it_does_not_say() {
        let missing =
            "Origami didn't find Visual Workstation Windows on this disk. It may not start.";
        for (windows, warning, ask) in [
            (WindowsOnDisk::NotFound, Some(missing), true),
            (WindowsOnDisk::Unnamed, None, true),
            (WindowsOnDisk::Found, None, false),
        ] {
            assert_eq!(
                windows_question("visws540", windows),
                WindowsQuestion { warning, ask }
            );
            assert_eq!(windows_question("octane", windows), Default::default());
            let at = |bus, target| {
                let at = crate::ScsiAddress { bus, target };
                windows_question_at("visws320", windows, at)
            };
            assert_eq!(at(0, 0), WindowsQuestion { warning, ask });
            assert_eq!(at(0, 1), Default::default());
            assert_eq!(at(1, 0), Default::default());
        }
    }

    #[test]
    fn a_release_has_no_stream_letter() {
        assert_eq!(release("6.5.30m"), "6.5.30");
        assert_eq!(release("6.5.22"), "6.5.22");
    }
}
