use disk_detect::{detect, partition_table, Detected};
use std::io::Read;
use std::sync::Arc;

/// An SGI volume header whose slot 0 is a Linux partition holding a small
/// ext2 file system with an os-release naming Debian 12.
fn linux_disk() -> Vec<u8> {
    let mut ext2 = vec![];
    flate2::read::GzDecoder::new(&include_bytes!("data/ext2.img.gz")[..])
        .read_to_end(&mut ext2)
        .unwrap();
    let mut disk = vec![0u8; 8 * 512];
    disk.extend(&ext2);
    disk[0..4].copy_from_slice(&0x0be5a941u32.to_be_bytes());
    let p = 312;
    disk[p..p + 4].copy_from_slice(&((ext2.len() / 512) as u32).to_be_bytes());
    disk[p + 4..p + 8].copy_from_slice(&8u32.to_be_bytes());
    disk[p + 8..p + 12].copy_from_slice(&0x83u32.to_be_bytes());
    disk
}

#[test]
fn linux_partition_reports_os_release() {
    let disk = linux_disk();
    let size = disk.len() as u64;
    let got = detect(&(Arc::new(disk) as _), size);
    assert_eq!(
        got,
        Detected::Linux {
            name: "Debian GNU/Linux".into(),
            version: Some("12".into())
        }
    );
    assert_eq!(got.to_string(), "Debian GNU/Linux 12");
}

fn gunzip(gz: &[u8]) -> Vec<u8> {
    let mut v = vec![];
    flate2::read::GzDecoder::new(gz)
        .read_to_end(&mut v)
        .unwrap();
    v
}

fn detect_bytes(disk: Vec<u8>) -> String {
    let size = disk.len() as u64;
    detect(&(Arc::new(disk) as _), size).to_string()
}

#[test]
fn bare_ext_file_system_is_detected() {
    assert_eq!(
        detect_bytes(gunzip(include_bytes!("data/ext2.img.gz"))),
        "Debian GNU/Linux 12"
    );
}

#[test]
fn openbsd_on_an_sgi_volume_header_with_a_disklabel() {
    let disk = include_bytes!("../../../../tests/fixtures/machines/disk-openbsd-6.9.img");
    assert_eq!(detect_bytes(disk.to_vec()), "OpenBSD 6.9");
}

#[test]
fn netbsd_ufs2_found_through_a_disklabel_with_no_other_table() {
    assert_eq!(
        detect_bytes(gunzip(include_bytes!("data/netbsd-9.3.img.gz"))),
        "NetBSD 9.3"
    );
}

#[test]
fn bare_ffs_with_no_table_is_detected() {
    assert_eq!(
        detect_bytes(gunzip(include_bytes!("data/bare-openbsd.img.gz"))),
        "OpenBSD 6.9"
    );
}

#[test]
fn a_kernel_without_a_banner_is_unknown() {
    let mut disk = gunzip(include_bytes!("data/bare-openbsd.img.gz"));
    while let Some(at) = disk.windows(7).position(|w| w == b"OpenBSD") {
        disk[at..at + 7].copy_from_slice(b"Openbsd");
    }
    assert_eq!(detect_bytes(disk), "unknown");
}

#[test]
fn a_panicking_reader_is_unknown() {
    struct Boom;
    impl disk_rofs::ReadAt for Boom {
        fn read_at(&self, _: u64, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("boom")
        }
    }
    assert_eq!(detect(&(Arc::new(Boom) as _), 1 << 20), Detected::Unknown);
}

#[test]
fn blank_disk_is_unknown() {
    assert_eq!(
        detect(&(Arc::new(vec![0u8; 1 << 16]) as _), 1 << 16),
        Detected::Unknown
    );
}

/// Real published disks, named by environment variables; skipped otherwise.
fn real(var: &str, want: &str) {
    let Ok(path) = std::env::var(var) else { return };
    assert_eq!(
        disk_detect::detect_path(path.as_ref()).unwrap().to_string(),
        want
    );
}

#[test]
#[ignore = "needs DISK_DETECT_IRIX53 pointing at a published IRIX 5.3 CHD"]
fn irix_53_chd() {
    real("DISK_DETECT_IRIX53", "IRIX 5.3");
}

#[test]
#[ignore = "needs DISK_DETECT_IRIX65 pointing at a published IRIX 6.5.22 CHD"]
fn irix_65_chd() {
    real("DISK_DETECT_IRIX65", "IRIX 6.5.22m");
}

#[test]
#[ignore = "needs DISK_DETECT_OPENBSD pointing at an OpenBSD sgi disk"]
fn openbsd_disk() {
    real("DISK_DETECT_OPENBSD", "OpenBSD 6.9");
}

#[test]
#[ignore = "needs DISK_DETECT_GENTOO pointing at a bare ext4 Gentoo file system"]
fn gentoo_ext4_image() {
    real("DISK_DETECT_GENTOO", "Gentoo 2.18");
}

type FatChild<'a> = (&'a [u8; 11], bool, &'a [u8]);
type FatSubDir<'a> = (&'a [u8; 11], &'a [FatChild<'a>]);

fn minimal_fat16(
    label: Option<&[u8; 11]>,
    root_files: &[(&[u8; 11], &[u8])],
    sub_dir: Option<FatSubDir<'_>>,
) -> Vec<u8> {
    let bps = 512usize;
    let fat_secs = 20usize;
    let data_secs = 4100usize;
    let tot_secs = 1 + 2 * fat_secs + 1 + data_secs;
    let mut img = vec![0u8; tot_secs * bps];
    img[0] = 0xEB;
    img[1] = 0x3C;
    img[2] = 0x90;
    img[11..13].copy_from_slice(&(bps as u16).to_le_bytes());
    img[13] = 1;
    img[14..16].copy_from_slice(&1u16.to_le_bytes());
    img[16] = 2;
    img[17..19].copy_from_slice(&16u16.to_le_bytes());
    img[19..21].copy_from_slice(&(tot_secs as u16).to_le_bytes());
    img[21] = 0xF8;
    img[22..24].copy_from_slice(&(fat_secs as u16).to_le_bytes());
    img[38] = 0x29;
    img[43..54].copy_from_slice(label.unwrap_or(b"NO NAME    "));
    img[510..512].copy_from_slice(&[0x55, 0xAA]);

    let fat0 = bps;
    let root_off = (1 + 2 * fat_secs) * bps;
    let data_off = root_off + bps;
    img[fat0..fat0 + 4].copy_from_slice(&[0xF8, 0xFF, 0xFF, 0xFF]);

    let mut next_cluster = 2u16;
    let mut root_slot = 0usize;
    let mut write_cluster = |bytes: &[u8], fat_img: &mut [u8]| -> u16 {
        let c = next_cluster;
        next_cluster += 1;
        fat_img[fat0 + (c as usize) * 2..fat0 + (c as usize) * 2 + 2]
            .copy_from_slice(&0xFFFFu16.to_le_bytes());
        let off = data_off + (c as usize - 2) * bps;
        let len = bytes.len().min(bps);
        fat_img[off..off + len].copy_from_slice(&bytes[..len]);
        c
    };

    if let Some(lbl) = label {
        let e = &mut img[root_off + root_slot * 32..root_off + (root_slot + 1) * 32];
        e[0..11].copy_from_slice(lbl);
        e[11] = 0x08;
        root_slot += 1;
    }
    for (name, content) in root_files {
        let c = write_cluster(content, &mut img);
        let e = &mut img[root_off + root_slot * 32..root_off + (root_slot + 1) * 32];
        e[0..11].copy_from_slice(*name);
        e[11] = 0x20;
        e[26..28].copy_from_slice(&c.to_le_bytes());
        e[28..32].copy_from_slice(&(content.len() as u32).to_le_bytes());
        root_slot += 1;
    }
    if let Some((dir_name, children)) = sub_dir {
        let mut dir_bytes = vec![0u8; bps];
        for (i, (fname, is_dir, content)) in children.iter().enumerate() {
            let c = write_cluster(content, &mut img);
            let e = &mut dir_bytes[i * 32..(i + 1) * 32];
            e[0..11].copy_from_slice(*fname);
            e[11] = if *is_dir { 0x10 } else { 0x20 };
            e[26..28].copy_from_slice(&c.to_le_bytes());
            e[28..32].copy_from_slice(&(content.len() as u32).to_le_bytes());
        }
        let dir_c = write_cluster(&dir_bytes, &mut img);
        let e = &mut img[root_off + root_slot * 32..root_off + (root_slot + 1) * 32];
        e[0..11].copy_from_slice(dir_name);
        e[11] = 0x10;
        e[26..28].copy_from_slice(&dir_c.to_le_bytes());
    }
    img
}

fn minimal_ntfs_sector() -> Vec<u8> {
    let mut b = vec![0u8; 512];
    b[0..3].copy_from_slice(&[0xEB, 0x52, 0x90]);
    b[3..11].copy_from_slice(b"NTFS    ");
    b[11..13].copy_from_slice(&512u16.to_le_bytes());
    b[13] = 8;
    b[510..512].copy_from_slice(&[0x55, 0xAA]);
    b
}

fn write_mbr_entry(slot: &mut [u8], status: u8, sys: u8, lba: u32, count: u32) {
    slot[0] = status;
    slot[4] = sys;
    slot[8..12].copy_from_slice(&lba.to_le_bytes());
    slot[12..16].copy_from_slice(&count.to_le_bytes());
}

#[test]
fn gpt_linux_with_efi_partition_detects_linux_not_windows() {
    let esp = minimal_fat16(Some(b"EFI        "), &[(b"ELILO   EFI", b"efi")], None);
    let ext2 = gunzip(include_bytes!("data/ext2.img.gz"));
    let esp_lba = 34u64;
    let esp_secs = (esp.len() / 512) as u64;
    let ext_lba = esp_lba + esp_secs;
    let ext_secs = (ext2.len() / 512) as u64;
    let total_secs = ext_lba + ext_secs + 34;

    let mut disk = vec![0u8; (total_secs as usize) * 512];
    write_mbr_entry(&mut disk[446..462], 0x00, 0xEE, 1, total_secs as u32 - 1);
    disk[510..512].copy_from_slice(&[0x55, 0xAA]);

    let hdr = &mut disk[512..1024];
    hdr[0..8].copy_from_slice(b"EFI PART");
    hdr[12..16].copy_from_slice(&92u32.to_le_bytes());
    hdr[72..80].copy_from_slice(&2u64.to_le_bytes());
    hdr[80..84].copy_from_slice(&128u32.to_le_bytes());
    hdr[84..88].copy_from_slice(&128u32.to_le_bytes());

    let e0 = &mut disk[1024..1152];
    e0[0..16].copy_from_slice(&[
        0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9,
        0x3B,
    ]);
    e0[32..40].copy_from_slice(&esp_lba.to_le_bytes());
    e0[40..48].copy_from_slice(&(esp_lba + esp_secs - 1).to_le_bytes());

    let e1 = &mut disk[1152..1280];
    e1[0..16].copy_from_slice(&[
        0xAF, 0x3D, 0xC6, 0x0F, 0x83, 0x84, 0x72, 0x47, 0x8E, 0x79, 0x3D, 0x69, 0xD8, 0x47, 0x7D,
        0xE4,
    ]);
    e1[32..40].copy_from_slice(&ext_lba.to_le_bytes());
    e1[40..48].copy_from_slice(&(ext_lba + ext_secs - 1).to_le_bytes());

    disk[(esp_lba as usize) * 512..(esp_lba as usize) * 512 + esp.len()].copy_from_slice(&esp);
    disk[(ext_lba as usize) * 512..(ext_lba as usize) * 512 + ext2.len()].copy_from_slice(&ext2);

    let size = disk.len() as u64;
    let dev: disk_rofs::Dev = Arc::new(disk);
    let table = partition_table(&dev, size);
    assert_eq!(table.kind, "gpt");
    assert_eq!(table.partitions[0].kind, "efi");
    assert_eq!(table.partitions[0].fs.as_deref(), Some("fat16"));
    assert_eq!(table.partitions[1].kind, "linux");
    assert_eq!(table.partitions[1].fs.as_deref(), Some("ext"));
    assert_eq!(
        detect(&dev, size),
        Detected::Linux {
            name: "Debian GNU/Linux".into(),
            version: Some("12".into()),
        }
    );
}

#[test]
fn visws_mbr_ntfs_and_ebr_fat16_system_arc_detects_windows() {
    let ntfs = minimal_ntfs_sector();
    let system_fat = minimal_fat16(
        Some(b"SYSTEM     "),
        &[(b"ARCLDR  EXE", b"mz"), (b"OSLOADEREXE", b"mz")],
        None,
    );
    let ntfs_lba = 1u32;
    let ntfs_secs = 8u32;
    let ext_lba = 16u32;
    let sys_lba_rel = 1u32;
    let sys_secs = (system_fat.len() / 512) as u32;
    let total_secs = ext_lba + sys_lba_rel + sys_secs;

    let mut disk = vec![0u8; (total_secs as usize) * 512];
    write_mbr_entry(&mut disk[446..462], 0x80, 0x07, ntfs_lba, ntfs_secs);
    write_mbr_entry(
        &mut disk[462..478],
        0x00,
        0x0F,
        ext_lba,
        sys_lba_rel + sys_secs,
    );
    disk[510..512].copy_from_slice(&[0x55, 0xAA]);
    disk[(ntfs_lba as usize) * 512..(ntfs_lba as usize) * 512 + ntfs.len()].copy_from_slice(&ntfs);

    let ebr_off = (ext_lba as usize) * 512;
    write_mbr_entry(
        &mut disk[ebr_off + 446..ebr_off + 462],
        0x00,
        0x06,
        sys_lba_rel,
        sys_secs,
    );
    disk[ebr_off + 510..ebr_off + 512].copy_from_slice(&[0x55, 0xAA]);

    let sys_off = ((ext_lba + sys_lba_rel) as usize) * 512;
    disk[sys_off..sys_off + system_fat.len()].copy_from_slice(&system_fat);

    let size = disk.len() as u64;
    let dev: disk_rofs::Dev = Arc::new(disk);
    let table = partition_table(&dev, size);
    assert_eq!(table.kind, "mbr");
    assert_eq!(table.partitions[0].fs.as_deref(), Some("ntfs"));
    assert_eq!(table.partitions[1].fs.as_deref(), Some("fat16"));
    assert_eq!(detect(&dev, size), Detected::Windows { version: None });
    let found = disk_detect::arc_windows_on(&dev, size).unwrap();
    assert_eq!(
        (found.version, found.loader.as_deref()),
        (None, Some("\\arcldr.exe"))
    );
    assert_eq!(
        (found.loader_partition, found.windows_partition),
        (2, Some(1))
    );

    // An os\winnt40 subdir without boot.ini yields Windows NT 4.0.
    let system_nt4 = minimal_fat16(
        Some(b"SYSTEM     "),
        &[(b"ARCLDR  EXE", b"mz")],
        Some((b"OS         ", &[(b"WINNT40    ", true, &[])])),
    );
    let mut disk2 = vec![0u8; (total_secs as usize) * 512];
    write_mbr_entry(&mut disk2[446..462], 0x80, 0x0E, 1, 1);
    write_mbr_entry(
        &mut disk2[462..478],
        0x00,
        0x05,
        ext_lba,
        sys_lba_rel + sys_secs,
    );
    disk2[510..512].copy_from_slice(&[0x55, 0xAA]);
    write_mbr_entry(
        &mut disk2[ebr_off + 446..ebr_off + 462],
        0x00,
        0x06,
        sys_lba_rel,
        sys_secs,
    );
    disk2[ebr_off + 510..ebr_off + 512].copy_from_slice(&[0x55, 0xAA]);
    disk2[sys_off..sys_off + system_nt4.len()].copy_from_slice(&system_nt4);
    // The folder that names Windows also holds its loader.
    let mut loader = [0u8; 32];
    loader[..12].copy_from_slice(b"ARCLDR  EXE\x20");
    let system_w2k = minimal_fat16(
        None,
        &[],
        Some((b"OS         ", &[(b"WINNT50    ", true, &loader)])),
    );
    let mut disk3 = disk2.clone();
    disk3[sys_off..sys_off + system_w2k.len()].copy_from_slice(&system_w2k);
    let found = disk_detect::arc_windows_on(&(Arc::new(disk3) as _), size).unwrap();
    assert_eq!(found.version.as_deref(), Some("2000"));
    assert_eq!(found.loader.as_deref(), Some(r"\os\winnt50\arcldr.exe"));
    assert_eq!((found.loader_partition, found.windows_partition), (2, None));
    // An upgraded disk can have both, so nothing says which one is wanted.
    let children: [FatChild; 2] = [
        (b"WINNT40    ", true, &loader),
        (b"WINNT50    ", true, &loader),
    ];
    let system_both = minimal_fat16(None, &[], Some((b"OS         ", &children)));
    let mut disk4 = disk2.clone();
    disk4[sys_off..sys_off + system_both.len()].copy_from_slice(&system_both);
    let found = disk_detect::arc_windows_on(&(Arc::new(disk4) as _), size).unwrap();
    assert_eq!((found.version, found.loader), (None, None));
    assert_eq!(
        detect(&(Arc::new(disk2) as _), size),
        Detected::Windows {
            version: Some("NT 4.0".into()),
        }
    );
}

/// A disk image that counts what is read of it.
struct Counted(Vec<u8>, std::sync::atomic::AtomicU64);

impl disk_rofs::ReadAt for Counted {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = self.0.read_at(offset, buf)?;
        self.1
            .fetch_add(count as u64, std::sync::atomic::Ordering::Relaxed);
        Ok(count)
    }
}

#[test]
fn a_disk_with_thousands_of_loader_folders_is_checked_quickly() {
    let mut fat = minimal_fat16(None, &[], Some((b"OS         ", &[])));
    let (table, data) = (512, 42 * 512);
    // The folder's clusters 2 to 257, each full of folders that are this one.
    for cluster in 2..258usize {
        let next = if cluster == 257 { 0xffff } else { cluster + 1 };
        fat[table + cluster * 2..][..2].copy_from_slice(&(next as u16).to_le_bytes());
        for slot in 0..16 {
            let entry = &mut fat[data + (cluster - 2) * 512 + slot * 32..][..32];
            entry[..11].copy_from_slice(format!("{cluster:05}{slot:02}    ").as_bytes());
            entry[11] = 0x10;
            entry[26] = 2;
        }
    }
    let mut disk = vec![0u8; 512];
    write_mbr_entry(&mut disk[446..462], 0, 0x06, 1, (fat.len() / 512) as u32);
    disk[510..].copy_from_slice(&[0x55, 0xAA]);
    disk.extend(fat);
    let size = disk.len() as u64;
    let disk = Arc::new(Counted(disk, Default::default()));
    let dev: disk_rofs::Dev = disk.clone();
    assert_eq!(disk_detect::arc_windows_on(&dev, size), None);
    detect(&dev, size);
    // Each of the 4096 folders is 128 KiB to read.
    let read = disk.1.load(std::sync::atomic::Ordering::Relaxed);
    assert!(read < 32 << 20, "{read}");
}

#[test]
fn of_several_ntfs_partitions_none_is_taken_to_have_windows() {
    let mut loader = [0u8; 32];
    loader[..12].copy_from_slice(b"ARCLDR  EXE\x20");
    let system = minimal_fat16(
        None,
        &[],
        Some((b"OS         ", &[(b"WINNT40    ", true, &loader)])),
    );
    let mut disk = vec![0u8; 3 * 512];
    disk[512..1024].copy_from_slice(&minimal_ntfs_sector());
    disk[1024..].copy_from_slice(&minimal_ntfs_sector());
    write_mbr_entry(&mut disk[446..462], 0, 0x07, 1, 1);
    write_mbr_entry(&mut disk[462..478], 0, 0x07, 2, 1);
    write_mbr_entry(&mut disk[478..494], 0, 0x06, 3, (system.len() / 512) as u32);
    disk[510..512].copy_from_slice(&[0x55, 0xAA]);
    disk.extend(system);
    let size = disk.len() as u64;
    let found = disk_detect::arc_windows_on(&(Arc::new(disk) as _), size).unwrap();
    assert_eq!(found.version.as_deref(), Some("NT 4.0"));
    assert_eq!((found.loader_partition, found.windows_partition), (3, None));
}

#[test]
fn gpt_u64_max_last_lba_does_not_overflow() {
    let mut disk = vec![0u8; 40 * 512];
    let hdr = &mut disk[512..1024];
    hdr[0..8].copy_from_slice(b"EFI PART");
    hdr[12..16].copy_from_slice(&92u32.to_le_bytes());
    hdr[72..80].copy_from_slice(&2u64.to_le_bytes());
    hdr[80..84].copy_from_slice(&1u32.to_le_bytes());
    hdr[84..88].copy_from_slice(&128u32.to_le_bytes());
    let e0 = &mut disk[1024..1152];
    e0[0] = 1;
    e0[32..40].copy_from_slice(&0u64.to_le_bytes());
    e0[40..48].copy_from_slice(&u64::MAX.to_le_bytes());
    let size = disk.len() as u64;
    let dev: disk_rofs::Dev = Arc::new(disk);
    let table = partition_table(&dev, size);
    assert_eq!(table.kind, "gpt");
    assert!(table.partitions.is_empty());
    assert_eq!(detect(&dev, size), Detected::Unknown);
}

#[test]
fn cyclic_ebr_chain_terminates_cleanly() {
    let mut disk = vec![0u8; 32 * 512];
    write_mbr_entry(&mut disk[446..462], 0x00, 0x05, 1, 16);
    disk[510..512].copy_from_slice(&[0x55, 0xAA]);
    // EBR1 links to EBR2 (relative LBA 1 -> LBA 2); EBR2 loops back to itself.
    let ebr1 = 512;
    write_mbr_entry(&mut disk[ebr1 + 462..ebr1 + 478], 0x00, 0x05, 1, 8);
    disk[ebr1 + 510..ebr1 + 512].copy_from_slice(&[0x55, 0xAA]);
    let ebr2 = 2 * 512;
    write_mbr_entry(&mut disk[ebr2 + 462..ebr2 + 478], 0x00, 0x05, 1, 8);
    disk[ebr2 + 510..ebr2 + 512].copy_from_slice(&[0x55, 0xAA]);
    let size = disk.len() as u64;
    assert_eq!(detect(&(Arc::new(disk) as _), size), Detected::Unknown);
}

#[test]
fn standalone_ntfs_without_boot_markers_is_unknown() {
    let mut disk = vec![0u8; 64 * 512];
    write_mbr_entry(&mut disk[446..462], 0x00, 0x07, 1, 16);
    disk[510..512].copy_from_slice(&[0x55, 0xAA]);
    let ntfs = minimal_ntfs_sector();
    disk[512..1024].copy_from_slice(&ntfs);
    let size = disk.len() as u64;
    assert_eq!(detect(&(Arc::new(disk) as _), size), Detected::Unknown);
}

#[test]
fn iso9660_windows_and_linux_media_are_detected() {
    fn write_iso_entry(
        buf: &mut [u8],
        pos: usize,
        name: &[u8],
        lba: u32,
        len: u32,
        dir: bool,
    ) -> usize {
        let rec_len = (33 + name.len() + ((33 + name.len()) % 2)).max(34);
        buf[pos] = rec_len as u8;
        buf[pos + 2..pos + 6].copy_from_slice(&lba.to_le_bytes());
        buf[pos + 10..pos + 14].copy_from_slice(&len.to_le_bytes());
        buf[pos + 25] = if dir { 0x02 } else { 0x00 };
        buf[pos + 32] = name.len() as u8;
        buf[pos + 33..pos + 33 + name.len()].copy_from_slice(name);
        pos + rec_len
    }

    let make_pvd = |iso: &mut [u8], root_lba: u32, root_len: u32| {
        let pvd = &mut iso[32768..34816];
        pvd[0] = 0x01;
        pvd[1..6].copy_from_slice(b"CD001");
        pvd[6] = 0x01;
        pvd[128..130].copy_from_slice(&2048u16.to_le_bytes());
        pvd[130..132].copy_from_slice(&2048u16.to_be_bytes());
        pvd[156] = 34;
        pvd[158..162].copy_from_slice(&root_lba.to_le_bytes());
        pvd[166..170].copy_from_slice(&root_len.to_le_bytes());
    };

    let mut win_iso = vec![0u8; 22 * 2048];
    make_pvd(&mut win_iso, 18, 2048);
    let mut off = 18 * 2048;
    off = write_iso_entry(&mut win_iso, off, &[0], 18, 2048, true);
    write_iso_entry(&mut win_iso, off, b"I386", 19, 2048, true);
    write_iso_entry(&mut win_iso, 19 * 2048, b"TXTSETUP.SIF;1", 20, 4, false);
    let dev: disk_rofs::Dev = Arc::new(win_iso.clone());
    assert_eq!(partition_table(&dev, win_iso.len() as u64).kind, "iso9660");
    assert_eq!(
        detect(&dev, win_iso.len() as u64),
        Detected::Windows { version: None }
    );

    let mut lin_iso = vec![0u8; 22 * 2048];
    make_pvd(&mut lin_iso, 18, 2048);
    write_iso_entry(&mut lin_iso, 18 * 2048, b".disk", 19, 2048, true);
    let info = b"Debian GNU/Linux 12.5.0 \"Bookworm\" - Official amd64";
    write_iso_entry(
        &mut lin_iso,
        19 * 2048,
        b"info;1",
        20,
        info.len() as u32,
        false,
    );
    lin_iso[20 * 2048..20 * 2048 + info.len()].copy_from_slice(info);
    assert_eq!(
        detect(&(Arc::new(lin_iso.clone()) as _), lin_iso.len() as u64),
        Detected::Linux {
            name: "Debian GNU/Linux".into(),
            version: Some("12.5.0".into()),
        }
    );
}
