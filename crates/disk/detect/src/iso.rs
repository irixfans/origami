//! Minimal ISO9660 Primary Volume Descriptor and install-media detection.

use crate::Detected;
use disk_rofs::Dev;

const PVD_OFFSET: u64 = 32768;
const SECTOR: usize = 2048;

#[derive(Clone, Debug)]
struct IsoEntry {
    name: String,
    is_dir: bool,
    lba: u64,
    len: usize,
}

fn read_all(dev: &Dev, offset: u64, buf: &mut [u8]) -> bool {
    let mut done = 0;
    while done < buf.len() {
        match dev.read_at(offset + done as u64, &mut buf[done..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => done += n,
        }
    }
    true
}

pub fn is_pvd(dev: &Dev, size: u64) -> bool {
    read_pvd(dev, size).is_some()
}

fn read_pvd(dev: &Dev, size: u64) -> Option<[u8; SECTOR]> {
    if size < PVD_OFFSET + SECTOR as u64 {
        return None;
    }
    let mut pvd = [0u8; SECTOR];
    if !read_all(dev, PVD_OFFSET, &mut pvd) {
        return None;
    }
    if pvd[0] != 0x01 || &pvd[1..6] != b"CD001" || pvd[6] != 0x01 || pvd[7] != 0x00 {
        return None;
    }
    let blk_le = u16::from_le_bytes([pvd[128], pvd[129]]);
    let blk_be = u16::from_be_bytes([pvd[130], pvd[131]]);
    (blk_le == SECTOR as u16 && blk_be == SECTOR as u16).then_some(pvd)
}

fn read_dir(dev: &Dev, size: u64, lba: u64, len: usize) -> Vec<IsoEntry> {
    let clamped = len.min(64 * 1024);
    let Some(off) = lba.checked_mul(SECTOR as u64) else {
        return Vec::new();
    };
    if off.checked_add(clamped as u64).is_none_or(|e| e > size) {
        return Vec::new();
    }
    let mut buf = vec![0u8; clamped];
    if !read_all(dev, off, &mut buf) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        let rec_len = buf[pos] as usize;
        if rec_len == 0 {
            let next_sec = ((pos / SECTOR) + 1) * SECTOR;
            if next_sec >= buf.len() {
                break;
            }
            pos = next_sec;
            continue;
        }
        if rec_len < 34 || pos + rec_len > buf.len() {
            break;
        }
        let rec = &buf[pos..pos + rec_len];
        let name_len = rec[32] as usize;
        if 33 + name_len <= rec_len {
            let raw_name = &rec[33..33 + name_len];
            if raw_name != [0] && raw_name != [1] {
                let s = String::from_utf8_lossy(raw_name);
                let clean = s.split(';').next().unwrap_or(&s).trim_end_matches('.');
                let child_lba = u32::from_le_bytes([rec[2], rec[3], rec[4], rec[5]]) as u64;
                let child_len = u32::from_le_bytes([rec[10], rec[11], rec[12], rec[13]]) as usize;
                out.push(IsoEntry {
                    name: clean.to_string(),
                    is_dir: rec[25] & 0x02 != 0,
                    lba: child_lba,
                    len: child_len,
                });
            }
        }
        pos += rec_len;
    }
    out
}

fn read_file(dev: &Dev, size: u64, entry: &IsoEntry, max_bytes: usize) -> Option<Vec<u8>> {
    if entry.is_dir {
        return None;
    }
    let want = entry.len.min(max_bytes);
    let off = entry.lba.checked_mul(SECTOR as u64)?;
    if off.checked_add(want as u64).is_none_or(|e| e > size) {
        return None;
    }
    let mut buf = vec![0u8; want];
    read_all(dev, off, &mut buf).then_some(buf)
}

fn parse_disk_info(text: &str) -> Option<Detected> {
    let line = text.lines().next()?.trim();
    if line.is_empty() {
        return None;
    }
    let mut tokens = line.split_whitespace();
    let mut name_parts = Vec::new();
    let mut version = None;
    for tok in tokens.by_ref() {
        if tok.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
            version = Some(tok.to_string());
            break;
        }
        name_parts.push(tok);
    }
    let name = name_parts.join(" ");
    if name.is_empty() {
        return None;
    }
    Some(Detected::Linux { name, version })
}

pub fn detect(dev: &Dev, size: u64) -> Option<Detected> {
    let pvd = read_pvd(dev, size)?;
    let root_rec = &pvd[156..190];
    if root_rec[0] < 34 {
        return None;
    }
    let root_lba = u32::from_le_bytes([root_rec[2], root_rec[3], root_rec[4], root_rec[5]]) as u64;
    let root_len =
        u32::from_le_bytes([root_rec[10], root_rec[11], root_rec[12], root_rec[13]]) as usize;
    let entries = read_dir(dev, size, root_lba, root_len);

    let find = |name: &str| {
        entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            .cloned()
    };

    if let Some(arch) = find("i386")
        .or_else(|| find("amd64"))
        .or_else(|| find("ia64"))
    {
        if arch.is_dir {
            let sub = read_dir(dev, size, arch.lba, arch.len);
            let has_win = sub.iter().any(|e| {
                e.name.eq_ignore_ascii_case("setupldr.bin")
                    || e.name.eq_ignore_ascii_case("txtsetup.sif")
                    || e.name.eq_ignore_ascii_case("osloader.exe")
                    || e.name.eq_ignore_ascii_case("winnt.exe")
            });
            if has_win {
                return Some(Detected::Windows { version: None });
            }
        }
    }
    if let Some(sources) = find("sources").filter(|e| e.is_dir) {
        let sub = read_dir(dev, size, sources.lba, sources.len);
        if sub.iter().any(|e| {
            e.name.eq_ignore_ascii_case("install.wim")
                || e.name.eq_ignore_ascii_case("install.esd")
                || e.name.eq_ignore_ascii_case("boot.wim")
        }) {
            return Some(Detected::Windows { version: None });
        }
    }
    if find("arcldr.exe").is_some() || find("osloader.exe").is_some() {
        return Some(Detected::Windows { version: None });
    }

    if let Some(disk_dir) = find(".disk").filter(|e| e.is_dir) {
        let sub = read_dir(dev, size, disk_dir.lba, disk_dir.len);
        if let Some(info) = sub.iter().find(|e| e.name.eq_ignore_ascii_case("info")) {
            if let Some(bytes) = read_file(dev, size, info, 4096) {
                if let Some(found) = parse_disk_info(&String::from_utf8_lossy(&bytes)) {
                    return Some(found);
                }
            }
        }
    }

    let vol_id = String::from_utf8_lossy(&pvd[40..72]).trim().to_string();
    let sys_id = String::from_utf8_lossy(&pvd[8..40]).trim().to_string();
    if (find("isolinux").is_some()
        || find("casper").is_some()
        || sys_id.eq_ignore_ascii_case("LINUX"))
        && !vol_id.is_empty()
    {
        return Some(Detected::Linux {
            name: vol_id,
            version: None,
        });
    }
    None
}
