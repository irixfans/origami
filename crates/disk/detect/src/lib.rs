//! Which operating system and version is on a disk image.

mod fat;
pub mod image;
mod iso;
mod label;
mod ptable;
mod win;

use disk_dvh as dvh;
use disk_efs::Efs;
use disk_ext::Ext;
use disk_ffs::Ffs;
use disk_rofs::{Dev, Part, ReadFs, Volumes};
use disk_xfs::Xfs;
use std::collections::{HashMap, HashSet};
use std::io;

/// Opens the file system on one partition, returning its reader and short name.
pub fn open_fs_named(part: Part) -> Option<(&'static str, Box<dyn ReadFs>)> {
    if let Ok(fs) = Efs::open(part.clone()) {
        return Some(("efs", Box::new(fs)));
    }
    if let Ok(fs) = Xfs::open(part.clone()) {
        return Some(("xfs", Box::new(fs)));
    }
    if let Ok(fs) = Ffs::open(part.clone()) {
        return Some(("ffs", Box::new(fs)));
    }
    Ext::open(part)
        .ok()
        .map(|fs| ("ext", Box::new(fs) as Box<dyn ReadFs>))
}

/// Opens the file system on one partition, whichever kind it is.
fn open_fs(part: Part) -> Option<Box<dyn ReadFs>> {
    open_fs_named(part).map(|(_, fs)| fs)
}

/// Summary of one partition entry found on a disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartitionInfo {
    pub slot: Option<usize>,
    pub kind: String,
    pub start: u64,
    pub len: u64,
    pub fs: Option<String>,
}

/// Partition table detected on a disk image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartitionTable {
    pub kind: String,
    pub partitions: Vec<PartitionInfo>,
}

fn dvh_type_name(kind: i32) -> String {
    match kind {
        dvh::TYPE_VOLHDR => "volhdr".into(),
        dvh::TYPE_EFS => "efs".into(),
        dvh::TYPE_XFS => "xfs".into(),
        dvh::TYPE_RAW => "raw".into(),
        dvh::TYPE_BSD => "bsd".into(),
        dvh::TYPE_VOLUME => "volume".into(),
        other => format!("0x{other:x}"),
    }
}

/// Inspects a disk's partition table (DVH, GPT, MBR, BSD disklabel, raw FS, or ISO9660).
pub fn partition_table(dev: &Dev, size: u64) -> PartitionTable {
    let mut head = vec![0u8; 1024];
    let n = dev.read_at(0, &mut head).unwrap_or(0);
    head.truncate(n);
    let probe = |start: u64, len: u64| {
        if len == 0 || start.checked_add(len).is_none_or(|e| e > size) {
            return None;
        }
        let part = Part {
            dev: dev.clone(),
            start,
            len,
        };
        open_fs_named(part.clone())
            .map(|(name, _)| name.to_string())
            .or_else(|| win::probe_fs_name(&part).map(str::to_string))
    };
    if let Ok(hdr) = dvh::parse(&head) {
        let mut partitions = Vec::new();
        for (slot, p) in hdr.partitions.iter().enumerate() {
            if p.is_empty() {
                continue;
            }
            let fs = if matches!(p.kind, dvh::TYPE_VOLHDR | dvh::TYPE_VOLUME) {
                None
            } else {
                probe(p.start(), p.len())
            };
            partitions.push(PartitionInfo {
                slot: Some(slot),
                kind: dvh_type_name(p.kind),
                start: p.start(),
                len: p.len(),
                fs,
            });
        }
        return PartitionTable {
            kind: "dvh".into(),
            partitions,
        };
    }
    if let Some((kind, entries)) = ptable::parse(dev, size) {
        let partitions = entries
            .into_iter()
            .map(|e| {
                let fs = probe(e.start, e.len);
                PartitionInfo {
                    slot: e.slot,
                    kind: e.kind,
                    start: e.start,
                    len: e.len,
                    fs,
                }
            })
            .collect();
        return PartitionTable {
            kind: match kind {
                ptable::TableKind::Gpt => "gpt".into(),
                ptable::TableKind::Mbr => "mbr".into(),
            },
            partitions,
        };
    }
    if let Some(l) = label::find(&head) {
        let partitions = l
            .slots
            .into_iter()
            .enumerate()
            .filter(|(_, s)| s.size > 0)
            .map(|(slot, s)| {
                let start = s.offset * l.sector;
                let len = s.size * l.sector;
                let fs = if matches!(s.fstype, label::FS_BSDFFS | label::FS_EXT2FS) {
                    probe(start, len)
                } else {
                    None
                };
                PartitionInfo {
                    slot: Some(slot),
                    kind: format!("bsd-{}", s.fstype),
                    start,
                    len,
                    fs,
                }
            })
            .collect();
        return PartitionTable {
            kind: "bsd".into(),
            partitions,
        };
    }
    if let Some(fs) = probe(0, size) {
        return PartitionTable {
            kind: "raw".into(),
            partitions: vec![PartitionInfo {
                slot: None,
                kind: "whole-disk".into(),
                start: 0,
                len: size,
                fs: Some(fs),
            }],
        };
    }
    if iso::is_pvd(dev, size) {
        return PartitionTable {
            kind: "iso9660".into(),
            partitions: vec![PartitionInfo {
                slot: None,
                kind: "whole-disk".into(),
                start: 0,
                len: size,
                fs: Some("iso9660".into()),
            }],
        };
    }
    PartitionTable {
        kind: "none".into(),
        partitions: Vec::new(),
    }
}

/// Mounts the disk's readable file systems (SGI fstab tree first, then the
/// first mountable partition or bare filesystem).
pub fn mount_any(dev: &Dev, size: u64) -> io::Result<(Volumes, Option<String>)> {
    if let Ok(vols) = mount_sgi(dev, size) {
        if !vols.is_empty() {
            let table = partition_table(dev, size);
            let root_fs = table
                .partitions
                .iter()
                .find(|p| p.slot == Some(0) && p.fs.is_some())
                .or_else(|| {
                    table
                        .partitions
                        .iter()
                        .find(|p| p.slot == Some(7) && p.fs.is_some())
                })
                .and_then(|p| p.fs.clone());
            return Ok((vols, root_fs));
        }
    }
    for part in candidates(dev, size) {
        if let Some((name, fs)) = open_fs_named(part) {
            let mut vols = Volumes::new();
            vols.mount("/", fs);
            return Ok((vols, Some(name.to_string())));
        }
    }
    Err(disk_rofs::invalid("no supported filesystem found on image"))
}

/// Maps an fstab device to a partition slot: `/dev/root` is slot 0,
/// `/dev/usr` slot 6 and `/dev/dsk/dks0d1sN` slot N.
fn fstab_slot(dev: &str) -> Option<usize> {
    match dev {
        "/dev/root" => Some(0),
        "/dev/usr" => Some(6),
        _ => dev
            .strip_prefix("/dev/dsk/")?
            .rsplit_once('s')?
            .1
            .parse()
            .ok(),
    }
}

/// Mounts the file systems of an SGI disk: slot 0 (or the whole-disk slot 7)
/// as `/`, then the others where the root's `/etc/fstab` puts them.
pub fn mount_sgi(dev: &Dev, size: u64) -> io::Result<Volumes> {
    let mut head = [0u8; 512];
    dev.read_exact_at(0, &mut head)?;
    let hdr = dvh::parse(&head).map_err(disk_rofs::invalid)?;
    let mut fss: HashMap<usize, Box<dyn ReadFs>> = HashMap::new();
    for (slot, p) in hdr.partitions.iter().enumerate() {
        let is_fs = p.is_efs() || p.kind == dvh::TYPE_XFS || p.kind == dvh::TYPE_RAW;
        if p.is_empty() || !is_fs || p.start() + p.len() > size {
            continue;
        }
        if let Some(fs) = open_fs(Part {
            dev: dev.clone(),
            start: p.start(),
            len: p.len(),
        }) {
            fss.insert(slot, fs);
        }
    }
    let mut vols = Volumes::new();
    let root = fss.remove(&0).or_else(|| fss.remove(&7));
    let Some(root) = root else { return Ok(vols) };
    let fstab = root.stat("etc/fstab").and_then(|st| {
        disk_rofs::read_limited(root.open("etc/fstab")?.as_ref(), st.size, 64 << 10)
    });
    vols.mount("/", root);
    for line in String::from_utf8_lossy(&fstab.unwrap_or_default()).lines() {
        let mut f = line.split_whitespace();
        if let (Some(dev), Some(at)) = (f.next(), f.next()) {
            if let Some(fs) = fstab_slot(dev)
                .filter(|&s| s != 0)
                .and_then(|s| fss.remove(&s))
            {
                vols.mount(at, fs);
            }
        }
    }
    Ok(vols)
}

/// The result of looking at an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detected {
    Irix {
        version: String,
    },
    Linux {
        name: String,
        version: Option<String>,
    },
    OpenBsd {
        version: String,
    },
    NetBsd {
        version: String,
    },
    Windows {
        version: Option<String>,
    },
    Unknown,
}

impl std::fmt::Display for Detected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Detected::Irix { version } => write!(f, "IRIX {version}"),
            Detected::Linux {
                name,
                version: Some(v),
            } => write!(f, "{name} {v}"),
            Detected::Linux {
                name,
                version: None,
            } => write!(f, "{name}"),
            Detected::OpenBsd { version } => write!(f, "OpenBSD {version}"),
            Detected::NetBsd { version } => write!(f, "NetBSD {version}"),
            Detected::Windows { version: Some(v) } => write!(f, "Windows {v}"),
            Detected::Windows { version: None } => write!(f, "Windows"),
            Detected::Unknown => write!(f, "unknown"),
        }
    }
}

/// Opens the image at `path` (raw, CHD or qcow2) and detects what is on it.
pub fn detect_path(path: &std::path::Path) -> io::Result<Detected> {
    let (dev, size) = image::open(path)?;
    Ok(detect(&dev, size))
}

pub use win::ArcWindows;

/// The Windows on the image at `path` that SGI's Visual Workstation firmware
/// can start. Windows for an ordinary PC is none.
pub fn arc_windows(path: &std::path::Path) -> io::Result<Option<ArcWindows>> {
    arc_windows_in(std::fs::File::open(path)?, path)
}

/// As [`arc_windows`], for an open `file`; `path` finds a qcow2 image's backing file.
pub fn arc_windows_in(
    file: std::fs::File,
    path: &std::path::Path,
) -> io::Result<Option<ArcWindows>> {
    let (dev, info) = image::open_file(file, path)?;
    Ok(arc_windows_on(&dev, info.size))
}

pub fn arc_windows_on(dev: &Dev, size: u64) -> Option<ArcWindows> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (_, entries) = ptable::parse(dev, size)?;
        let parts: Vec<_> = entries
            .iter()
            .map(|entry| Part {
                dev: dev.clone(),
                start: entry.start,
                len: entry.len,
            })
            .collect();
        win::arc_windows(&parts)
    }))
    .unwrap_or_default()
}

/// Detects the system on a disk: an SGI volume header, a BSD disklabel, or
/// a bare file system. Read errors, and a panic in any reader, count as "not found".
pub fn detect(dev: &Dev, size: u64) -> Detected {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| detect_disk(dev, size)))
        .unwrap_or(Detected::Unknown)
}

fn detect_disk(dev: &Dev, size: u64) -> Detected {
    if let Ok(vols) = mount_sgi(dev, size) {
        if let Some(version) = irix_version(&vols) {
            return Detected::Irix { version };
        }
    }
    let parts = candidates(dev, size);
    for part in &parts {
        let Some(fs) = open_fs(part.clone()) else {
            continue;
        };
        let mut vols = Volumes::new();
        vols.mount("/", fs);
        if let Some(found) = identify(&vols) {
            return found;
        }
    }
    // Probe FAT/NTFS only after Unix/BSD filesystems so a Linux ESP does not shadow rootfs.
    if let Some(win) = win::detect(&parts) {
        return win;
    }
    if let Some(iso) = iso::detect(dev, size) {
        return iso;
    }
    Detected::Unknown
}

/// Byte ranges that may hold a file system: volume header partitions, GPT/MBR
/// partitions, BSD disklabel slots, then the whole disk for a bare file system.
fn candidates(dev: &Dev, size: u64) -> Vec<Part> {
    let mut head = vec![0u8; 1024];
    let n = dev.read_at(0, &mut head).unwrap_or(0);
    head.truncate(n);
    let part = |start: u64, len: u64| {
        (len > 0 && start.checked_add(len).is_some_and(|e| e <= size)).then(|| Part {
            dev: dev.clone(),
            start,
            len,
        })
    };
    let mut out = vec![];
    let add_label = |at: u64, out: &mut Vec<Part>| {
        let mut b = vec![0u8; 1024];
        let n = dev.read_at(at, &mut b).unwrap_or(0);
        if let Some(l) = label::find(&b[..n]) {
            for s in l.slots {
                if matches!(s.fstype, label::FS_BSDFFS | label::FS_EXT2FS) {
                    out.extend(part(s.offset * l.sector, s.size * l.sector));
                }
            }
        }
    };
    match dvh::parse(&head) {
        Ok(hdr) => {
            for p in hdr.partitions.iter().filter(|p| !p.is_empty()) {
                if matches!(p.kind, dvh::TYPE_VOLHDR | dvh::TYPE_VOLUME) {
                    continue;
                }
                out.extend(part(p.start(), p.len()));
                if p.kind == dvh::TYPE_BSD && p.start() < size {
                    add_label(p.start(), &mut out);
                }
            }
        }
        Err(_) => {
            if let Some((_, entries)) = ptable::parse(dev, size) {
                for e in &entries {
                    out.extend(part(e.start, e.len));
                    if e.bsd_label {
                        out.extend(ptable::bsd_label_parts(dev, e, size));
                    }
                }
            }
            add_label(0, &mut out);
        }
    }
    out.extend(part(0, size));
    let mut seen = HashSet::new();
    out.retain(|p| seen.insert((p.start, p.len)));
    out
}

/// The system a mounted root file system belongs to.
fn identify(vols: &Volumes) -> Option<Detected> {
    if let Some(version) = irix_version(vols) {
        return Some(Detected::Irix { version });
    }
    if let Some(found) = ["/etc/os-release", "/usr/lib/os-release"]
        .iter()
        .find_map(|f| vols.read_file(f, 64 << 10).ok())
        .and_then(|text| parse_os_release(&String::from_utf8_lossy(&text)))
    {
        return Some(found);
    }
    if let Some(found) = legacy_linux_release(vols) {
        return Some(found);
    }
    bsd_release(vols)
}

fn legacy_linux_release(vols: &Volumes) -> Option<Detected> {
    if let Ok(bytes) = vols.read_file("/etc/redhat-release", 4 << 10) {
        let text = String::from_utf8_lossy(&bytes);
        if let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
            if let Some((name, rest)) = line.split_once(" release ") {
                let version = rest.split_whitespace().next().map(str::to_string);
                return Some(Detected::Linux {
                    name: name.trim().to_string(),
                    version,
                });
            }
        }
    }
    if let Ok(bytes) = vols.read_file("/etc/SuSE-release", 4 << 10) {
        let text = String::from_utf8_lossy(&bytes);
        if let Some(first) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
            let base = first.split(" (").next().unwrap_or(first).trim();
            let version = text
                .lines()
                .find_map(|l| l.trim().strip_prefix("VERSION"))
                .and_then(|r| r.trim_start().strip_prefix('='))
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
            let name = version
                .as_deref()
                .and_then(|v| base.strip_suffix(&format!(" {v}")))
                .unwrap_or(base)
                .to_string();
            return Some(Detected::Linux { name, version });
        }
    }
    if let Ok(bytes) = vols.read_file("/etc/debian_version", 4 << 10) {
        let text = String::from_utf8_lossy(&bytes);
        if let Some(ver) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
            return Some(Detected::Linux {
                name: "Debian GNU/Linux".into(),
                version: Some(ver.to_string()),
            });
        }
    }
    None
}

/// The release is the kernel's version banner ("OpenBSD 6.9 (GENERIC) #1"), in
/// /bsd or /netbsd: every install has it there and it cannot be edited like /etc/motd.
fn bsd_release(vols: &Volumes) -> Option<Detected> {
    let (os, kernel) = [("OpenBSD", "/bsd"), ("NetBSD", "/netbsd")]
        .into_iter()
        .find(|(_, k)| {
            vols.stat(k)
                .is_ok_and(|st| st.file_type == disk_rofs::FileType::File)
        })?;
    let version = banner_version(&vols.read_file(kernel, 32 << 20).ok()?, os)?;
    Some(if os == "OpenBSD" {
        Detected::OpenBsd { version }
    } else {
        Detected::NetBsd { version }
    })
}

/// The release in the first "<os> X.Y... (" banner of a kernel image.
fn banner_version(kernel: &[u8], os: &str) -> Option<String> {
    let tag = format!("{os} ");
    kernel.windows(tag.len()).enumerate().find_map(|(i, w)| {
        if w != tag.as_bytes() {
            return None;
        }
        let rest = &kernel[i + tag.len()..];
        let end = rest
            .iter()
            .position(|c| !(c.is_ascii_alphanumeric() || b"._-".contains(c)))?;
        let token = std::str::from_utf8(&rest[..end]).ok()?;
        (rest[end..].starts_with(b" (")
            && token.len() <= 24
            && token.starts_with(|c: char| c.is_ascii_digit())
            && token.contains('.'))
        .then(|| token.to_string())
    })
}

/// The release the kernel carries. IRIX keeps its installed-product history in
/// a binary database this does not decode; the kernel names its release as a
/// stand-alone string ("5.3", or "6.5" then "6.5.22m").
fn irix_version(vols: &Volumes) -> Option<String> {
    let unix = vols.read_file("/unix", 16 << 20).ok()?;
    if !unix.windows(12).any(|w| w == b"IRIX Release") {
        return None;
    }
    kernel_release(&unix)
}

fn kernel_release(kernel: &[u8]) -> Option<String> {
    let is_release = |t: &str| {
        let mut parts = t.split('.');
        let (Some(major), Some(minor)) = (parts.next(), parts.next()) else {
            return false;
        };
        let patch = parts.next();
        let digits =
            |s: &str| !s.is_empty() && s.len() <= 2 && s.bytes().all(|c| c.is_ascii_digit());
        let patch_ok =
            patch.is_none_or(|p| digits(p.trim_end_matches(|c: char| c.is_ascii_lowercase())));
        matches!(major, "5" | "6") && digits(minor) && patch_ok && parts.next().is_none()
    };
    // The most specific release wins: "6.5.22m" over "6.5".
    kernel
        .split(|&c| c == 0)
        .filter_map(|t| std::str::from_utf8(t).ok())
        .filter(|t| is_release(t))
        .max_by_key(|t| t.matches('.').count())
        .map(String::from)
}

fn parse_os_release(text: &str) -> Option<Detected> {
    let field = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .map(|v| v.trim().trim_matches(['"', '\'']).to_string())
    };
    let name = field("NAME")?;
    let version = field("VERSION_ID")
        .or_else(|| field("VERSION"))
        .filter(|v| !v.is_empty());
    Some(Detected::Linux { name, version })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_release_prefers_the_specific_string() {
        assert_eq!(
            kernel_release(b"x\x006.5\x00\x006.5.22m\x00\x00y 5.0 z\x00"),
            Some("6.5.22m".into())
        );
        assert_eq!(kernel_release(b"\0\x005.3\0\0"), Some("5.3".into()));
        assert_eq!(kernel_release(b"nothing 5.3 here\0"), None);
    }

    #[test]
    fn os_release_falls_back_to_version() {
        let d = parse_os_release("NAME=\"Gentoo\"\nVERSION=\"2.15\"\n").unwrap();
        assert_eq!(
            d,
            Detected::Linux {
                name: "Gentoo".into(),
                version: Some("2.15".into())
            }
        );
    }

    #[test]
    fn legacy_linux_release_files_and_windows_display() {
        struct MemBytes(&'static [u8]);
        impl disk_rofs::ReadAt for MemBytes {
            fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
                let start = (offset as usize).min(self.0.len());
                let n = (self.0.len() - start).min(buf.len());
                buf[..n].copy_from_slice(&self.0[start..start + n]);
                Ok(n)
            }
        }
        struct MemFileFs {
            path: &'static str,
            data: &'static [u8],
        }
        impl ReadFs for MemFileFs {
            fn stat(&self, path: &str) -> io::Result<disk_rofs::Stat> {
                if path == self.path {
                    Ok(disk_rofs::Stat {
                        file_type: disk_rofs::FileType::File,
                        size: self.data.len() as u64,
                    })
                } else if path == "etc" || path == "." {
                    Ok(disk_rofs::Stat {
                        file_type: disk_rofs::FileType::Dir,
                        size: 0,
                    })
                } else {
                    Err(io::Error::from(io::ErrorKind::NotFound))
                }
            }
            fn read_dir(&self, _: &str) -> io::Result<Vec<disk_rofs::DirEntry>> {
                Ok(Vec::new())
            }
            fn open(&self, path: &str) -> io::Result<Box<dyn disk_rofs::ReadAt>> {
                if path == self.path {
                    Ok(Box::new(MemBytes(self.data)))
                } else {
                    Err(io::Error::from(io::ErrorKind::NotFound))
                }
            }
            fn read_link(&self, _: &str) -> io::Result<String> {
                Err(io::Error::from(io::ErrorKind::NotFound))
            }
        }

        let probe = |path, data| {
            let mut vols = Volumes::new();
            vols.mount("/", Box::new(MemFileFs { path, data }));
            identify(&vols)
        };
        assert_eq!(
            probe(
                "etc/SuSE-release",
                b"SUSE LINUX Enterprise Server 9 (ia64)\nVERSION = 9\nPATCHLEVEL = 4\n"
            ),
            Some(Detected::Linux {
                name: "SUSE LINUX Enterprise Server".into(),
                version: Some("9".into()),
            })
        );
        assert_eq!(
            probe(
                "etc/redhat-release",
                b"Red Hat Enterprise Linux AS release 4 (Nahant Update 8)\n"
            ),
            Some(Detected::Linux {
                name: "Red Hat Enterprise Linux AS".into(),
                version: Some("4".into()),
            })
        );
        assert_eq!(
            probe("etc/debian_version", b"5.0.10\n"),
            Some(Detected::Linux {
                name: "Debian GNU/Linux".into(),
                version: Some("5.0.10".into()),
            })
        );
        assert_eq!(
            Detected::Windows {
                version: Some("2000".into())
            }
            .to_string(),
            "Windows 2000"
        );
        assert_eq!(Detected::Windows { version: None }.to_string(), "Windows");
    }
}
