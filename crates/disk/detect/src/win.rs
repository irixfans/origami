//! Windows detection across NTFS boot sectors and FAT ARC/PC system volumes.

use crate::fat::{FatEntry, FatVol};
use crate::Detected;
use disk_rofs::{Part, ReadAt};

fn read_prefix(part: &Part, max_len: usize) -> Vec<u8> {
    let want = part.len.min(max_len as u64) as usize;
    let mut buf = vec![0u8; want];
    let mut done = 0;
    while done < buf.len() {
        match part.read_at(done as u64, &mut buf[done..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => done += n,
        }
    }
    buf.truncate(done);
    buf
}

pub fn is_ntfs(part: &Part) -> bool {
    let b = read_prefix(part, 512);
    if b.len() < 512 || &b[3..11] != b"NTFS    " || b[510..512] != [0x55, 0xAA] {
        return false;
    }
    let bps = u16::from_le_bytes([b[11], b[12]]);
    let spc = b[13];
    bps.is_power_of_two() && (512..=4096).contains(&bps) && spc.is_power_of_two() && spc <= 128
}

fn ntfs_has_boot_marker(part: &Part) -> bool {
    let boot = read_prefix(part, 8192);
    boot.windows(5).any(|w| w == b"NTLDR")
        || boot.windows(7).any(|w| w == b"BOOTMGR")
        || boot.windows(10).any(|w| w == b"N\0T\0L\0D\0R\0")
        || boot.windows(14).any(|w| w == b"B\0O\0O\0T\0M\0G\0R\0")
}

fn version_from_hint(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("windows 2000")
        || lower.contains("win2000")
        || lower.contains("w2k")
        || lower.contains("winnt50")
    {
        Some("2000".into())
    } else if lower.contains("winnt40") || lower.contains("windows nt 4") {
        Some("NT 4.0".into())
    } else if lower.contains("windows xp") || lower.contains("winxp") {
        Some("XP".into())
    } else {
        None
    }
}

/// The folders to look in on one disk, of the many that a made-up image can have.
const MAX_FOLDERS: usize = 64;

fn named<'a>(entries: &'a [FatEntry], name: &str) -> Option<&'a FatEntry> {
    let mut entries = entries.iter();
    entries.find(|entry| entry.name.eq_ignore_ascii_case(name))
}

/// `left` is how many more folders to look in.
fn detect_fat_windows(vol: &FatVol, left: &mut usize) -> Option<Option<String>> {
    // VisWS ARC boot files live on a FAT16 SYSTEM volume (without requiring boot.ini).
    let arc_root =
        vol.exists("osloader.exe") || vol.exists("arcldr.exe") || vol.exists("arcsetup.exe");

    let mut os_arc = false;
    let mut version = None;
    if let Some(os_entries) = vol.read_dir("os") {
        for e in os_entries.iter().filter(|e| e.is_dir).take(*left) {
            *left -= 1;
            let lower = e.name.to_ascii_lowercase();
            let sub_loader = named(&vol.list(e), "osloader.exe").is_some();
            if sub_loader || lower.starts_with("winnt") || lower.starts_with("win2000") {
                os_arc = true;
                if version.is_none() {
                    version = version_from_hint(&e.name);
                }
            }
        }
    }
    if arc_root || os_arc {
        return Some(version);
    }

    if vol.exists("ntldr") && (vol.exists("boot.ini") || vol.exists("ntdetect.com")) {
        let ver = vol
            .read_file("boot.ini", 16 * 1024)
            .and_then(|b| version_from_hint(&String::from_utf8_lossy(&b)));
        return Some(ver);
    }
    if (vol.exists("bootmgr") && vol.exists("boot/bcd"))
        || vol.exists("efi/microsoft/boot/bootmgfw.efi")
        || vol.exists("winnt/system32")
        || vol.exists("windows/system32")
    {
        return Some(None);
    }
    None
}

/// Windows as SGI's Visual Workstation firmware starts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArcWindows {
    /// `NT 4.0` or `2000`, when the loader's folder says.
    pub version: Option<String>,
    /// The loader's folder and name, such as `\os\winnt40\arcldr.exe`; none
    /// when each of several Windows has its own.
    pub loader: Option<String>,
    /// The partitions holding the loader and Windows, counted from 1 as the
    /// firmware does: primary ones, then logical ones.
    pub loader_partition: usize,
    /// None when no partition, or more than one, could have Windows.
    pub windows_partition: Option<usize>,
}

/// `left` is how many more folders to look in.
fn arc_loader(vol: &FatVol, left: &mut usize) -> Option<(Option<String>, Option<String>)> {
    let loader = |entries: &[FatEntry]| {
        let mut names = ["arcldr.exe", "osloader.exe"].into_iter();
        names.find(|name| named(entries, name).is_some())
    };
    let root = vol.read_dir("")?;
    let os = named(&root, "os").filter(|os| os.is_dir);
    let folders = os.map_or_else(Vec::new, |os| vol.list(os));
    let mut found = None;
    for entry in folders.iter().filter(|entry| entry.is_dir).take(*left) {
        *left -= 1;
        if let Some(name) = loader(&vol.list(entry)) {
            let folder = entry.name.to_ascii_lowercase();
            if found.is_some() {
                return Some((None, None));
            }
            let path = format!("\\os\\{folder}\\{name}");
            found = Some((version_from_hint(&folder), Some(path)));
        }
    }
    found.or_else(|| loader(&root).map(|name| (None, Some(format!("\\{name}")))))
}

pub fn arc_windows(parts: &[Part]) -> Option<ArcWindows> {
    let volumes: Vec<_> = parts
        .iter()
        .map(|part| FatVol::open(part.clone()))
        .collect();
    let mut loaders = volumes.iter().enumerate();
    let mut left = MAX_FOLDERS;
    let (at, (version, loader)) =
        loaders.find_map(|(at, vol)| Some((at, arc_loader(vol.as_ref()?, &mut left)?)))?;
    let has_windows = |vol: &Option<FatVol>| {
        let vol = vol.as_ref();
        vol.is_some_and(|vol| vol.exists("winnt/system32"))
    };
    // NTFS is not read, so of several nothing says which has Windows.
    let windows = volumes.iter().position(has_windows).or_else(|| {
        let mut ntfs = (0..parts.len()).filter(|at| is_ntfs(&parts[*at]));
        ntfs.next().filter(|_| ntfs.next().is_none())
    });
    Some(ArcWindows {
        version,
        loader,
        loader_partition: at + 1,
        windows_partition: windows.map(|at| at + 1),
    })
}

pub fn probe_fs_name(part: &Part) -> Option<&'static str> {
    if is_ntfs(part) {
        return Some("ntfs");
    }
    FatVol::open(part.clone()).map(|f| f.kind.name())
}

pub fn detect(parts: &[Part]) -> Option<Detected> {
    let mut left = MAX_FOLDERS;
    let mut saw_system_fat = false;
    let mut ntfs_count = 0usize;
    let mut saw_ntfs_boot = false;

    for part in parts {
        if is_ntfs(part) {
            ntfs_count += 1;
            if ntfs_has_boot_marker(part) {
                saw_ntfs_boot = true;
            }
            continue;
        }
        if let Some(fat) = FatVol::open(part.clone()) {
            if let Some(version) = detect_fat_windows(&fat, &mut left) {
                return Some(Detected::Windows { version });
            }
            if fat
                .volume_label()
                .is_some_and(|l| l.eq_ignore_ascii_case("SYSTEM"))
            {
                saw_system_fat = true;
            }
        }
    }

    if saw_ntfs_boot || (ntfs_count > 0 && saw_system_fat) {
        return Some(Detected::Windows { version: None });
    }
    None
}
