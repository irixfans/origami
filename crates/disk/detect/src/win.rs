//! Windows detection across NTFS boot sectors and FAT ARC/PC system volumes.

use crate::fat::FatVol;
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
    if lower.contains("windows 2000") || lower.contains("win2000") || lower.contains("w2k") {
        Some("2000".into())
    } else if lower.contains("winnt40") || lower.contains("windows nt 4") {
        Some("NT 4.0".into())
    } else if lower.contains("windows xp") || lower.contains("winxp") {
        Some("XP".into())
    } else {
        None
    }
}

fn detect_fat_windows(vol: &FatVol) -> Option<Option<String>> {
    // VisWS ARC boot files live on a FAT16 SYSTEM volume (without requiring boot.ini).
    let arc_root =
        vol.exists("osloader.exe") || vol.exists("arcldr.exe") || vol.exists("arcsetup.exe");

    let mut os_arc = false;
    let mut version = None;
    if let Some(os_entries) = vol.read_dir("os") {
        for e in os_entries.iter().filter(|e| e.is_dir) {
            let lower = e.name.to_ascii_lowercase();
            let sub_loader = vol.exists(&format!("os/{}/osloader.exe", e.name));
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

pub fn probe_fs_name(part: &Part) -> Option<&'static str> {
    if is_ntfs(part) {
        return Some("ntfs");
    }
    FatVol::open(part.clone()).map(|f| f.kind.name())
}

pub fn detect(parts: &[Part]) -> Option<Detected> {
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
            if let Some(version) = detect_fat_windows(&fat) {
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
