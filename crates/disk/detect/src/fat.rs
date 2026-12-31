//! Minimal read-only FAT12/FAT16/FAT32 reader for OS boot detection.

use disk_rofs::{Part, ReadAt};
use std::collections::HashSet;

const MAX_DIR_BYTES: usize = 4 * 1024 * 1024;
const MAX_DIR_CLUSTERS: usize = 256;
const MAX_FILE_CLUSTERS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatKind {
    Fat12,
    Fat16,
    Fat32,
}

impl FatKind {
    pub fn name(self) -> &'static str {
        match self {
            FatKind::Fat12 => "fat12",
            FatKind::Fat16 => "fat16",
            FatKind::Fat32 => "fat32",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FatEntry {
    pub name: String,
    pub is_dir: bool,
    pub cluster: u32,
    pub size: u32,
}

pub struct FatVol {
    part: Part,
    pub kind: FatKind,
    bps: u64,
    spc: u64,
    fat_offset: u64,
    root_dir_offset: u64,
    root_dir_sectors: u64,
    root_cluster: u32,
    first_data_byte: u64,
    bpb_label: Option<String>,
}

fn read_all(part: &Part, offset: u64, buf: &mut [u8]) -> bool {
    let mut done = 0;
    while done < buf.len() {
        match part.read_at(offset + done as u64, &mut buf[done..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => done += n,
        }
    }
    true
}

fn clean_label(raw: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(raw).trim().to_string();
    (!s.is_empty() && s != "NO NAME").then_some(s)
}

impl FatVol {
    pub fn open(part: Part) -> Option<Self> {
        let mut b = [0u8; 512];
        if part.len < 512 || !read_all(&part, 0, &mut b) {
            return None;
        }
        if !matches!(b[0], 0xEB | 0xE9) || b[510..512] != [0x55, 0xAA] {
            return None;
        }
        if &b[3..11] == b"NTFS    " {
            return None;
        }
        let bps = u16::from_le_bytes([b[11], b[12]]) as u64;
        let spc = b[13] as u64;
        let reserved = u16::from_le_bytes([b[14], b[15]]) as u64;
        let num_fats = b[16] as u64;
        let root_entries = u16::from_le_bytes([b[17], b[18]]) as u64;
        let tot16 = u16::from_le_bytes([b[19], b[20]]) as u64;
        let fat16 = u16::from_le_bytes([b[22], b[23]]) as u64;
        let tot32 = u32::from_le_bytes([b[32], b[33], b[34], b[35]]) as u64;
        let fat32 = u32::from_le_bytes([b[36], b[37], b[38], b[39]]) as u64;

        if !bps.is_power_of_two()
            || !(512..=4096).contains(&bps)
            || !spc.is_power_of_two()
            || spc > 128
            || reserved == 0
            || !(1..=4).contains(&num_fats)
        {
            return None;
        }
        let fat_sz = if fat16 != 0 { fat16 } else { fat32 };
        let tot_sec = if tot16 != 0 { tot16 } else { tot32 };
        if fat_sz == 0 || tot_sec == 0 {
            return None;
        }
        let root_dir_sectors = (root_entries * 32).div_ceil(bps);
        let sys_sectors = reserved
            .checked_add(num_fats.checked_mul(fat_sz)?)?
            .checked_add(root_dir_sectors)?;
        let data_sectors = tot_sec.checked_sub(sys_sectors)?;
        let clusters = data_sectors / spc;
        if clusters == 0 {
            return None;
        }
        let first_data_byte = sys_sectors.checked_mul(bps)?;
        if first_data_byte >= part.len {
            return None;
        }

        let (kind, root_cluster, bpb_label) = if clusters < 4085 {
            let label = (b[38] == 0x29).then(|| clean_label(&b[43..54])).flatten();
            (FatKind::Fat12, 0, label)
        } else if clusters < 65525 {
            if root_entries == 0 {
                return None;
            }
            let label = (b[38] == 0x29).then(|| clean_label(&b[43..54])).flatten();
            (FatKind::Fat16, 0, label)
        } else {
            let root_cluster = u32::from_le_bytes([b[44], b[45], b[46], b[47]]);
            if root_cluster < 2 {
                return None;
            }
            let label = (b[66] == 0x29).then(|| clean_label(&b[71..82])).flatten();
            (FatKind::Fat32, root_cluster, label)
        };

        Some(Self {
            part,
            kind,
            bps,
            spc,
            fat_offset: reserved * bps,
            root_dir_offset: (reserved + num_fats * fat_sz) * bps,
            root_dir_sectors,
            root_cluster,
            first_data_byte,
            bpb_label,
        })
    }

    pub fn volume_label(&self) -> Option<String> {
        let (_, root_label) = self.read_root_raw();
        root_label.or_else(|| self.bpb_label.clone())
    }

    pub fn read_dir(&self, path: &str) -> Option<Vec<FatEntry>> {
        let mut entries = self.read_root_raw().0;
        for comp in path.split(['/', '\\']).filter(|c| !c.is_empty()) {
            let sub = entries
                .into_iter()
                .find(|e| e.is_dir && e.name.eq_ignore_ascii_case(comp))?;
            entries = self.read_cluster_dir(sub.cluster);
        }
        Some(entries)
    }

    pub fn list(&self, folder: &FatEntry) -> Vec<FatEntry> {
        self.read_cluster_dir(folder.cluster)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.find_entry(path).is_some()
    }

    pub fn read_file(&self, path: &str, max_bytes: usize) -> Option<Vec<u8>> {
        let entry = self.find_entry(path)?;
        if entry.is_dir {
            return None;
        }
        let want = (entry.size as usize).min(max_bytes);
        if want == 0 {
            return Some(Vec::new());
        }
        let mut data = self.read_chain(entry.cluster, want, MAX_FILE_CLUSTERS);
        data.truncate(want);
        Some(data)
    }

    fn find_entry(&self, path: &str) -> Option<FatEntry> {
        let comps: Vec<_> = path.split(['/', '\\']).filter(|c| !c.is_empty()).collect();
        let (last, parents) = comps.split_last()?;
        let mut entries = self.read_root_raw().0;
        for &comp in parents {
            let sub = entries
                .into_iter()
                .find(|e| e.is_dir && e.name.eq_ignore_ascii_case(comp))?;
            entries = self.read_cluster_dir(sub.cluster);
        }
        entries
            .into_iter()
            .find(|e| e.name.eq_ignore_ascii_case(last))
    }

    fn read_root_raw(&self) -> (Vec<FatEntry>, Option<String>) {
        if self.kind == FatKind::Fat32 {
            let raw = self.read_chain(self.root_cluster, MAX_DIR_BYTES, MAX_DIR_CLUSTERS);
            parse_dir(&raw)
        } else {
            let len = (self.root_dir_sectors * self.bps) as usize;
            let mut raw = vec![0u8; len.min(512 * 1024)];
            if !read_all(&self.part, self.root_dir_offset, &mut raw) {
                return (Vec::new(), None);
            }
            parse_dir(&raw)
        }
    }

    fn read_cluster_dir(&self, cluster: u32) -> Vec<FatEntry> {
        if cluster < 2 {
            return Vec::new();
        }
        let raw = self.read_chain(cluster, MAX_DIR_BYTES, MAX_DIR_CLUSTERS);
        parse_dir(&raw).0
    }

    fn next_cluster(&self, cluster: u32) -> Option<u32> {
        let c = cluster as u64;
        match self.kind {
            FatKind::Fat12 => {
                let mut pair = [0u8; 2];
                read_all(&self.part, self.fat_offset + c + c / 2, &mut pair).then_some(())?;
                let val = u16::from_le_bytes(pair);
                let next = if c.is_multiple_of(2) {
                    val & 0x0FFF
                } else {
                    val >> 4
                } as u32;
                (2..0x0FF8).contains(&next).then_some(next)
            }
            FatKind::Fat16 => {
                let mut pair = [0u8; 2];
                read_all(&self.part, self.fat_offset + c * 2, &mut pair).then_some(())?;
                let next = u16::from_le_bytes(pair) as u32;
                (2..0xFFF8).contains(&next).then_some(next)
            }
            FatKind::Fat32 => {
                let mut word = [0u8; 4];
                read_all(&self.part, self.fat_offset + c * 4, &mut word).then_some(())?;
                let next = u32::from_le_bytes(word) & 0x0FFF_FFFF;
                (2..0x0FFF_FFF8).contains(&next).then_some(next)
            }
        }
    }

    fn read_chain(&self, start: u32, max_bytes: usize, max_clusters: usize) -> Vec<u8> {
        let cluster_bytes = (self.spc * self.bps) as usize;
        let mut out = Vec::new();
        let mut cur = Some(start);
        let mut seen = HashSet::new();
        for _ in 0..max_clusters {
            let Some(c) = cur else { break };
            if c < 2 || !seen.insert(c) || out.len() >= max_bytes {
                break;
            }
            let Some(off) = (c as u64)
                .checked_sub(2)
                .and_then(|idx| idx.checked_mul(cluster_bytes as u64))
                .and_then(|rel| self.first_data_byte.checked_add(rel))
            else {
                break;
            };
            let mut buf = vec![0u8; cluster_bytes];
            if !read_all(&self.part, off, &mut buf) {
                break;
            }
            out.extend_from_slice(&buf);
            cur = self.next_cluster(c);
        }
        out
    }
}

fn short_name(raw: &[u8]) -> String {
    let mut base = raw[0..8].to_vec();
    if base[0] == 0x05 {
        base[0] = 0xE5;
    }
    let name = String::from_utf8_lossy(&base).trim_end().to_string();
    let ext = String::from_utf8_lossy(&raw[8..11]).trim_end().to_string();
    if ext.is_empty() {
        name
    } else {
        format!("{name}.{ext}")
    }
}

fn short_checksum(raw: &[u8]) -> u8 {
    raw[0..11]
        .iter()
        .fold(0u8, |sum, &b| sum.rotate_right(1).wrapping_add(b))
}

fn lfn_chars(entry: &[u8]) -> Vec<u16> {
    let mut units = Vec::with_capacity(13);
    for slice in [&entry[1..11], &entry[14..26], &entry[28..32]] {
        for &pair in slice.as_chunks::<2>().0 {
            let ch = u16::from_le_bytes(pair);
            if ch == 0x0000 || ch == 0xFFFF {
                return units;
            }
            units.push(ch);
        }
    }
    units
}

fn parse_dir(raw: &[u8]) -> (Vec<FatEntry>, Option<String>) {
    let mut out = Vec::new();
    let mut label = None;
    let mut lfn_parts: Vec<(u8, u8, Vec<u16>)> = Vec::new();

    for slot in raw.as_chunks::<32>().0 {
        if slot[0] == 0x00 {
            break;
        }
        if slot[0] == 0xE5 {
            lfn_parts.clear();
            continue;
        }
        let attr = slot[11];
        if attr == 0x0F {
            if slot[0] & 0x80 == 0 {
                lfn_parts.push((slot[0] & 0x1F, slot[13], lfn_chars(slot)));
            }
            continue;
        }
        if attr & 0x08 != 0 {
            if label.is_none() {
                label = clean_label(&slot[0..11]);
            }
            lfn_parts.clear();
            continue;
        }
        let short = short_name(slot);
        let sum = short_checksum(slot);
        let name = if !lfn_parts.is_empty() && lfn_parts.iter().all(|(_, c, _)| *c == sum) {
            lfn_parts.sort_by_key(|(seq, _, _)| *seq);
            let units: Vec<u16> = lfn_parts.iter().flat_map(|(_, _, u)| u.clone()).collect();
            let decoded = String::from_utf16_lossy(&units);
            if decoded.is_empty() {
                short
            } else {
                decoded
            }
        } else {
            short
        };
        lfn_parts.clear();
        if name == "." || name == ".." {
            continue;
        }
        let hi = u16::from_le_bytes([slot[20], slot[21]]) as u32;
        let lo = u16::from_le_bytes([slot[26], slot[27]]) as u32;
        let cluster = (hi << 16) | lo;
        let size = u32::from_le_bytes([slot[28], slot[29], slot[30], slot[31]]);
        out.push(FatEntry {
            name,
            is_dir: attr & 0x10 != 0,
            cluster,
            size,
        });
    }
    (out, label)
}
