//! Ready-made disks: which ones fit a machine, and the download behind Create.

use super::core::{Core, FirmwareSource};
use super::disks::{free_space, size_label};
use super::error::{CoreError, CoreResult, ErrorKind};
use super::operation::Control;
use origami_machine::ready::{self, DownloadError, Event};
use std::path::{Path, PathBuf};

/// A disk the server offers for a machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadyDisk {
    /// Pass to `SystemDisk::Ready`.
    pub name: String,
    /// The OS release.
    pub version: String,
    pub bytes: u64,
    /// Already downloaded, so Create needs no download.
    pub cached: bool,
    /// What to show in the list, such as `IRIX 6.5.22, 835 MB`.
    pub label: String,
    /// Sign-in guidance when the publisher verified this exact disk.
    pub login_hint: Option<String>,
    /// Additional space for the download and the machine's disk copy.
    pub space_required: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMachinePick {
    pub offering: String,
    pub engine: String,
    pub product: String,
    pub title: String,
    pub detail: String,
    pub disk: ReadyDisk,
}

struct Pick {
    offering: &'static str,
    engine: &'static str,
    title: &'static str,
    disk_name: &'static str,
}

const PICKS: [Pick; 2] = [
    Pick {
        offering: "indy.1",
        engine: "iris",
        title: "Indy: See an SGI desktop",
        disk_name: "irix/6.5.22/indy-uber-f83b5c1e.chd",
    },
    Pick {
        offering: "octane2.1",
        engine: "qemu",
        title: "Octane2: 3D graphics and games",
        disk_name: "irix/6.5.30/ip30-games-uber-e8fcdfb3.chd",
    },
];

fn ordered_picks(platform: super::Platform) -> [&'static Pick; 2] {
    let mut order = [&PICKS[0], &PICKS[1]];
    if platform != super::Platform::Android {
        order.reverse();
    }
    order
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMachineMedia {
    pub picks: Vec<NewMachinePick>,
    pub offerings: Vec<ReadyOffering>,
}

pub struct ReadyRefresh<T> {
    pub entries: Vec<T>,
    pub fetched: bool,
}

/// Compatible ready-made disks for one engine and configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadyOffering {
    pub engine: String,
    pub offering: String,
    pub disks: Vec<ReadyDisk>,
    pub firmware_offline: bool,
}

/// A downloaded disk, for Preferences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedDisk {
    /// Pass to `Core::remove_cached_disk`.
    pub key: String,
    /// What to call it, such as `IRIX 6.5.22 (ip30-uber-05d2f7a8.chd)`.
    pub label: String,
    pub bytes: u64,
}

impl Pick {
    fn disk<'a>(&self, disks: &'a [ready::Disk], machine: (&str, &str)) -> Option<&'a ready::Disk> {
        disks
            .iter()
            .find(|disk| disk.name == self.disk_name && fits(disk, machine))
    }
}

/// Whether `disk` is for a machine of this product with this processor.
fn fits(disk: &ready::Disk, machine: (&str, &str)) -> bool {
    origami_machine::vocabulary::get().takes_disk(machine, &disk.machines, &disk.board)
}

/// The release, with a mark when the disk adds games to its base disk.
fn release_label(d: &ready::Disk) -> String {
    let os =
        d.os.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("IRIX");
    let version = d.version.trim();
    let with = if d.games.is_empty() {
        ""
    } else {
        " with games"
    };
    if version.is_empty() {
        format!("{os}{with}")
    } else {
        format!("{os} {version}{with}")
    }
}

/// The list label, such as `IRIX 6.5.22, 835 MB`.
fn ready_label(d: &ready::Disk, cached: bool) -> String {
    format!(
        "{}, {}{}",
        release_label(d),
        size_label(d.size),
        if cached { ", downloaded" } else { "" }
    )
}

fn login_hint(disk: &ready::Disk) -> Option<String> {
    let login = disk.login.as_ref()?;
    let screen = match login.screen {
        ready::LoginScreen::Greeter => "the sign-in screen",
        ready::LoginScreen::Console => "the console",
    };
    let password = match login.password {
        ready::LoginPassword::None => "There is no password.",
        ready::LoginPassword::Required => "A password is required.",
    };
    Some(format!(
        "At {screen}, sign in as {}. {password}",
        login.user
    ))
}

fn ready_disk(disk: &ready::Disk, cache: &ready::Cache, library: &Path) -> ReadyDisk {
    let cached = cache.cached_path(disk).is_some();
    let space = ReadySpace::new(
        if cached { 0 } else { cache.bytes_left(disk) },
        disk.size,
        &cache.dir_of(disk),
        library,
    );
    ReadyDisk {
        name: disk.name.clone(),
        version: disk.version.clone(),
        bytes: disk.size,
        cached,
        label: ready_label(disk, cached),
        login_hint: login_hint(disk),
        space_required: space.label(),
    }
}

/// The Preferences label, such as `IRIX 6.5.22 (ip30-uber-05d2f7a8.chd)`.
fn cached_label(d: &ready::Disk, file: &str) -> String {
    format!("{} ({file})", release_label(d))
}

fn failure(error: DownloadError) -> CoreError {
    match error {
        DownloadError::Cancelled => {
            CoreError::new(ErrorKind::Cancelled, "the download was cancelled")
        }
        DownloadError::Failed(text) => CoreError::new(ErrorKind::Io, text),
    }
}

/// Whether the volumes of `a` and `b` are the same one, where that can be told.
fn same_volume(a: &std::path::Path, b: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        matches!((std::fs::metadata(a), std::fs::metadata(b)), (Ok(a), Ok(b)) if a.dev() == b.dev())
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        false
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ReadySpace {
    download: u64,
    copy: u64,
    shared: bool,
}

fn existing_directory(path: &Path) -> &Path {
    path.ancestors()
        .find(|ancestor| ancestor.is_dir())
        .unwrap_or_else(|| {
            if path.is_relative() {
                Path::new(".")
            } else {
                path
            }
        })
}

fn required_size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        let tenths = bytes.div_ceil(100_000_000);
        format!("{}.{} GB", tenths / 10, tenths % 10)
    } else if bytes >= 1_000_000 {
        format!("{} MB", bytes.div_ceil(1_000_000))
    } else if bytes == 1 {
        "1 byte".into()
    } else {
        format!("{bytes} bytes")
    }
}

impl ReadySpace {
    fn new(download: u64, copy: u64, cache: &Path, library: &Path) -> Self {
        Self {
            download,
            copy,
            shared: same_volume(existing_directory(cache), existing_directory(library)),
        }
    }

    fn cache_minimum(&self) -> u64 {
        if self.shared {
            self.download.saturating_add(self.copy)
        } else {
            self.download
        }
    }

    fn label(&self) -> String {
        if self.download == 0 {
            format!(
                "Needs {} free in the machine library.",
                required_size(self.copy)
            )
        } else if self.shared {
            format!(
                "Needs {} free for the download and the machine’s copy.",
                required_size(self.cache_minimum())
            )
        } else {
            format!(
                "Needs {} free in the download cache and {} free in the machine library.",
                required_size(self.download),
                required_size(self.copy)
            )
        }
    }

    fn check(&self, cache: &Path, library: &Path) -> std::result::Result<(), DownloadError> {
        let cache_free = free_space(cache);
        let library_free = free_space(library);
        let needed = self.cache_minimum();
        if needed > cache_free {
            let what = if self.shared {
                "The download and the machine’s copy need"
            } else {
                "The download needs"
            };
            return Err(DownloadError::Failed(format!(
                "{what} {} and the download folder has {} free",
                required_size(needed),
                size_label(cache_free)
            )));
        }
        if self.copy > library_free {
            return Err(DownloadError::Failed(format!(
                "The machine’s copy needs {} and the library folder has {} free",
                required_size(self.copy),
                size_label(library_free)
            )));
        }
        Ok(())
    }
}

/// The cached file for `name`, downloading and checking it first when needed,
/// with the catalogue checksum and a hold the caller keeps while copying. Both
/// volumes must have room, and the disk must fit the offering before download.
pub(crate) fn acquire(
    name: &str,
    machine: (&str, &str),
    library: &std::path::Path,
    cache_dir: Option<&std::path::Path>,
    control: &Control,
) -> CoreResult<(PathBuf, ready::Lock, String)> {
    let cache = ready::Cache::selected(cache_dir).map_err(CoreError::machine)?;
    let disk = cache
        .cached_index()
        .map_err(CoreError::machine)?
        .into_iter()
        .find(|d| d.name == name)
        .ok_or_else(|| CoreError::new(ErrorKind::NotFound, format!("no ready-made disk {name}")))?;
    if !fits(&disk, machine) {
        return Err(CoreError::new(
            ErrorKind::Invalid,
            "That disk is not for the machine you chose. Pick the disk again.",
        ));
    }
    let hold = |disk: &ready::Disk| cache.hold(disk).map_err(failure);
    if cache.cached_path(&disk).is_none() {
        let library = existing_directory(library);
        cache
            .download_with_preflight(
                &disk,
                |cache, remaining| {
                    ReadySpace::new(remaining, disk.size, cache, library).check(cache, library)
                },
                &mut |event| {
                    match event {
                        Event::Downloading { done, total } => {
                            control.progress(format!(
                                "Downloading {} of {}",
                                size_label(done),
                                size_label(total)
                            ));
                            control.fraction(done as f32 / total.max(1) as f32);
                        }
                        Event::Checking => control.progress("Checking the download"),
                    }
                    !control.is_cancelled()
                },
            )
            .map_err(failure)?;
    }
    let held = hold(&disk)?;
    let path = cache.cached_path(&disk).ok_or_else(|| {
        CoreError::new(
            ErrorKind::NotFound,
            "The downloaded disk is gone. Try again.",
        )
    })?;
    Ok((path, held, disk.sha256))
}

fn compatible_disks(
    cache: &ready::Cache,
    index: &[ready::Disk],
    build: &origami_machine::Build,
    library: &Path,
) -> Vec<ReadyDisk> {
    index
        .iter()
        .filter(|d| fits(d, (&build.product, &build.processor.id)))
        .map(|d| ready_disk(d, cache, library))
        .collect()
}

impl Core {
    /// Suggested machines with verified catalogue entries for their preferred disks.
    pub fn new_machine_picks(&self) -> CoreResult<Vec<NewMachinePick>> {
        let cache = ready::Cache::selected(self.inner.config.cache_dir.as_deref())
            .map_err(CoreError::machine)?;
        let disks = cache.index().map_err(CoreError::machine)?;
        self.new_machine_picks_from(&cache, &disks, true)
    }

    /// Refresh recommendations, restricting a cached index to usable offline media.
    pub fn chooser_picks(&self) -> CoreResult<ReadyRefresh<NewMachinePick>> {
        let cache = ready::Cache::selected(self.inner.config.cache_dir.as_deref())
            .map_err(CoreError::machine)?;
        let refresh = cache.refresh_index().map_err(CoreError::machine)?;
        Ok(ReadyRefresh {
            entries: self.new_machine_picks_from(&cache, &refresh.disks, refresh.fetched)?,
            fetched: refresh.fetched,
        })
    }

    /// Refresh the disks the New Machine form can use for this configuration.
    pub fn chooser_disks(
        &self,
        offering: &str,
        engine: &str,
        boot_prom: Option<&std::path::Path>,
    ) -> CoreResult<ReadyRefresh<ReadyDisk>> {
        let (_, build) = self.inner.find_offering(offering, Some(engine))?;
        let cache = ready::Cache::selected(self.inner.config.cache_dir.as_deref())
            .map_err(CoreError::machine)?;
        let refresh = cache.refresh_index().map_err(CoreError::machine)?;
        Ok(self.chooser_disks_from(&cache, refresh, engine, &build, boot_prom))
    }

    fn chooser_disks_from(
        &self,
        cache: &ready::Cache,
        refresh: ready::IndexRefresh,
        engine: &str,
        build: &origami_machine::Build,
        boot_prom: Option<&std::path::Path>,
    ) -> ReadyRefresh<ReadyDisk> {
        let mut entries = compatible_disks(cache, &refresh.disks, build, &self.root());
        if !refresh.fetched {
            entries.retain(|disk| disk.cached);
            if !entries.is_empty()
                && !self.firmware_offline(engine, build, boot_prom, &mut Default::default())
            {
                entries.clear();
            }
        }
        ReadyRefresh {
            entries,
            fetched: refresh.fetched,
        }
    }

    /// Read one index for the recommended picks and the full machine list.
    pub fn new_machine_media(&self, online: bool) -> CoreResult<NewMachineMedia> {
        let cache = ready::Cache::selected(self.inner.config.cache_dir.as_deref())
            .map_err(CoreError::machine)?;
        let disks = if online {
            cache.index()
        } else {
            cache.cached_index()
        }
        .map_err(CoreError::machine)?;
        Ok(NewMachineMedia {
            picks: self.new_machine_picks_from(&cache, &disks, online)?,
            offerings: self.ready_catalogue_from(&cache, &disks, !online)?,
        })
    }

    fn new_machine_picks_from(
        &self,
        cache: &ready::Cache,
        disks: &[ready::Disk],
        online: bool,
    ) -> CoreResult<Vec<NewMachinePick>> {
        let catalogue = self.catalogue()?;
        let library = self.root();
        let mut picks = Vec::new();
        let mut verified = std::collections::HashMap::new();
        let platform = self.inner.config.profile.platform;
        for pick in ordered_picks(platform) {
            let Some(offering) = catalogue.iter().find(|o| {
                o.id == pick.offering
                    && o.engine == pick.engine
                    && o.firmware != FirmwareSource::UserSupplied
                    && o.memory_choices
                        .iter()
                        .any(|choice| choice.mib == o.memory_default_mib && choice.allowed)
            }) else {
                continue;
            };
            let (_, build) = self
                .inner
                .find_offering(&offering.id, Some(&offering.engine))?;
            let Some(disk) = pick.disk(disks, (&build.product, &build.processor.id)) else {
                continue;
            };
            let selected_disk = ready_disk(disk, cache, &library);
            if !online
                && (!selected_disk.cached
                    || !self.firmware_offline(&offering.engine, &build, None, &mut verified))
            {
                continue;
            }
            let media = if selected_disk.cached {
                format!("{}, downloaded", release_label(disk))
            } else {
                format!(
                    "{}, {} download",
                    release_label(disk),
                    size_label(disk.size)
                )
            };
            let title = if pick.offering == "indy.1" && platform != super::Platform::Android {
                "Indy: Smaller download, less memory"
            } else {
                pick.title
            };
            picks.push(NewMachinePick {
                offering: offering.id.clone(),
                engine: offering.engine.clone(),
                product: offering.product.clone(),
                title: title.into(),
                detail: format!(
                    "{media}, {} memory",
                    super::memory_label(offering.memory_default_mib),
                ),
                disk: selected_disk,
            });
        }
        Ok(picks)
    }

    /// The disks for the offering, in the server's order. Asks the server, so
    /// not on a UI thread; the last list is used when it cannot be reached,
    /// and an error says there is none.
    pub fn ready_disks(&self, offering: &str) -> CoreResult<Vec<ReadyDisk>> {
        self.ready_disks_for(offering, None)
    }

    pub fn ready_disks_for(
        &self,
        offering: &str,
        engine: Option<&str>,
    ) -> CoreResult<Vec<ReadyDisk>> {
        self.ready_disks_from(offering, engine, ready::Cache::index)
    }

    fn ready_disks_from(
        &self,
        offering: &str,
        engine: Option<&str>,
        index: impl FnOnce(&ready::Cache) -> origami_machine::Result<Vec<ready::Disk>>,
    ) -> CoreResult<Vec<ReadyDisk>> {
        let (_, offering) = self.inner.find_offering(offering, engine)?;
        let cache = ready::Cache::selected(self.inner.config.cache_dir.as_deref())
            .map_err(CoreError::machine)?;
        let index = index(&cache).map_err(CoreError::machine)?;
        Ok(compatible_disks(&cache, &index, &offering, &self.root()))
    }

    fn firmware_offline(
        &self,
        engine: &str,
        build: &origami_machine::Build,
        boot_prom: Option<&std::path::Path>,
        verified: &mut std::collections::HashMap<String, bool>,
    ) -> bool {
        engine == "iris"
            || build
                .firmware
                .iter()
                .filter(|item| item.required)
                .all(|item| {
                    if item.name == "boot-prom" && boot_prom.is_some_and(|path| path.is_file()) {
                        return true;
                    }
                    *verified.entry(item.kind.clone()).or_insert_with(|| {
                        origami_machine::assets::firmware_cached(
                            &item.kind,
                            self.inner.config.cache_dir.as_deref(),
                        )
                    })
                })
    }

    /// Fetch one index for the chooser and match it against every installed engine.
    pub fn ready_catalogue(&self) -> CoreResult<Vec<ReadyOffering>> {
        let cache = ready::Cache::selected(self.inner.config.cache_dir.as_deref())
            .map_err(CoreError::machine)?;
        let index = cache.index().map_err(CoreError::machine)?;
        self.ready_catalogue_from(&cache, &index, false)
    }

    fn ready_catalogue_from(
        &self,
        cache: &ready::Cache,
        index: &[ready::Disk],
        check_firmware: bool,
    ) -> CoreResult<Vec<ReadyOffering>> {
        let library = self.root();
        let summaries: Vec<_> = index
            .iter()
            .map(|disk| (disk, ready_disk(disk, cache, &library)))
            .collect();
        let mut matches = Vec::new();
        let mut verified = std::collections::HashMap::new();
        for (number, engine) in self.inner.engines.iter().enumerate() {
            let engine = engine.info().id;
            let machines = self.inner.describe(number)?;
            for build in &machines.builds {
                if origami_machine::vocabulary::get().unlisted(&build.product) {
                    continue;
                }
                let disks: Vec<_> = summaries
                    .iter()
                    .filter(|(disk, _)| fits(disk, (&build.product, &build.processor.id)))
                    .map(|(_, summary)| summary.clone())
                    .collect();
                if !disks.is_empty() {
                    matches.push(ReadyOffering {
                        engine: engine.clone(),
                        offering: build.id.to_string(),
                        disks,
                        firmware_offline: check_firmware
                            && self.firmware_offline(&engine, build, None, &mut verified),
                    });
                }
            }
        }
        Ok(matches)
    }

    pub fn cached_disks(&self) -> CoreResult<Vec<CachedDisk>> {
        let cache = ready::Cache::selected(self.inner.config.cache_dir.as_deref())
            .map_err(CoreError::machine)?;
        let index = cache.cached_index().unwrap_or_default();
        Ok(cache
            .cached()
            .map_err(CoreError::machine)?
            .into_iter()
            .map(|c| {
                let label = match index.iter().find(|d| d.sha256 == c.key) {
                    Some(d) => cached_label(d, &c.file),
                    None => c.file,
                };
                CachedDisk {
                    key: c.key,
                    label,
                    bytes: c.bytes,
                }
            })
            .collect())
    }

    pub fn check_cached_disks(&self, thorough: bool) -> super::operation::Operation {
        let cache_dir = self.inner.config.cache_dir.clone();
        self.inner.operation(
            "Checking downloaded disks",
            None,
            true,
            self.inner.slot.clone(),
            move |control| {
                let cache =
                    ready::Cache::selected(cache_dir.as_deref()).map_err(CoreError::machine)?;
                let cached = cache.cached_for_check().map_err(CoreError::machine)?;
                if cached.is_empty() {
                    return Ok(None);
                }
                let index = cache.cached_index().map_err(CoreError::machine)?;
                for (i, item) in cached.iter().enumerate() {
                    if control.is_cancelled() {
                        return Err(CoreError::new(
                            ErrorKind::Cancelled,
                            "The check was cancelled.",
                        ));
                    }
                    let disk = index
                        .iter()
                        .find(|d| {
                            d.sha256 == item.key
                                && d.name.rsplit('/').next() == Some(item.file.as_str())
                        })
                        .ok_or_else(|| {
                            CoreError::new(
                                ErrorKind::Invalid,
                                "A downloaded disk is not in the saved catalogue.",
                            )
                        })?;
                    control.progress(format!("Checking {}", item.file));
                    if thorough {
                        cache
                            .check(disk, &mut |done, total| {
                                control.fraction(
                                    (i as f32 + done as f32 / total.max(1) as f32)
                                        / cached.len() as f32,
                                );
                                !control.is_cancelled()
                            })
                            .map_err(failure)?;
                    } else {
                        let _hold = cache.hold(disk).map_err(failure)?;
                        if cache.cached_path(disk).is_none() {
                            return Err(CoreError::new(
                                ErrorKind::Invalid,
                                "A downloaded disk is missing or damaged.",
                            ));
                        }
                        control.fraction((i + 1) as f32 / cached.len() as f32);
                    }
                }
                Ok(None)
            },
        )
    }

    pub fn remove_cached_disk(&self, key: &str) -> CoreResult<()> {
        ready::Cache::selected(self.inner.config.cache_dir.as_deref())
            .map_err(CoreError::machine)?
            .remove(key)
            .map_err(CoreError::machine)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(board: &str, machines: &[&str]) -> ready::Disk {
        ready::Disk {
            name: "irix/x.chd".into(),
            url: String::new(),
            sha256: String::new(),
            size: 1,
            os: None,
            version: "6.5.22".into(),
            board: board.into(),
            machines: machines.iter().map(|m| m.to_string()).collect(),
            games: Vec::new(),
            login: None,
        }
    }

    #[test]
    fn ready_space_tracks_fresh_partial_and_cached_payloads() {
        let root = tempfile::tempdir().unwrap();
        let cache = ready::Cache::new(root.path());
        let library = root.path().join("library");
        let mut item = disk("ip30", &["octane2"]);
        let payload = b"whole disk";
        item.size = payload.len() as u64;
        item.sha256 = origami_machine::sha256_hex(payload);
        let folder = cache.dir_of(&item);
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("x.chd");
        let part = folder.join("x.chd.part");

        let need = |remaining| ReadySpace::new(remaining, item.size, &folder, &library).label();
        assert_eq!(ready_disk(&item, &cache, &library).space_required, need(10));
        std::fs::write(&part, b"four").unwrap();
        assert_eq!(ready_disk(&item, &cache, &library).space_required, need(6));
        std::fs::write(&part, b"oversized partial").unwrap();
        assert_eq!(ready_disk(&item, &cache, &library).space_required, need(10));

        std::fs::write(file, payload).unwrap();
        let cached = ready_disk(&item, &cache, &library);
        assert!(cached.cached);
        assert_eq!(
            cached.space_required,
            "Needs 10 bytes free in the machine library."
        );
    }

    #[test]
    fn ready_space_combines_only_when_the_storage_is_shared() {
        let shared = ReadySpace {
            download: 6,
            copy: 10,
            shared: true,
        };
        assert_eq!(shared.cache_minimum(), 16);
        assert_eq!(
            shared.label(),
            "Needs 16 bytes free for the download and the machine’s copy."
        );
        let separate = ReadySpace {
            shared: false,
            ..shared
        };
        assert_eq!(separate.cache_minimum(), 6);
        assert_eq!(
            separate.label(),
            "Needs 6 bytes free in the download cache and 10 bytes free in the machine library."
        );
    }

    #[test]
    fn ready_space_error_includes_the_same_combined_requirement_as_the_label() {
        let root = tempfile::tempdir().unwrap();
        let space = ReadySpace::new(u64::MAX - 4, 5, root.path(), root.path());
        if cfg!(unix) {
            assert_eq!(space.cache_minimum(), u64::MAX);
            let Err(DownloadError::Failed(message)) = space.check(root.path(), root.path()) else {
                panic!("an unfillable requirement must fail preflight");
            };
            assert!(message.contains(&required_size(space.cache_minimum())));
        }
        assert_eq!(required_size(1_000_001), "2 MB");
    }

    #[test]
    fn ready_disks_describe_only_their_verified_sign_in() {
        let root = tempfile::tempdir().unwrap();
        let cache = ready::Cache::new(root.path());
        let mut item = disk("ip30", &["octane2"]);
        assert_eq!(ready_disk(&item, &cache, root.path()).login_hint, None);

        for (screen, at) in [
            (ready::LoginScreen::Greeter, "the sign-in screen"),
            (ready::LoginScreen::Console, "the console"),
        ] {
            for (password, status) in [
                (ready::LoginPassword::None, "There is no password."),
                (ready::LoginPassword::Required, "A password is required."),
            ] {
                item.login = Some(ready::DiskLogin {
                    user: "operator".into(),
                    screen,
                    password,
                });
                assert_eq!(
                    ready_disk(&item, &cache, root.path()).login_hint,
                    Some(format!("At {at}, sign in as operator. {status}"))
                );
            }
        }
    }

    #[test]
    fn engines_sharing_an_offering_id_can_take_different_ready_disks() {
        use origami_engine::fake::FakeEngine;
        use std::sync::Arc;

        let root = tempfile::tempdir().unwrap();
        let mut config = super::super::Config::new(root.path());
        config.cache_dir = Some(root.path().join("cache"));
        let indigo = |engine, processor: &str| {
            Arc::new(FakeEngine::second(engine, |description| {
                let build = &mut description.builds[0];
                build.product = "indigo".into();
                build.id.product = build.product.clone();
                build.processor.id = processor.into();
            }))
        };
        let core = Core::new(
            config,
            vec![
                indigo("first", "r3000a-33-0m"),
                indigo("second", "r4000-100-1m"),
            ],
            None,
        )
        .unwrap();
        let index: Vec<_> = ["ip12", "ip20"]
            .into_iter()
            .map(|board| ready::Disk {
                name: format!("{board}.chd"),
                ..disk(board, &["indigo"])
            })
            .collect();
        for (engine, expected) in [("first", "ip12"), ("second", "ip20")] {
            let choices = core
                .ready_disks_from("indigo.1", Some(engine), |_| Ok(index.clone()))
                .unwrap();
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0].name, format!("{expected}.chd"));
        }
    }

    #[test]
    fn ready_catalogue_returns_only_configurations_with_a_compatible_disk() {
        use origami_engine::fake::FakeEngine;
        use std::sync::Arc;
        let root = tempfile::tempdir().unwrap();
        let tested = FakeEngine::second("test", |description| {
            description.builds.truncate(1);
            let build = &mut description.builds[0];
            build.product = "octane".into();
            build.id.product = build.product.clone();
        });
        let core = Core::new(
            super::super::Config::new(root.path()),
            vec![
                Arc::new(tested),
                Arc::new(FakeEngine::second("other", |description| {
                    description.builds.truncate(1);
                })),
            ],
            None,
        )
        .unwrap();

        let cache = ready::Cache::new(root.path().join("cache"));
        let index = [disk("ip30", &["octane"]), disk("ip24", &["indy"])];
        let choices = core.ready_catalogue_from(&cache, &index, false).unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].engine, "test");
        assert_eq!(choices[0].offering, "octane.1");
        assert_eq!(choices[0].disks.len(), 1);
        assert!(core
            .ready_catalogue_from(&cache, &[], false)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn check_rejects_an_unknown_file_in_a_known_cache_directory() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let key = origami_machine::sha256_hex(b"abc");
        let folder = cache.join("disks").join(&key);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("x.chd"), b"abc").unwrap();
        std::fs::write(folder.join("unexpected.chd"), b"abc").unwrap();
        let index = format!(
            r#"{{"format":1,"disks":[{{"name":"irix/x.chd","url":"https://origami-dist.irix.fans/irix/x.chd","sha256":"{key}","size":3,"version":"6.5.22","board":"ip30","machines":["octane"]}}]}}"#
        );
        std::fs::write(cache.join("disks/index.json"), index).unwrap();
        let mut config = super::super::Config::new(root.path().join("library"));
        config.cache_dir = Some(cache);
        let core = Core::new(
            config,
            vec![std::sync::Arc::new(origami_engine::fake::FakeEngine::new())],
            None,
        )
        .unwrap();
        for thorough in [false, true] {
            assert!(matches!(
                core.check_cached_disks(thorough)
                    .wait(Some(std::time::Duration::from_secs(10))),
                super::super::OperationState::Failed(_)
            ));
        }
        std::fs::remove_file(folder.join("unexpected.chd")).unwrap();
        assert_eq!(
            core.check_cached_disks(true)
                .wait(Some(std::time::Duration::from_secs(10))),
            super::super::OperationState::Succeeded
        );
    }

    #[test]
    fn a_games_disk_is_listed_apart_from_its_base_disk() {
        let base = ready::Disk {
            size: 1_400_000_000,
            ..disk("ip30", &["octane2"])
        };
        let games = ready::Disk {
            size: 1_500_000_000,
            games: vec!["SGI Quake".into(), "SGI Doom".into()],
            ..base.clone()
        };
        assert_eq!(ready_label(&base, false), "IRIX 6.5.22, 1.4 GB");
        assert_eq!(ready_label(&games, false), "IRIX 6.5.22 with games, 1.5 GB");
        assert_eq!(
            ready_label(&games, true),
            "IRIX 6.5.22 with games, 1.5 GB, downloaded"
        );
    }

    #[test]
    fn release_label_defaults_to_irix_and_uses_explicit_os() {
        let irix = disk("ip30", &["octane2"]);
        assert_eq!(release_label(&irix), "IRIX 6.5.22");
        let linux = ready::Disk {
            os: Some("Linux".into()),
            version: "Debian 12".into(),
            size: 2_000_000_000,
            ..disk("ia64", &["altix350"])
        };
        assert_eq!(release_label(&linux), "Linux Debian 12");
        assert_eq!(ready_label(&linux, false), "Linux Debian 12, 2.0 GB");
        let bare = ready::Disk {
            os: Some("Linux".into()),
            version: "  ".into(),
            ..linux.clone()
        };
        assert_eq!(release_label(&bare), "Linux");
        let blank_os = ready::Disk {
            os: Some("  ".into()),
            version: " 6.5.22 ".into(),
            ..linux
        };
        assert_eq!(release_label(&blank_os), "IRIX 6.5.22");
    }

    #[test]
    fn a_disk_fits_its_products_and_an_indigo2_disk_its_board() {
        let ip30 = disk("ip30", &["octane2", "octane"]);
        assert!(fits(&ip30, ("octane", "")));
        assert!(!fits(&ip30, ("indy", "")));
        let ip28 = disk("ip28", &["indigo2"]);
        assert!(fits(&ip28, ("indigo2-ip28", "")));
        assert!(!fits(&ip28, ("indigo2", "")));
    }
    #[test]
    fn android_starts_with_indy_and_desktop_starts_with_octane2() {
        use super::super::Platform;
        let choices = |platform| ordered_picks(platform).map(|pick| (pick.engine, pick.offering));
        assert_eq!(
            choices(Platform::Android),
            [("iris", "indy.1"), ("qemu", "octane2.1")]
        );
        for platform in [Platform::Linux, Platform::Macos, Platform::Windows] {
            assert_eq!(
                choices(platform),
                [("qemu", "octane2.1"), ("iris", "indy.1")]
            );
        }
    }

    #[test]
    fn desktop_offline_disks_require_cached_media_and_configuration_firmware() {
        use origami_engine::{fake::FakeEngine, Engine};
        use std::sync::Arc;

        let root = tempfile::tempdir().unwrap();
        let engine = Arc::new(FakeEngine::second("qemu", |_| {}));
        let mut build = engine.describe().unwrap().builds[0].clone();
        build.product = "octane2".into();
        build.firmware = vec![origami_machine::describe::Firmware {
            name: "boot-prom".into(),
            kind: "ip30-prom".into(),
            required: true,
            size: None,
            property: None,
        }];
        let mut config = super::super::Config::new(root.path());
        config.cache_dir = Some(root.path().into());
        let core = Core::new(config, vec![engine], None).unwrap();
        let cache = ready::Cache::new(root.path());
        let cached = ready::Disk {
            name: "irix/cached.chd".into(),
            sha256: origami_machine::sha256_hex(b"x"),
            ..disk("ip30", &["octane2"])
        };
        let missing = ready::Disk {
            name: "irix/missing.chd".into(),
            sha256: origami_machine::sha256_hex(b"y"),
            ..cached.clone()
        };
        let folder = cache.dir_of(&cached);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("cached.chd"), b"x").unwrap();
        let index = |fetched| ready::IndexRefresh {
            disks: vec![missing.clone(), cached.clone()],
            fetched,
        };
        let available = |build: &origami_machine::Build, boot_prom: Option<&std::path::Path>| {
            core.chooser_disks_from(&cache, index(false), "qemu", build, boot_prom)
        };
        assert!(available(&build, None).entries.is_empty());
        assert_eq!(
            core.chooser_disks_from(&cache, index(true), "qemu", &build, None)
                .entries
                .len(),
            2
        );

        let prom = root.path().join("supplied.rom");
        std::fs::write(&prom, b"firmware fixture").unwrap();
        let result = available(&build, Some(prom.as_path()));
        assert!(!result.fetched);
        assert_eq!(
            result
                .entries
                .iter()
                .map(|disk| disk.name.as_str())
                .collect::<Vec<_>>(),
            ["irix/cached.chd"]
        );
        assert!(result.entries[0].cached);

        build.firmware[0].name = "io-prom".into();
        assert!(available(&build, Some(prom.as_path())).entries.is_empty());
        let iris = core.chooser_disks_from(&cache, index(false), "iris", &build, None);
        assert_eq!(iris.entries.len(), 1);
    }

    #[test]
    fn offline_picks_require_a_cached_named_disk() {
        use origami_engine::fake::FakeEngine;
        use std::sync::Arc;

        let root = tempfile::tempdir().unwrap();
        let core = Core::new(
            super::super::Config::new(root.path()),
            vec![Arc::new(FakeEngine::second("iris", |_| {}))],
            None,
        )
        .unwrap();
        let cache = ready::Cache::new(root.path());
        let disk = ready::Disk {
            name: PICKS[0].disk_name.into(),
            sha256: origami_machine::sha256_hex(b"x"),
            ..disk("ip24", &["indy"])
        };
        let index = [disk];
        assert!(core
            .new_machine_picks_from(&cache, &index, false)
            .unwrap()
            .is_empty());
        let folder = cache.dir_of(&index[0]);
        std::fs::create_dir_all(&folder).unwrap();
        let basename = index[0].name.rsplit('/').next().unwrap();
        std::fs::write(folder.join(basename), b"x").unwrap();
        let picks = core.new_machine_picks_from(&cache, &index, false).unwrap();
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].disk.name, PICKS[0].disk_name);
        assert!(picks[0].disk.cached);
    }

    #[test]
    fn picks_choose_their_release_and_edition_independent_of_index_order() {
        let indy = PICKS.iter().find(|p| p.offering == "indy.1").unwrap();
        let octane = PICKS.iter().find(|p| p.offering == "octane2.1").unwrap();
        let indy_disks = [
            ready::Disk {
                version: "5.3".into(),
                ..disk("ip24", &["indy"])
            },
            ready::Disk {
                name: indy.disk_name.into(),
                ..disk("ip24", &["indy"])
            },
        ];
        assert_eq!(
            indy.disk(&indy_disks, ("indy", "")).unwrap().version,
            "6.5.22"
        );
        let base = ready::Disk {
            version: "6.5.30".into(),
            ..disk("ip30", &["octane2"])
        };
        let octane_disks = [
            base.clone(),
            ready::Disk {
                games: vec!["Other game".into()],
                name: "other.chd".into(),
                ..base.clone()
            },
            ready::Disk {
                games: vec!["Game".into()],
                name: octane.disk_name.into(),
                ..base
            },
        ];
        assert_eq!(
            octane.disk(&octane_disks, ("octane2", "")).unwrap().name,
            octane.disk_name
        );
    }
}
