//! The time of the clock chips, passed between iris and QEMU. iris keeps it
//! beside the chip's RAM, in `<store>.raw.clock`, and QEMU in the store
//! `<store>-clock`, as a tag naming the chip, the host's time and a DS1685's own.

use origami_machine::stores::state_path;
use origami_machine::{Build, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Passes the chips on when the machine has stopped: hold it while iris runs,
/// and drop it before the machine's lock.
pub struct Clocks(Vec<Pair>);

struct Pair {
    iris: PathBuf,
    ours: PathBuf,
    /// When iris last saved the chip's RAM before the run.
    before: Option<SystemTime>,
}

impl Clocks {
    /// Give iris, whose files are in `run`, the clocks of the machine in `dir`.
    /// A run with files of its own gives nothing back.
    pub fn take(dir: &Path, run: &Path, build: &Build) -> Result<Self> {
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
        Ok(Self(if dir == run { pairs } else { vec![] }))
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
        for pair in &self.0 {
            if let Err(error) = pair.take_back() {
                eprintln!("warning: QEMU will not see the guest's clock: {error}");
            }
        }
    }
}

impl Pair {
    fn take_back(&self) -> Result<()> {
        pass(&self.iris, &self.ours)?;
        match self.ram_saved() {
            Some(saved) if self.before != Some(saved) => self.date(saved),
            _ => Ok(()),
        }
    }

    /// iris keeps an old record while the guest has not set the clock, and some
    /// builds stamp a fixed date. One without the guest's time has to say when the
    /// RAM was saved, or QEMU would add the time of the run again.
    fn date(&self, saved: SystemTime) -> Result<()> {
        let mut record = read(&self.ours)?;
        let seconds = saved.duration_since(UNIX_EPOCH)?.as_secs() as i64;
        if record.len() == 16 && saved_at(&record).is_some_and(|at| at < seconds) {
            record[8..].copy_from_slice(&seconds.to_le_bytes());
            write(&self.ours, &record)?;
        }
        Ok(())
    }

    /// When the RAM whose time this is was last saved.
    fn ram_saved(&self) -> Option<SystemTime> {
        let ram = self.iris.with_extension("");
        ram.metadata().and_then(|meta| meta.modified()).ok()
    }
}

/// Copy the clock in `from` to `to` where it is the later.
fn pass(from: &Path, to: &Path) -> Result<()> {
    let clock = read(from)?;
    if saved_at(&clock) > saved_at(&read(to)?) {
        write(to, &clock)?;
    }
    Ok(())
}

/// When a clock was saved; None for the zeros of a new store.
fn saved_at(bytes: &[u8]) -> Option<i64> {
    let (tag, rest) = bytes.split_first_chunk::<8>()?;
    let time = rest.first_chunk::<8>()?;
    (*tag != [0; 8]).then(|| i64::from_le_bytes(*time))
}

/// An O2 made before `machine.rtc` can have its chip in iris's own files, named
/// after the flash: move it from `dir` to where the run in `run` has it.
fn adopt_o2_chip(dir: &Path, run: &Path) -> Result<()> {
    let old = |name: &str| dir.join(format!("node0-flash.raw.{name}"));
    let (ram, clock) = (old("rtc"), old("rtc.clock"));
    let ours = dir.join("nvram0.raw");
    let (theirs, mut kept) = (read(&ram)?, read(&ours)?);
    let written = |path: &Path| path.metadata().and_then(|m| m.modified()).ok();
    if kept.iter().all(|&b| b == 0) {
        kept.clone_from(&theirs);
    } else if theirs.len() == kept.len() && written(&ram) > written(&ours) {
        // iris kept only the century of the RAM's second bank.
        kept[..0x80].copy_from_slice(&theirs[..0x80]);
        kept[0x88] = theirs[0x88];
    }
    if !theirs.is_empty() {
        write(&run.join("nvram0.raw"), &kept)?;
    }
    pass(&clock, &run.join("nvram0.raw.clock"))?;
    for old in [ram, clock] {
        if dir == run && old.exists() {
            std::fs::remove_file(old)?;
        }
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    match std::fs::read(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        read => read.map_err(|error| format!("cannot read {}: {error}", path.display()).into()),
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    file.write_all(bytes)?;
    file.persist(path).map_err(|error| error.error)?;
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
        drop(Clocks::take(dir.path(), dir.path(), octane2).unwrap());
        assert!(!iris.exists());
        assert_eq!(std::fs::read(&qemu).unwrap(), [0; 24]);

        std::fs::write(&qemu, record(100)).unwrap();
        let clocks = Clocks::take(dir.path(), dir.path(), octane2).unwrap();
        assert_eq!(std::fs::read(&iris).unwrap(), record(100));
        std::fs::write(&iris, record(200)).unwrap();
        drop(clocks);
        assert_eq!(std::fs::read(&qemu).unwrap(), record(200));

        // What iris kept is never put back in time.
        std::fs::write(&qemu, record(150)).unwrap();
        drop(Clocks::take(dir.path(), dir.path(), octane2).unwrap());
        assert_eq!(std::fs::read(&iris).unwrap(), record(200));

        // A Fuel's record ends with the time of the save.
        let fuel = builds.iter().find(|b| b.product == "fuel").unwrap();
        let short = [&b"M48TREF1"[..], &300_i64.to_le_bytes()].concat();
        std::fs::write(&qemu, &short).unwrap();
        drop(Clocks::take(dir.path(), dir.path(), fuel).unwrap());
        assert_eq!(std::fs::read(&iris).unwrap(), short);

        // iris saved the chip's RAM, and left the record or stamped an old date.
        for (stamp, save) in [(None, 900), (Some(1000_i64), 1200_i64)] {
            let clocks = Clocks::take(dir.path(), dir.path(), fuel).unwrap();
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
        assert!(Clocks::take(dir.path(), dir.path(), indy)
            .unwrap()
            .0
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
            drop(Clocks::take(dir.path(), run.path(), &o2).unwrap());
            assert_eq!(std::fs::read(file("nvram0.raw")).unwrap(), ours);
            assert!(file("node0-flash.raw.rtc").exists());

            drop(Clocks::take(dir.path(), dir.path(), &o2).unwrap());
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
