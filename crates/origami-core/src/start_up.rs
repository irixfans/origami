//! The settings a Visual Workstation's firmware keeps in its flash: which
//! Windows to start, and that it talks on the screen.

use disk_detect::ArcWindows;
use origami_machine::{Build, Drive, Result, WindowsRelease};
use std::path::{Path, PathBuf};

const SECTOR: std::ops::Range<usize> = 0x7a000..0x7c000;
const SECTOR_LEN: usize = 0x2000;
const TRAILER: usize = 0x1fe8;
const CHECKSUM: usize = 0x1ff8;

/// Whether a path from a disk can go in a variable, which ends at a semicolon.
fn fits_entry(path: &str) -> bool {
    let plain = |byte: u8| (b' '..=b'~').contains(&byte) && byte != b';';
    path.len() <= 64 && path.bytes().all(plain)
}

/// The start-up entry's variables. What the disk does not say is as Windows
/// Setup makes it.
fn entry(release: WindowsRelease, disk: Option<&ArcWindows>) -> Vec<String> {
    let (name, usual, options) = match release {
        WindowsRelease::Nt40 => (
            "Windows NT Workstation Version 4.00",
            r"\os\winnt40\ArcLdr.exe",
            "",
        ),
        WindowsRelease::Windows2000 => (
            "Windows 2000 Professional",
            r"\os\winnt50\arcldr.exe",
            "/fastdetect",
        ),
    };
    let partition = |number: usize| format!("scsi(0)disk(0)rdisk(0)partition({number})");
    let system = partition(disk.map_or(2, |disk| disk.loader_partition));
    let windows = partition(disk.and_then(|disk| disk.windows_partition).unwrap_or(1));
    let found = disk.and_then(|disk| disk.loader.as_deref());
    let loader = found
        .filter(|found| !found.eq_ignore_ascii_case(usual) && fits_entry(found))
        .unwrap_or(usual);
    let loader = match release {
        WindowsRelease::Nt40 => format!("{system}{loader}"),
        WindowsRelease::Windows2000 => loader.into(),
    };
    vec![
        format!("LoadIdentifier={name};"),
        format!("SystemPartition={system};"),
        format!("OSLoadPartition={windows};"),
        format!("OSLoader={loader};"),
        r"OSLoadFilename=\WINNT;".into(),
        format!("OSLoadOptions={options};"),
        "AutoLoad=Yes".into(),
        "CountDown=3".into(),
    ]
}

fn words(sector: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let words = sector.as_chunks::<4>().0.iter();
    words.map(|word| u32::from_le_bytes(*word))
}

fn sector(variables: &[String]) -> Vec<u8> {
    let mut sector = b"console=g\0".to_vec();
    for variable in variables {
        sector.extend(variable.as_bytes());
        sector.push(0);
    }
    // The empty string that ends the list: Windows 2000 saves nothing without it.
    sector.push(0);
    sector.resize(TRAILER, 0xff);
    sector.extend([0; 12]);
    sector.extend(b"0001");
    sector.extend([0; 4]);
    sector.extend((SECTOR_LEN as u32).to_le_bytes());
    let sum = words(&sector).fold(0, u32::wrapping_add);
    sector[CHECKSUM..CHECKSUM + 4].copy_from_slice(&sum.wrapping_neg().to_le_bytes());
    sector
}

/// The Windows that the settings in `sector` start.
fn saved_release(sector: &[u8]) -> Option<WindowsRelease> {
    let name = sector
        .split(|byte| *byte == 0)
        .find_map(|variable| variable.strip_prefix(b"LoadIdentifier="))?;
    if name.starts_with(b"Windows NT") {
        Some(WindowsRelease::Nt40)
    } else {
        name.starts_with(b"Windows 2000")
            .then_some(WindowsRelease::Windows2000)
    }
}

/// The flash image of a machine in `dir` whose firmware takes these settings.
fn firmware_file(dir: &Path, build: &Build) -> Option<PathBuf> {
    let windows = origami_machine::vocabulary::get().runs_windows(&build.product);
    let mut stores = build.stores.iter().filter(|_| windows);
    let store = stores.find(|store| store.name == "boot-prom")?;
    Some(origami_machine::stores::state_path(dir, store))
}

/// A machine's flash image with its new bytes, and the Windows that they start.
pub(crate) struct StartUp {
    pub path: PathBuf,
    pub firmware: Vec<u8>,
    pub windows: Option<WindowsRelease>,
}

/// The settings that start `drive`, for a machine whose firmware keeps them.
pub(crate) fn prepare(
    dir: &Path,
    build: &Build,
    drive: Option<&Drive>,
    chosen: Option<WindowsRelease>,
) -> Result<Option<StartUp>> {
    let Some(path) = firmware_file(dir, build) else {
        return Ok(None);
    };
    let firmware = std::fs::read(&path)?;
    let firmware = with_start_up(dir, firmware, drive, chosen)?;
    let windows = saved_release(&firmware[SECTOR]);
    Ok(Some(StartUp {
        path,
        firmware,
        windows,
    }))
}

pub(crate) fn release_on(disk: &ArcWindows) -> Option<WindowsRelease> {
    match disk.version.as_deref()? {
        "NT 4.0" => Some(WindowsRelease::Nt40),
        "2000" => Some(WindowsRelease::Windows2000),
        _ => None,
    }
}

/// The `firmware` flash image set to start `drive`: the Windows the disk names,
/// else `chosen`, else the last disk's. With no disk, the last one's entry stays.
fn with_start_up(
    dir: &Path,
    mut firmware: Vec<u8>,
    drive: Option<&Drive>,
    chosen: Option<WindowsRelease>,
) -> Result<Vec<u8>> {
    let flash = firmware
        .get_mut(SECTOR)
        .ok_or("the machine's firmware is too short to hold its settings")?;
    // The entry names the first disk on the first bus.
    let drive = drive.filter(|drive| (drive.bus, drive.target) == (0, 0) && drive.kind == "disk");
    let variables = drive.and_then(|drive| {
        let image = origami_machine::resolve(dir, &drive.image);
        let disk = disk_detect::arc_windows(&image).ok().flatten();
        let release = disk.as_ref().and_then(release_on);
        let release = release.or(chosen).or_else(|| saved_release(flash))?;
        Some(entry(release, disk.as_ref()))
    });
    if variables.is_none() && saved_release(flash).is_some() {
        return Ok(firmware);
    }
    let settings = sector(&variables.unwrap_or_default());
    flash.copy_from_slice(&settings);
    Ok(firmware)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_are_the_ones_that_started_each_windows() {
        for (release, known) in [
            (
                WindowsRelease::Nt40,
                &include_bytes!("../tests/data/visws/nt40.bin")[..],
            ),
            (
                WindowsRelease::Windows2000,
                &include_bytes!("../tests/data/visws/w2k.bin")[..],
            ),
        ] {
            assert_eq!(sector(&entry(release, None)), known, "{release:?}");
            assert_eq!(saved_release(known), Some(release));
        }
    }

    #[test]
    fn the_entry_names_the_partitions_and_loader_on_the_disk() {
        let disk = ArcWindows {
            version: Some("NT 4.0".into()),
            loader: Some(r"\os\winnt40\osloader.exe".into()),
            loader_partition: 1,
            windows_partition: Some(3),
        };
        let entry = entry(WindowsRelease::Nt40, Some(&disk));
        for variable in [
            "SystemPartition=scsi(0)disk(0)rdisk(0)partition(1);",
            "OSLoadPartition=scsi(0)disk(0)rdisk(0)partition(3);",
            r"OSLoader=scsi(0)disk(0)rdisk(0)partition(1)\os\winnt40\osloader.exe;",
        ] {
            assert!(entry.iter().any(|have| have == variable), "{entry:?}");
        }
    }

    #[test]
    fn a_loader_path_that_does_not_fit_the_entry_is_not_used() {
        let long = format!(r"\os\{}\arcldr.exe", "a".repeat(64));
        for path in [
            r"\os\nt;x\arcldr.exe",
            "\\os\\n\0t\\arcldr.exe",
            "\\os\\é",
            &long,
        ] {
            let disk = ArcWindows {
                version: None,
                loader: Some(path.into()),
                loader_partition: 2,
                windows_partition: None,
            };
            let release = WindowsRelease::Windows2000;
            assert_eq!(entry(release, Some(&disk)), entry(release, None), "{path}");
        }
    }

    #[test]
    fn only_the_settings_change_and_a_new_disk_keeps_the_last_ones_windows() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("disk.img"), [0; 4096]).unwrap();
        let drive = Drive {
            name: "disk0".into(),
            kind: "disk".into(),
            bus: 0,
            target: 0,
            image: "disk.img".into(),
            read_only: false,
            overlay: false,
            vendor: None,
            product: None,
            serial: None,
            vendor_specific: None,
        };
        let set = |firmware: Vec<u8>, drive: Option<&Drive>, chosen| {
            with_start_up(dir.path(), firmware, drive, chosen).unwrap()
        };
        let firmware = set(vec![0xff; 0x80000], None, None);
        assert!(firmware[SECTOR].starts_with(b"console=g\0\0\xff"));
        assert_eq!(words(&firmware[SECTOR]).fold(0, u32::wrapping_add), 0);
        // A disk that nothing is known about gets no entry.
        assert_eq!(set(firmware.clone(), Some(&drive), None), firmware);

        let chosen = set(firmware, Some(&drive), Some(WindowsRelease::Windows2000));
        let known = include_bytes!("../tests/data/visws/w2k.bin");
        assert_eq!(chosen[SECTOR], known[..]);
        assert_eq!(set(chosen.clone(), Some(&drive), None), chosen);
        assert_eq!(set(chosen.clone(), None, None), chosen);
        assert!(chosen[..SECTOR.start].iter().all(|byte| *byte == 0xff));
        assert!(chosen[SECTOR.end..].iter().all(|byte| *byte == 0xff));
    }
}
