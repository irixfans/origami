//! The time of the clock chips, passed between iris and QEMU. iris keeps it
//! beside the chip's RAM, in `<store>.raw.clock`, and QEMU in the store
//! `<store>-clock`, as a tag naming the chip, the host's time and a DS1685's own.

use origami_machine::clock::{adopt_o2_chip, lend_o2_chip, pass, read, saved_at, write};
use origami_machine::stores::state_path;
use origami_machine::{Build, Result};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Passes the chips on when the machine has stopped: hold it while iris runs,
/// and drop it before the machine's lock.
pub struct Clocks {
    pairs: Vec<Pair>,
    /// Where iris has an O2's chip beside the flash.
    lent: Option<PathBuf>,
}

struct Pair {
    iris: PathBuf,
    ours: PathBuf,
    /// When iris last saved the chip's RAM before the run.
    before: Option<SystemTime>,
}

impl Clocks {
    /// Give iris, whose files are in `run`, the clocks of the machine in `dir`. A run with files
    /// of its own gives none back. `beside_flash` is an iris without `machine.rtc`.
    pub fn take(dir: &Path, run: &Path, build: &Build, beside_flash: bool) -> Result<Self> {
        let mut pairs = vec![];
        for store in &build.stores {
            // The one store QEMU keeps a clock beside too.
            if store.name != "nvram0" {
                continue;
            }
            let mut iris = state_path(run, store);
            iris.as_mut_os_string().push(".clock");
            pairs.push(Pair {
                iris,
                ours: state_path(dir, store)
                    .with_file_name(store.file().replace(".raw", "-clock.raw")),
                before: None,
            });
        }
        if build.product == "o2" {
            adopt_o2_chip(&dir.join("state"), &run.join("state"))?;
        }
        for pair in &mut pairs {
            pass(&pair.ours, &pair.iris)?;
            pair.before = pair.ram_saved();
        }
        let lent = (beside_flash && build.product == "o2").then(|| run.join("state"));
        if let Some(state) = &lent {
            lend_o2_chip(state)?;
        }
        Ok(match dir == run {
            true => Self { pairs, lent },
            false => Self {
                pairs: vec![],
                lent: None,
            },
        })
    }
}

/// Blank QEMU's record of an O2's flash as iris starts on it. QEMU takes a blank one,
/// but does not start with one of a flash that iris has written since.
pub(crate) fn forget_flash_record(dir: &Path, run: &Path, build: &Build) -> Result<()> {
    for store in &build.stores {
        let record = state_path(dir, store);
        let record = record.with_file_name(store.file().replace(".raw", "-state.raw"));
        if dir == run && record.is_file() {
            std::fs::write(&record, vec![0; record.metadata()?.len() as usize])?;
        }
    }
    Ok(())
}

impl Drop for Clocks {
    fn drop(&mut self) {
        let chip = self.lent.iter().map(|state| adopt_o2_chip(state, state));
        for result in chip.chain(self.pairs.iter().map(Pair::take_back)) {
            if let Err(error) = result {
                eprintln!("warning: QEMU will not see the guest's clock: {error}");
            }
        }
    }
}

impl Pair {
    fn take_back(&self) -> Result<()> {
        pass(&self.iris, &self.ours)?;
        match self.ram_saved() {
            Some(saved) if self.before != Some(saved) => date(&self.ours, saved),
            _ => Ok(()),
        }
    }

    /// When the RAM whose time this is was last saved.
    fn ram_saved(&self) -> Option<SystemTime> {
        let ram = self.iris.with_extension("");
        ram.metadata().and_then(|meta| meta.modified()).ok()
    }
}

/// iris keeps an old record while the guest has not set the clock. One without the guest's time
/// has to say when the RAM was `saved`, or QEMU would add the time of the run again.
fn date(record: &Path, saved: SystemTime) -> Result<()> {
    let mut bytes = read(record)?;
    let seconds = saved.duration_since(UNIX_EPOCH)?.as_secs() as i64;
    if bytes.len() == 16 && saved_at(&bytes).is_some_and(|at| at < seconds) {
        bytes[8..].copy_from_slice(&seconds.to_le_bytes());
        write(record, &bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(saved_at: i64) -> Vec<u8> {
        let words = [saved_at, 1_000_000_000];
        let times = words.iter().flat_map(|word| word.to_le_bytes());
        b"DS168RF1".iter().copied().chain(times).collect()
    }

    #[test]
    fn the_later_clock_wins_in_both_directions() {
        let machines = crate::describe::description(&crate::Iris::built_in());
        let builds = &machines.builds;
        let octane2 = builds.iter().find(|b| b.product == "octane2").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir(&state).unwrap();
        let (iris, qemu) = (
            state.join("nvram0.raw.clock"),
            state.join("nvram0-clock.raw"),
        );

        // A store QEMU has yet to write gives iris nothing.
        std::fs::write(&qemu, [0; 24]).unwrap();
        drop(Clocks::take(dir.path(), dir.path(), octane2, false).unwrap());
        assert!(!iris.exists());
        assert_eq!(std::fs::read(&qemu).unwrap(), [0; 24]);

        std::fs::write(&qemu, record(100)).unwrap();
        let clocks = Clocks::take(dir.path(), dir.path(), octane2, false).unwrap();
        assert_eq!(std::fs::read(&iris).unwrap(), record(100));
        std::fs::write(&iris, record(200)).unwrap();
        drop(clocks);
        assert_eq!(std::fs::read(&qemu).unwrap(), record(200));

        // What iris kept is never put back in time.
        std::fs::write(&qemu, record(150)).unwrap();
        drop(Clocks::take(dir.path(), dir.path(), octane2, false).unwrap());
        assert_eq!(std::fs::read(&iris).unwrap(), record(200));

        // A Fuel's record ends with the time of the save.
        let fuel = builds.iter().find(|b| b.product == "fuel").unwrap();
        let short = [&b"M48TREF1"[..], &300_i64.to_le_bytes()].concat();
        std::fs::write(&qemu, &short).unwrap();
        drop(Clocks::take(dir.path(), dir.path(), fuel, false).unwrap());
        assert_eq!(std::fs::read(&iris).unwrap(), short);

        // iris saved the chip's RAM, and left the record or stamped an old date.
        for (stamp, save) in [(None, 900), (Some(1000_i64), 1200_i64)] {
            let clocks = Clocks::take(dir.path(), dir.path(), fuel, false).unwrap();
            if let Some(stamp) = stamp {
                let short = [&b"M48TREF1"[..], &stamp.to_le_bytes()].concat();
                std::fs::write(&iris, short).unwrap();
            }
            let ram = std::fs::File::create(state.join("nvram0.raw")).unwrap();
            let saved = UNIX_EPOCH + std::time::Duration::from_secs(save as u64);
            ram.set_modified(saved).unwrap();
            drop(clocks);
            assert_eq!(std::fs::read(&qemu).unwrap()[8..], save.to_le_bytes());
        }

        let indy = builds.iter().find(|b| b.product == "indy").unwrap();
        assert!(Clocks::take(dir.path(), dir.path(), indy, false)
            .unwrap()
            .pairs
            .is_empty());
    }

    /// An O2 a runner left before `machine.rtc`, with its chip in iris's files.
    #[test]
    fn an_o2_made_before_keeps_its_chip_and_clock() {
        let machines = crate::describe::description(&crate::Iris::built_in());
        let o2 = machines.configuration(&"o2.1".parse().unwrap()).unwrap();
        for (ours, second_bank) in [([0; 512], 3), ([1; 512], 1)] {
            let dir = tempfile::tempdir().unwrap();
            let state = dir.path().join("state");
            std::fs::create_dir(&state).unwrap();
            let file = |name: &str| state.join(name);
            std::fs::write(file("nvram0.raw"), ours).unwrap();
            std::fs::write(file("nvram0-clock.raw"), record(100)).unwrap();
            std::fs::write(file("node0-flash-state.raw"), [9; 512]).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
            std::fs::write(file("node0-flash.raw.rtc"), [3; 512]).unwrap();
            std::fs::write(file("node0-flash.raw.rtc.clock"), record(200)).unwrap();

            // A run with files of its own leaves the machine's as they are.
            let run = tempfile::tempdir().unwrap();
            std::fs::create_dir(run.path().join("state")).unwrap();
            drop(Clocks::take(dir.path(), run.path(), &o2, false).unwrap());
            assert_eq!(std::fs::read(file("nvram0.raw")).unwrap(), ours);
            assert!(file("node0-flash.raw.rtc").exists());

            drop(Clocks::take(dir.path(), dir.path(), &o2, false).unwrap());
            for dir in [&state, &run.path().join("state")] {
                let chip = std::fs::read(dir.join("nvram0.raw")).unwrap();
                assert_eq!((chip[0], chip[0x88], chip[0x90]), (3, 3, second_bank));
                assert_eq!(
                    std::fs::read(dir.join("nvram0.raw.clock")).unwrap(),
                    record(200)
                );
            }
            assert_eq!(
                std::fs::read(file("nvram0-clock.raw")).unwrap(),
                record(200)
            );
            assert!(!file("node0-flash.raw.rtc").exists());

            let digest = || std::fs::read(file("node0-flash-state.raw")).unwrap();
            forget_flash_record(dir.path(), run.path(), &o2).unwrap();
            assert_eq!(digest(), [9; 512], "a start alone, or a disposable run");
            forget_flash_record(dir.path(), dir.path(), &o2).unwrap();
            assert_eq!(digest(), [0; 512]);
        }
    }
}
