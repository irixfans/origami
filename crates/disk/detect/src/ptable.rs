//! GPT and MBR partition tables, including bounded EBR logical chains.

use crate::label;
use disk_rofs::{Dev, Part};
use std::collections::HashSet;

const SECTOR: u64 = 512;
const MAX_GPT_ENTRIES: usize = 1024;
const MAX_EBR_CHAIN: usize = 64;

const GPT_EFI: [u8; 16] = [
    0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
];
const GPT_LINUX: [u8; 16] = [
    0xAF, 0x3D, 0xC6, 0x0F, 0x83, 0x84, 0x72, 0x47, 0x8E, 0x79, 0x3D, 0x69, 0xD8, 0x47, 0x7D, 0xE4,
];
const GPT_MS_DATA: [u8; 16] = [
    0xA2, 0xA0, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44, 0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableKind {
    Gpt,
    Mbr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub slot: Option<usize>,
    pub kind: String,
    pub start: u64,
    pub len: u64,
    pub bsd_label: bool,
}

pub fn parse(dev: &Dev, size: u64) -> Option<(TableKind, Vec<Entry>)> {
    if let Some(entries) = parse_gpt(dev, size) {
        return Some((TableKind::Gpt, entries));
    }
    parse_mbr(dev, size).map(|entries| (TableKind::Mbr, entries))
}

fn read_exact_opt(dev: &Dev, offset: u64, buf: &mut [u8]) -> bool {
    let mut done = 0;
    while done < buf.len() {
        match dev.read_at(offset + done as u64, &mut buf[done..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => done += n,
        }
    }
    true
}

fn bounded_part(start: u64, len: u64, size: u64) -> Option<(u64, u64)> {
    (len > 0 && start.checked_add(len).is_some_and(|e| e <= size)).then_some((start, len))
}

fn gpt_kind(guid: &[u8]) -> String {
    if guid == GPT_EFI {
        "efi".into()
    } else if guid == GPT_LINUX {
        "linux".into()
    } else if guid == GPT_MS_DATA {
        "msdata".into()
    } else {
        "gpt".into()
    }
}

fn parse_gpt(dev: &Dev, size: u64) -> Option<Vec<Entry>> {
    // Try standard 512-byte LBA 1 first, then 4096-byte 4Kn LBA 1.
    for sector in [512u64, 4096] {
        let mut hdr = [0u8; 92];
        if size < sector + 92 || !read_exact_opt(dev, sector, &mut hdr) {
            continue;
        }
        if &hdr[0..8] != b"EFI PART" {
            continue;
        }
        let hdr_size = u32::from_le_bytes(hdr[12..16].try_into().ok()?) as usize;
        let entry_lba = u64::from_le_bytes(hdr[72..80].try_into().ok()?);
        let num_entries = u32::from_le_bytes(hdr[80..84].try_into().ok()?) as usize;
        let entry_size = u32::from_le_bytes(hdr[84..88].try_into().ok()?) as usize;
        if !(92..=sector as usize).contains(&hdr_size) || !(128..=4096).contains(&entry_size) {
            continue;
        }
        let count = num_entries.min(MAX_GPT_ENTRIES);
        let array_off = entry_lba.checked_mul(sector)?;
        let array_len = (count as u64).checked_mul(entry_size as u64)?;
        if array_off.checked_add(array_len).is_none_or(|e| e > size) {
            continue;
        }
        let mut raw = vec![0u8; array_len as usize];
        if !read_exact_opt(dev, array_off, &mut raw) {
            continue;
        }
        let mut entries = Vec::new();
        for (slot, chunk) in raw.chunks_exact(entry_size).enumerate() {
            let guid = &chunk[0..16];
            if guid.iter().all(|&b| b == 0) {
                continue;
            }
            let first = u64::from_le_bytes(chunk[32..40].try_into().ok()?);
            let last = u64::from_le_bytes(chunk[40..48].try_into().ok()?);
            if last < first {
                continue;
            }
            let Some(start) = first.checked_mul(sector) else {
                continue;
            };
            let Some(len) = (last - first)
                .checked_add(1)
                .and_then(|n| n.checked_mul(sector))
            else {
                continue;
            };
            if bounded_part(start, len, size).is_none() {
                continue;
            }
            entries.push(Entry {
                slot: Some(slot),
                kind: gpt_kind(guid),
                start,
                len,
                bsd_label: false,
            });
        }
        return Some(entries);
    }
    None
}

fn is_extended(sys: u8) -> bool {
    matches!(sys, 0x05 | 0x0F | 0x85)
}

fn is_bsd_slice(sys: u8) -> bool {
    matches!(sys, 0xA5 | 0xA6 | 0xA9)
}

fn mbr_entry(bytes: &[u8]) -> (u8, u8, u64, u64) {
    let status = bytes[0];
    let sys = bytes[4];
    let lba = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as u64;
    let count = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as u64;
    (status, sys, lba, count)
}

fn parse_mbr(dev: &Dev, size: u64) -> Option<Vec<Entry>> {
    let mut mbr = [0u8; 512];
    if size < SECTOR || !read_exact_opt(dev, 0, &mut mbr) || mbr[510..512] != [0x55, 0xAA] {
        return None;
    }
    // Reject VBR boot sectors whose boot code overlaps the partition table.
    let raw_entries: Vec<_> = (0..4).map(|i| mbr_entry(&mbr[446 + i * 16..])).collect();
    if raw_entries
        .iter()
        .any(|(status, _, _, _)| !matches!(status, 0x00 | 0x80))
    {
        return None;
    }
    let mut entries = Vec::new();
    let mut extended_bases = Vec::new();
    for (slot, (_, sys, lba, count)) in raw_entries.into_iter().enumerate() {
        if sys == 0 || lba == 0 || count == 0 {
            continue;
        }
        if is_extended(sys) {
            extended_bases.push(lba);
            continue;
        }
        let Some((start, len)) = lba
            .checked_mul(SECTOR)
            .zip(count.checked_mul(SECTOR))
            .and_then(|(s, l)| bounded_part(s, l, size))
        else {
            continue;
        };
        entries.push(Entry {
            slot: Some(slot),
            kind: format!("mbr-0x{sys:02x}"),
            start,
            len,
            bsd_label: is_bsd_slice(sys),
        });
    }

    let mut next_slot = 4usize;
    for base_lba in extended_bases {
        let mut cur_lba = base_lba;
        let mut seen = HashSet::new();
        for _ in 0..MAX_EBR_CHAIN {
            if !seen.insert(cur_lba) {
                break;
            }
            let Some(ebr_off) = cur_lba.checked_mul(SECTOR) else {
                break;
            };
            let mut ebr = [0u8; 512];
            if ebr_off + SECTOR > size
                || !read_exact_opt(dev, ebr_off, &mut ebr)
                || ebr[510..512] != [0x55, 0xAA]
            {
                break;
            }
            let (st0, sys0, lba0, count0) = mbr_entry(&ebr[446..462]);
            if matches!(st0, 0x00 | 0x80) && sys0 != 0 && !is_extended(sys0) && count0 > 0 {
                if let Some((start, len)) = cur_lba
                    .checked_add(lba0)
                    .and_then(|s| s.checked_mul(SECTOR))
                    .zip(count0.checked_mul(SECTOR))
                    .and_then(|(s, l)| bounded_part(s, l, size))
                {
                    entries.push(Entry {
                        slot: Some(next_slot),
                        kind: format!("mbr-0x{sys0:02x}"),
                        start,
                        len,
                        bsd_label: is_bsd_slice(sys0),
                    });
                    next_slot += 1;
                }
            }
            let (st1, sys1, lba1, _) = mbr_entry(&ebr[462..478]);
            if !matches!(st1, 0x00 | 0x80) || !is_extended(sys1) || lba1 == 0 {
                break;
            }
            let Some(next_lba) = base_lba.checked_add(lba1) else {
                break;
            };
            cur_lba = next_lba;
        }
    }

    (!entries.is_empty()).then_some(entries)
}

/// Reads any BSD disklabel inside an MBR BSD slice (`0xA5`/`0xA6`/`0xA9`).
pub fn bsd_label_parts(dev: &Dev, entry: &Entry, size: u64) -> Vec<Part> {
    let mut b = vec![0u8; 1024];
    let n = dev.read_at(entry.start, &mut b).unwrap_or(0);
    let Some(l) = label::find(&b[..n]) else {
        return Vec::new();
    };
    l.slots
        .into_iter()
        .filter(|s| matches!(s.fstype, label::FS_BSDFFS | label::FS_EXT2FS) && s.size > 0)
        .filter_map(|s| {
            let start = s.offset.checked_mul(l.sector)?;
            let len = s.size.checked_mul(l.sector)?;
            bounded_part(start, len, size).map(|(start, len)| Part {
                dev: dev.clone(),
                start,
                len,
            })
        })
        .collect()
}
