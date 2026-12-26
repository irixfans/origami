//! Stand-in stores for the unit tests, which cannot reach an engine.

use crate::stores::StorePreparer;
use crate::{Build, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// Creates zero-filled storage for each of a configuration's stores, or fails.
pub struct ZeroStores {
    pub fail: bool,
}

impl StorePreparer for ZeroStores {
    fn firmware(
        &self,
        _: &Build,
        boot_prom: Option<&Path>,
        io_prom: Option<&Path>,
    ) -> Result<(PathBuf, Option<PathBuf>)> {
        Ok((
            boot_prom.ok_or("no boot PROM given")?.into(),
            io_prom.map(Into::into),
        ))
    }

    fn stage_boot_prom(&self, _: &Build, _: &Path) -> Result<Option<tempfile::TempPath>> {
        Ok(None)
    }

    fn create_stores(&self, build: &Build, _: &Path, _: Option<&Path>, state: &Path) -> Result<()> {
        if self.fail {
            return Err("the init tool failed".into());
        }
        fs::create_dir(state)?;
        for item in &build.stores {
            fs::File::create(state.join(item.file()))?.set_len(item.size)?;
        }
        Ok(())
    }
}

/// How many steps of a change a test lets its child process take.
pub const STOP_AFTER: &str = "ORIGAMI_TEST_STOP_AFTER";

/// End the process, as losing its power would, once it has taken that many.
pub fn step() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static TAKEN: AtomicUsize = AtomicUsize::new(0);
    let taken = TAKEN.fetch_add(1, Ordering::Relaxed).to_string();
    if std::env::var(STOP_AFTER).is_ok_and(|stop| stop == taken) {
        std::process::abort();
    }
}

/// The recorded machine of `product` that lists the modules `at`.
fn listed(product: &str, at: &[&str]) -> Build {
    let builds = crate::test_machines().builds;
    let found = builds.into_iter().find(|build| {
        let modules: Vec<_> = build.modules.iter().map(|module| &*module.at).collect();
        build.product == product && modules == at
    });
    found.unwrap()
}

/// An Origin 300 that lists module 2 before module 1, whose PROM uses module 1.
pub(crate) fn origin300_module_1_last() -> Build {
    listed("origin300", &["2", "1"])
}

/// Origin 3200s whose console's C-brick is cabled to the later I-brick, and
/// that I-brick.
pub(crate) fn origin3200_crossed() -> [(Build, &'static str); 2] {
    [("001i14", "001i17"), ("001i11", "001i14")].map(|(first, second)| {
        let build = listed("origin3200", &["001c04", "001c07", first, second]);
        (build, second)
    })
}
