//! The clock chips' files that iris and QEMU pass each other: a tag naming the chip,
//! the host's time of the save and a DS1685's own.

use crate::Result;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Copy the clock in `from` to `to` where it is the later.
pub fn pass(from: &Path, to: &Path) -> Result<()> {
    let clock = read(from)?;
    if saved_at(&clock) > saved_at(&read(to)?) {
        write(to, &clock)?;
    }
    Ok(())
}

/// When a clock was saved; None for the zeros of a new store.
pub fn saved_at(bytes: &[u8]) -> Option<i64> {
    let (tag, rest) = bytes.split_first_chunk::<8>()?;
    let time = rest.first_chunk::<8>()?;
    (*tag != [0; 8]).then(|| i64::from_le_bytes(*time))
}

/// The files an iris without `machine.rtc` has an O2's chip in: its RAM and its time.
fn beside_flash(state: &Path) -> [PathBuf; 2] {
    ["node0-flash.raw.rtc", "node0-flash.raw.rtc.clock"].map(|name| state.join(name))
}

/// Give such an iris the chip, dated as ours is: a later one is then its own save.
pub fn lend_o2_chip(state: &Path) -> Result<()> {
    let ours = ["nvram0.raw", "nvram0.raw.clock"].map(|name| state.join(name));
    for (ours, theirs) in ours.iter().zip(beside_flash(state)) {
        let bytes = read(ours)?;
        if bytes.iter().any(|&b| b != 0) {
            write(&theirs, &bytes)?;
            date_as(&theirs, ours)?;
        }
    }
    Ok(())
}

/// Move the chip from such an iris's files in `state` to where the run with `run` has it.
pub fn adopt_o2_chip(state: &Path, run: &Path) -> Result<()> {
    let [ram, clock] = beside_flash(state);
    let ours = state.join("nvram0.raw");
    let (theirs, mut kept) = (read(&ram)?, read(&ours)?);
    let written = |path: &Path| path.metadata().and_then(|m| m.modified()).ok();
    let blank = kept.iter().all(|&b| b == 0);
    if blank && !theirs.is_empty() {
        kept.clone_from(&theirs);
    } else if theirs.len() == kept.len() && written(&ram) > written(&ours) {
        // iris kept only the century of the RAM's second bank.
        kept[..0x80].copy_from_slice(&theirs[..0x80]);
        kept[0x88] = theirs[0x88];
    } else {
        kept.clear();
    }
    if !kept.is_empty() {
        write(&run.join("nvram0.raw"), &kept)?;
        date_as(&run.join("nvram0.raw"), &ram)?;
    }
    pass(&clock, &run.join("nvram0.raw.clock"))?;
    if state == run {
        for file in [ram, clock].iter().filter(|file| file.exists()) {
            std::fs::remove_file(file)?;
        }
    }
    Ok(())
}

/// Take back the chip of an O2 whose run on such an iris was cut short. The caller
/// holds the machine's lock.
pub(crate) fn settle(dir: &Path) -> Result<()> {
    let state = dir.join("state");
    let files = beside_flash(&state);
    if !files.iter().any(|file| file.exists()) {
        return Ok(());
    }
    adopt_o2_chip(&state, &state)
        .and_then(|()| {
            let clock = |name: &str| state.join(name);
            pass(&clock("nvram0.raw.clock"), &clock("nvram0-clock.raw"))
        })
        .map_err(|error| {
            let state = state.display();
            format!("cannot take back the clock chip iris left in {state}: {error}").into()
        })
}

fn date_as(path: &Path, other: &Path) -> Result<()> {
    let file = std::fs::File::options().write(true).open(path)?;
    Ok(file.set_modified(other.metadata()?.modified()?)?)
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    match std::fs::read(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        read => read.map_err(|error| format!("cannot read {}: {error}", path.display()).into()),
    }
}

pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn record(saved_at: i64) -> Vec<u8> {
        let words = [saved_at, 1_000_000_000];
        let times = words.iter().flat_map(|word| word.to_le_bytes());
        b"DS168RF1".iter().copied().chain(times).collect()
    }

    /// iris has the chip beside the flash, writes zeros over bank 1 and is killed.
    #[test]
    fn whoever_locks_an_o2_after_a_run_was_cut_short_has_its_chip() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        fs::create_dir(&state).unwrap();
        let read = |name: &str| fs::read(state.join(name)).unwrap();
        for (name, bytes) in [
            ("nvram0.raw", vec![1; 512]),
            ("nvram0.raw.clock", record(100)),
            ("nvram0-clock.raw", record(100)),
        ] {
            fs::write(state.join(name), bytes).unwrap();
        }
        let lock = || crate::control::lock_for_edit(dir.path(), "testing").unwrap();
        let [ram, clock] = beside_flash(&state);

        // Killed before iris saved: nothing is changed.
        lend_o2_chip(&state).unwrap();
        assert_eq!(
            (fs::read(&ram).unwrap(), fs::read(&clock).unwrap()),
            (vec![1; 512], record(100))
        );
        drop(lock());
        assert_eq!(
            (read("nvram0.raw"), read("nvram0-clock.raw")),
            (vec![1; 512], record(100))
        );

        lend_o2_chip(&state).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let mut saved = vec![0; 512];
        saved[..0x80].fill(2);
        saved[0x88] = 2;
        fs::write(&ram, saved).unwrap();
        fs::write(&clock, record(200)).unwrap();
        drop(lock());
        let chip = read("nvram0.raw");
        assert_eq!(
            [0, 0x7f, 0x80, 0x88, 0x90, 0x1ff].map(|i| chip[i]),
            [2, 2, 1, 2, 1, 1]
        );
        assert_eq!(
            (read("nvram0.raw.clock"), read("nvram0-clock.raw")),
            (record(200), record(200))
        );
        assert!(!ram.exists() && !clock.exists());

        // A chip that cannot be written stays with iris, and the error says what failed.
        lend_o2_chip(&state).unwrap();
        fs::remove_file(state.join("nvram0.raw")).unwrap();
        fs::create_dir(state.join("nvram0.raw")).unwrap();
        let error = crate::control::try_lock_for_edit(dir.path()).err().unwrap();
        assert!(
            error.to_string().contains("take back the clock chip"),
            "{error}"
        );
        assert!(ram.exists() && clock.exists());
    }
}
