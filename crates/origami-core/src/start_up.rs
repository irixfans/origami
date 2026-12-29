//! The settings a Visual Workstation's firmware keeps in its flash.

use origami_machine::{Build, Result};
use std::path::{Path, PathBuf};

const SECTOR: std::ops::Range<usize> = 0x7a000..0x7c000;
const SECTOR_LEN: usize = 0x2000;
const TRAILER: usize = 0x1fe8;
const CHECKSUM: usize = 0x1ff8;

fn words(sector: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let words = sector.as_chunks::<4>().0.iter();
    words.map(|word| u32::from_le_bytes(*word))
}

/// Settings that turn the firmware's display on.
fn sector() -> Vec<u8> {
    // The empty string that ends the list: Windows 2000 saves nothing without it.
    let mut sector = b"console=g\0\0".to_vec();
    sector.resize(TRAILER, 0xff);
    sector.extend([0; 12]);
    sector.extend(b"0001");
    sector.extend([0; 4]);
    sector.extend((SECTOR_LEN as u32).to_le_bytes());
    let sum = words(&sector).fold(0, u32::wrapping_add);
    sector[CHECKSUM..CHECKSUM + 4].copy_from_slice(&sum.wrapping_neg().to_le_bytes());
    sector
}

/// The flash image of a machine in `dir` whose firmware takes these settings.
fn firmware_file(dir: &Path, build: &Build) -> Option<PathBuf> {
    let windows = origami_machine::vocabulary::get().runs_windows(&build.product);
    let mut stores = build.stores.iter().filter(|_| windows);
    let store = stores.find(|store| store.name == "boot-prom")?;
    Some(origami_machine::stores::state_path(dir, store))
}

/// The machine's flash image and its new bytes, for one that keeps such settings.
pub(crate) fn prepare(dir: &Path, build: &Build) -> Result<Option<(PathBuf, Vec<u8>)>> {
    let Some(path) = firmware_file(dir, build) else {
        return Ok(None);
    };
    let mut firmware = std::fs::read(&path)?;
    let flash = firmware
        .get_mut(SECTOR)
        .ok_or("the machine's firmware is too short to hold its settings")?;
    flash.copy_from_slice(&sector());
    Ok(Some((path, firmware)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_turn_the_display_on_and_are_valid() {
        let sector = sector();
        assert_eq!(sector.len(), SECTOR_LEN);
        assert!(sector.starts_with(b"console=g\0\0\xff"));
        assert_eq!(words(&sector).fold(0, u32::wrapping_add), 0);
    }
}
