//! Ready-made disks: the published index, the shared download cache and the
//! checked download. Machines never use a cached file directly; they copy it.

use crate::assets::{cache_dir, https_agent, manifest, validate_https_url};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// One disk of `disks/index.json`. Fields the app does not use are ignored.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Disk {
    /// The disk's path on the server, which is also how the app names it.
    pub name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    /// Operating system name; omitted in older catalogues, which carry IRIX.
    #[serde(default)]
    pub os: Option<String>,
    /// The OS release.
    pub version: String,
    /// The board, which tells apart disks for one product such as the Indigo2.
    pub board: String,
    /// SGI product names, lowercase.
    pub machines: Vec<String>,
    /// The games a disk adds to its base disk; empty on a base disk.
    #[serde(default, rename = "contents", deserialize_with = "games_of")]
    pub games: Vec<String>,
    #[serde(default, deserialize_with = "verified_login")]
    pub login: Option<DiskLogin>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct DiskLogin {
    pub user: String,
    pub password: LoginPassword,
    pub screen: Option<LoginScreen>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LoginPassword {
    None,
    Required,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LoginScreen {
    Greeter,
    Console,
}

impl DiskLogin {
    pub fn valid_account(&self) -> bool {
        !self.user.is_empty()
            && self
                .user
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
    }
}

fn verified_login<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<DiskLogin>, D::Error> {
    fn present_screen<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> std::result::Result<Option<LoginScreen>, D::Error> {
        LoginScreen::deserialize(d).map(Some)
    }

    #[derive(Deserialize)]
    struct Entry {
        user: String,
        password: LoginPassword,
        #[serde(default, deserialize_with = "present_screen")]
        screen: Option<LoginScreen>,
        verified: String,
    }

    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<Entry>(value)
        .ok()
        .and_then(|entry| {
            let login = DiskLogin {
                user: entry.user,
                password: entry.password,
                screen: entry.screen,
            };
            (!entry.verified.trim().is_empty() && login.valid_account()).then_some(login)
        }))
}

/// The `games` list of a disk's `contents`; anything else reads as no games.
fn games_of<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
    let contents = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(contents["games"].clone()).unwrap_or_default())
}

#[derive(Debug)]
pub struct IndexRefresh {
    pub disks: Vec<Disk>,
    /// False when the fetch failed and the saved list was used.
    pub fetched: bool,
}

#[derive(Deserialize)]
struct Index {
    format: u32,
    disks: Vec<serde_json::Value>,
}

/// What the download reports.
pub enum Event {
    Downloading { done: u64, total: u64 },
    Checking,
}

#[derive(Debug)]
pub enum DownloadError {
    Cancelled,
    Missing,
    Failed(String),
}

impl From<std::io::Error> for DownloadError {
    fn from(e: std::io::Error) -> Self {
        DownloadError::Failed(e.to_string())
    }
}

impl From<ureq::Error> for DownloadError {
    fn from(e: ureq::Error) -> Self {
        match e {
            ureq::Error::StatusCode(404) => Self::Missing,
            e => Self::Failed(e.to_string()),
        }
    }
}

impl From<crate::Error> for DownloadError {
    fn from(e: crate::Error) -> Self {
        DownloadError::Failed(e.to_string())
    }
}

fn root() -> Result<PathBuf> {
    Ok(cache_dir()?.join("disks"))
}

/// A download cache rooted in an explicitly selected directory.
#[derive(Clone, Debug)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into().join("disks"),
        }
    }
    pub fn selected(root: Option<&Path>) -> Result<Self> {
        Ok(Self::new(match root {
            Some(path) => path.to_path_buf(),
            None => cache_dir()?,
        }))
    }
    pub fn cached_index(&self) -> Result<Vec<Disk>> {
        parse(
            &std::fs::read_to_string(self.root.join("index.json"))?,
            &manifest()?.base_url,
        )
    }
    pub fn index(&self) -> Result<Vec<Disk>> {
        Ok(self.refresh_index()?.disks)
    }

    pub fn refresh_index(&self) -> Result<IndexRefresh> {
        let base = manifest()?.base_url;
        self.index_from_fetch(&base, fetch_index_text(&base))
    }

    /// Read the Android chooser index without treating a missing offline cache as an error.
    pub fn chooser_index(&self, online: bool) -> Result<IndexRefresh> {
        if !online {
            return self.chooser_cached_index();
        }
        let base = manifest()?.base_url;
        self.chooser_index_from_fetch(&base, fetch_index_text(&base))
    }

    fn chooser_cached_index(&self) -> Result<IndexRefresh> {
        let disks = match self.cached_index() {
            Err(error) if index_missing(&error) => Vec::new(),
            result => result?,
        };
        Ok(IndexRefresh {
            disks,
            fetched: false,
        })
    }

    fn chooser_index_from_fetch(
        &self,
        base: &str,
        fetched: Result<String>,
    ) -> Result<IndexRefresh> {
        match fetched {
            Err(error) if index_connection_failed(&error) => self.chooser_cached_index(),
            fetched => self.index_from_fetch(base, fetched),
        }
    }

    fn index_from_fetch(&self, base: &str, fetched: Result<String>) -> Result<IndexRefresh> {
        let text = match fetched {
            Ok(text) => text,
            Err(fetch_error) => {
                return self
                    .cached_index()
                    .map(|disks| IndexRefresh {
                        disks,
                        fetched: false,
                    })
                    .map_err(|cache_error| {
                        if index_missing(&cache_error) {
                            fetch_error
                        } else {
                            cache_error
                        }
                    });
            }
        };
        let disks = parse(&text, base)?;
        std::fs::create_dir_all(&self.root)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.root)?;
        temp.write_all(text.as_bytes())?;
        temp.persist(self.root.join("index.json"))
            .map_err(|e| e.error)?;
        Ok(IndexRefresh {
            disks,
            fetched: true,
        })
    }
    pub fn dir_of(&self, disk: &Disk) -> PathBuf {
        self.root.join(&disk.sha256)
    }
    pub fn cached_path(&self, disk: &Disk) -> Option<PathBuf> {
        let path = self.dir_of(disk).join(file_name(disk));
        std::fs::metadata(&path)
            .is_ok_and(|m| m.len() == disk.size)
            .then_some(path)
    }
    pub fn hold(&self, disk: &Disk) -> std::result::Result<Lock, DownloadError> {
        lock_in(&self.dir_of(disk), false)
    }
    pub fn bytes_left(&self, disk: &Disk) -> u64 {
        let have = partial_size(&self.dir_of(disk).join(format!("{}.part", file_name(disk))));
        if have > disk.size {
            disk.size
        } else {
            disk.size - have
        }
    }

    pub fn download(
        &self,
        disk: &Disk,
        progress: &mut dyn FnMut(Event) -> bool,
    ) -> std::result::Result<PathBuf, DownloadError> {
        self.download_with_preflight(disk, |_, _| Ok(()), progress)
    }

    /// Check the remaining download under the same lock and after any partial-file cleanup.
    pub fn download_with_preflight(
        &self,
        disk: &Disk,
        preflight: impl FnOnce(&Path, u64) -> std::result::Result<(), DownloadError>,
        progress: &mut dyn FnMut(Event) -> bool,
    ) -> std::result::Result<PathBuf, DownloadError> {
        let dir = self.dir_of(disk);
        let _lock = lock_in(&dir, true)?;
        if let Some(path) = self.cached_path(disk) {
            return Ok(path);
        }
        let part = dir.join(format!("{}.part", file_name(disk)));
        let mut have = partial_size(&part);
        if have > disk.size {
            std::fs::remove_file(&part)?;
            have = 0;
        }
        preflight(&dir, disk.size - have)?;
        fetch(disk, &part, have, progress)?;
        finish(disk, &part, &dir.join(file_name(disk)), progress)
    }
    pub fn check(
        &self,
        disk: &Disk,
        progress: &mut dyn FnMut(u64, u64) -> bool,
    ) -> std::result::Result<(), DownloadError> {
        use sha2::{Digest, Sha256};
        let _hold = self.hold(disk)?;
        let path = self.cached_path(disk).ok_or_else(|| {
            DownloadError::Failed("The downloaded disk is missing or damaged.".into())
        })?;
        let mut file = std::fs::File::open(path)?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 1 << 20];
        let mut done = 0;
        loop {
            if !progress(done, disk.size) {
                return Err(DownloadError::Cancelled);
            }
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
            done += n as u64;
        }
        let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if done != disk.size || digest != disk.sha256 {
            return Err(DownloadError::Failed(
                "The downloaded disk is damaged.".into(),
            ));
        }
        Ok(())
    }
    pub fn cached(&self) -> Result<Vec<Cached>> {
        cached_in(&self.root)
    }
    pub fn cached_for_check(&self) -> Result<Vec<Cached>> {
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut found = Vec::new();
        for entry in entries {
            let dir = entry?;
            let key = dir.file_name().to_string_lossy().into_owned();
            if !is_sha256(&key) {
                continue;
            }
            for entry in std::fs::read_dir(dir.path())? {
                let file = entry?;
                let name = file.file_name().to_string_lossy().into_owned();
                if name == "lock" || name.ends_with(".part") {
                    continue;
                }
                found.push(Cached {
                    key: key.clone(),
                    file: name,
                    bytes: file.metadata()?.len(),
                });
            }
        }
        found.sort_by(|a, b| a.file.cmp(&b.file));
        Ok(found)
    }
    pub fn remove(&self, key: &str) -> Result<()> {
        remove_in(&self.root, key)
    }
}

fn fetch_index_text(base: &str) -> Result<String> {
    Ok(https_agent(Some(std::time::Duration::from_secs(20)))
        .get(&format!("{base}disks/index.json"))
        .call()?
        .body_mut()
        .read_to_string()?)
}

fn index_missing(error: &crate::Error) -> bool {
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

fn index_connection_failed(error: &crate::Error) -> bool {
    use std::io::ErrorKind;
    match error.downcast_ref::<ureq::Error>() {
        Some(
            ureq::Error::HostNotFound | ureq::Error::Timeout(_) | ureq::Error::ConnectionFailed,
        ) => true,
        Some(ureq::Error::Io(error)) => matches!(
            error.kind(),
            ErrorKind::ConnectionAborted
                | ErrorKind::ConnectionRefused
                | ErrorKind::ConnectionReset
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkDown
                | ErrorKind::NetworkUnreachable
                | ErrorKind::NotConnected
                | ErrorKind::TimedOut
                | ErrorKind::UnexpectedEof
        ),
        _ => false,
    }
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

/// Only disks on the server the app's firmware comes from, under safe names.
/// An entry that does not read or does not qualify is skipped, not fatal.
fn parse(text: &str, base: &str) -> Result<Vec<Disk>> {
    let index: Index = serde_json::from_str(text)?;
    if index.format != 1 {
        return Err(format!("disk index format {} is not understood", index.format).into());
    }
    Ok(index
        .disks
        .into_iter()
        .filter_map(|d| serde_json::from_value::<Disk>(d).ok())
        .filter(|d| {
            is_sha256(&d.sha256)
                && d.size > 0
                && d.url == format!("{base}{}", d.name)
                && validate_https_url(&d.url).is_ok()
                && d.name.rsplit('/').next().is_some_and(|f| !f.is_empty())
        })
        .collect())
}

/// The last index fetched, without touching the network.
pub fn cached_index() -> Result<Vec<Disk>> {
    Cache::selected(None)?.cached_index()
}

/// Fetch the index, or use the last cached copy when offline.
pub fn index() -> Result<Vec<Disk>> {
    Cache::selected(None)?.index()
}

fn file_name(disk: &Disk) -> &str {
    disk.name.rsplit('/').next().unwrap_or(&disk.name)
}

/// The folder a disk is cached in, named by its digest as firmware is.
pub fn dir_of(disk: &Disk) -> Result<PathBuf> {
    Ok(Cache::selected(None)?.dir_of(disk))
}

/// The cached file, once the download finished and was checked.
pub fn cached_path(disk: &Disk) -> Option<PathBuf> {
    Cache::selected(None).ok()?.cached_path(disk)
}

/// A hold on a disk's cache folder, released when dropped, by the operating
/// system too if the process dies. A download holds it alone; a copy holds it
/// with other copies; `remove` refuses while anyone holds it.
pub struct Lock(#[allow(dead_code)] crate::control::HeldLock);

const BUSY: &str = "This disk is being downloaded or copied. Try again when that has finished.";

fn lock_in(dir: &Path, exclusive: bool) -> std::result::Result<Lock, DownloadError> {
    std::fs::create_dir_all(dir)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("lock"))?;
    let got = if exclusive {
        file.try_lock()
    } else {
        file.try_lock_shared()
    };
    got.map_err(|_| DownloadError::Failed(BUSY.into()))?;
    Ok(Lock(crate::control::HeldLock::new(file)))
}

/// Hold the cached disk while it is copied.
pub fn hold(disk: &Disk) -> std::result::Result<Lock, DownloadError> {
    Cache::selected(None)?.hold(disk)
}

/// Bytes still to download: the size less what a stopped download kept.
pub fn bytes_left(disk: &Disk) -> u64 {
    Cache::selected(None).map_or(disk.size, |cache| cache.bytes_left(disk))
}

/// Download a disk into the selected cache.
pub fn download(
    disk: &Disk,
    progress: &mut dyn FnMut(Event) -> bool,
) -> std::result::Result<PathBuf, DownloadError> {
    Cache::selected(None)?.download(disk, progress)
}

/// The response body as an owned reader, so it can move to the reading thread.
struct BodyReader(ureq::http::Response<ureq::Body>);

impl Read for BodyReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.body_mut().as_reader().read(buf)
    }
}

fn partial_size(part: &Path) -> u64 {
    std::fs::metadata(part).map_or(0, |m| m.len())
}

fn fetch(
    disk: &Disk,
    part: &Path,
    mut have: u64,
    progress: &mut dyn FnMut(Event) -> bool,
) -> std::result::Result<(), DownloadError> {
    if have == disk.size {
        return Ok(());
    }
    // No overall limit: the file is large; `stream` ends a stalled one.
    let agent = https_agent(None);
    let mut request = agent.get(&disk.url);
    if have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let response = request.call()?;
    let status = response.status().as_u16();
    // A server that ignores the range sends the whole file again.
    if status == 200 {
        have = 0;
    } else if status != 206 {
        return Err(DownloadError::Failed(format!(
            "the disk server answered HTTP {status}"
        )));
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(part)?;
    file.set_len(have)?;
    file.seek(SeekFrom::Start(have))?;
    let reader = spawn_reader(BodyReader(response));
    stream(reader, &mut file, have, disk.size, IDLE, progress)
}

/// How long a download may go without a byte before it is given up.
const IDLE: std::time::Duration = std::time::Duration::from_secs(60);

/// Write `chunks` to `file` from offset `have`. The reads run on their own thread
/// because ureq has no idle timeout; one that stalls is abandoned and never writes.
/// `progress` is asked every 250 ms, so a cancel never waits for the idle limit.
fn stream(
    chunks: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    file: &mut std::fs::File,
    mut have: u64,
    total: u64,
    idle: std::time::Duration,
    progress: &mut dyn FnMut(Event) -> bool,
) -> std::result::Result<(), DownloadError> {
    let again = |why: &str| {
        DownloadError::Failed(format!(
            "{why} Try again: it carries on from where it stopped."
        ))
    };
    let mut last = std::time::Instant::now();
    loop {
        if !progress(Event::Downloading { done: have, total }) {
            return Err(DownloadError::Cancelled);
        }
        match chunks.recv_timeout(std::time::Duration::from_millis(250)) {
            Ok(chunk) => {
                // A dropped connection is as resumable as a body that just ends.
                let chunk = chunk.map_err(|_| again("The download ended early."))?;
                if chunk.is_empty() {
                    break;
                }
                file.write_all(&chunk)?;
                have += chunk.len() as u64;
                last = std::time::Instant::now();
                if have > total {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if last.elapsed() < idle => {}
            Err(_) => {
                file.sync_all()?;
                return Err(again("The download stalled."));
            }
        }
    }
    file.sync_all()?;
    if have < total {
        return Err(again("The download ended early."));
    }
    Ok(())
}

/// Read `reader` in 1 MiB chunks on a new thread; an empty chunk ends it.
fn spawn_reader(
    mut reader: impl Read + Send + 'static,
) -> std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>> {
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    std::thread::spawn(move || loop {
        let mut buf = vec![0u8; 1 << 20];
        let sent = match reader.read(&mut buf) {
            Ok(n) => {
                buf.truncate(n);
                let end = n == 0;
                (tx.send(Ok(buf)).is_err(), end)
            }
            Err(e) => (tx.send(Err(e)).is_err(), true),
        };
        if sent.0 || sent.1 {
            break;
        }
    });
    rx
}

/// Check `part` against the index's digest and move it into place.
fn finish(
    disk: &Disk,
    part: &Path,
    dest: &Path,
    progress: &mut dyn FnMut(Event) -> bool,
) -> std::result::Result<PathBuf, DownloadError> {
    if !progress(Event::Checking) {
        return Err(DownloadError::Cancelled);
    }
    let digest = crate::sha256_file(part)?;
    if digest != disk.sha256 || std::fs::metadata(part)?.len() != disk.size {
        std::fs::remove_file(part)?;
        return Err(DownloadError::Failed(
            "The download is damaged. It was deleted. Try again.".into(),
        ));
    }
    std::fs::rename(part, dest)?;
    Ok(dest.to_path_buf())
}

/// A finished download in the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cached {
    /// The folder name, which `remove` takes.
    pub key: String,
    pub file: String,
    pub bytes: u64,
}

pub fn cached() -> Result<Vec<Cached>> {
    cached_in(&root()?)
}

fn cached_in(root: &Path) -> Result<Vec<Cached>> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return Ok(found);
    };
    for dir in entries
        .flatten()
        .filter(|e| is_sha256(&e.file_name().to_string_lossy()))
    {
        let Ok(files) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        for f in files.flatten() {
            let file = f.file_name().to_string_lossy().into_owned();
            let bytes = f.metadata().map_or(0, |m| m.len());
            if !file.ends_with(".part") && bytes > 0 {
                found.push(Cached {
                    key: dir.file_name().to_string_lossy().into_owned(),
                    file,
                    bytes,
                });
            }
        }
    }
    found.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(found)
}

/// Delete a cached disk, or the part of one, by `Cached::key`. Refused while
/// it is being downloaded or copied.
pub fn remove(key: &str) -> Result<()> {
    remove_in(&root()?, key)
}

fn remove_in(root: &Path, key: &str) -> Result<()> {
    if !is_sha256(key) {
        return Err("not a cached disk".into());
    }
    let dir = root.join(key);
    match std::fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err("not a cached disk".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    // Keep the lock inode so concurrent cache users keep locking the same file.
    let _lock = lock_in(&dir, true).map_err(|_| BUSY)?;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name() == "lock" {
            continue;
        }
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://origami-dist.irix.fans/";

    fn entry(name: &str, sha: &str) -> String {
        format!(
            r#"{{"name":"{name}","url":"{BASE}{name}","sha256":"{sha}","size":3,"version":"6.5.22",
            "board":"ip30","machines":["octane"],"format":"chd","contents":["anything"]}}"#
        )
    }

    #[test]
    fn only_http_not_found_is_a_missing_disk() {
        assert!(matches!(
            DownloadError::from(ureq::Error::StatusCode(404)),
            DownloadError::Missing
        ));
        let error = ureq::Error::StatusCode(500);
        let expected = error.to_string();
        assert!(matches!(
            DownloadError::from(error),
            DownloadError::Failed(message) if message == expected
        ));
    }

    #[test]
    fn invalid_or_unverified_login_leaves_the_disk_in_the_index() {
        use serde_json::json;

        let legacy: serde_json::Value =
            serde_json::from_str(&entry("irix/example.chd", &"a".repeat(64))).unwrap();
        let complete = json!({"user": "operator", "password": "none", "screen": "greeter", "verified": "recipe-1"});
        let invalid = [
            None,
            Some(serde_json::Value::Null),
            Some(json!([])),
            Some(json!({"user": "operator", "password": "none", "screen": "greeter"})),
            Some(
                json!({"user": "operator", "password": "unknown", "screen": "greeter", "verified": "recipe-1"}),
            ),
            Some(
                json!({"user": "operator", "password": "none", "screen": "unknown", "verified": "recipe-1"}),
            ),
            Some(
                json!({"user": "operator", "password": "none", "screen": "greeter", "verified": " "}),
            ),
            Some(
                json!({"user": "bad name", "password": "none", "screen": "greeter", "verified": "recipe-1"}),
            ),
        ];
        let listed = |login: Option<serde_json::Value>| {
            let mut item = legacy.clone();
            if let Some(login) = login {
                item["login"] = login;
            }
            parse(&json!({"format": 1, "disks": [item]}).to_string(), BASE)
                .unwrap()
                .remove(0)
        };
        for login in invalid {
            assert!(listed(login).login.is_none());
        }
        let mut console = complete.clone();
        console["password"] = json!("required");
        console["screen"] = json!("console");
        for (login, password, screen) in [
            (complete, LoginPassword::None, LoginScreen::Greeter),
            (console, LoginPassword::Required, LoginScreen::Console),
        ] {
            assert_eq!(
                listed(Some(login)).login,
                Some(DiskLogin {
                    user: "operator".into(),
                    password,
                    screen: Some(screen),
                })
            );
        }
    }

    #[test]
    fn cache_check_reports_unreadable_directory_and_missing_catalogue() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::new(root.path());
        assert!(cache.cached_index().is_err());
        std::fs::write(root.path().join("disks"), b"not a directory").unwrap();
        assert!(cache.cached_for_check().is_err());
    }

    #[test]
    fn bulk_chooser_loads_offline_with_or_without_a_saved_index() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::new(root.path());
        for refresh in [
            cache.chooser_index(false),
            cache.chooser_index_from_fetch(BASE, Err(ureq::Error::HostNotFound.into())),
        ] {
            let refresh = refresh.unwrap();
            assert!(refresh.disks.is_empty() && !refresh.fetched);
        }

        let base = manifest().unwrap().base_url;
        let sha256 = "a".repeat(64);
        let text = serde_json::json!({"format": 1, "disks": [{
            "name": "fixture.chd",
            "url": format!("{base}fixture.chd"),
            "sha256": sha256,
            "size": 1,
            "version": "fixture",
            "board": "",
            "machines": ["octane"],
        }]})
        .to_string();
        let recovered = cache.chooser_index_from_fetch(&base, Ok(text)).unwrap();
        assert!(recovered.fetched);
        assert_eq!(recovered.disks.len(), 1);

        let disconnected = cache
            .chooser_index_from_fetch(
                &base,
                Err(ureq::Error::Io(std::io::ErrorKind::ConnectionReset.into()).into()),
            )
            .unwrap();
        assert!(!disconnected.fetched);
        assert_eq!(disconnected.disks[0].name, recovered.disks[0].name);

        // A server error keeps the saved list, and is reported only without one.
        let server_error = || Err(ureq::Error::StatusCode(503).into());
        let saved = cache
            .chooser_index_from_fetch(&base, server_error())
            .unwrap();
        assert!(!saved.fetched);
        assert_eq!(saved.disks[0].name, recovered.disks[0].name);
        let empty = tempfile::tempdir().unwrap();
        let error = Cache::new(empty.path())
            .chooser_index_from_fetch(&base, server_error())
            .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<ureq::Error>(),
            Some(ureq::Error::StatusCode(503))
        ));
        std::fs::write(cache.root.join("index.json"), "invalid json").unwrap();
        let error = cache.chooser_index(false).unwrap_err();
        assert!(error.downcast_ref::<serde_json::Error>().is_some());
    }

    #[test]
    fn failed_fetch_reports_network_error_when_cache_is_missing() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::new(root.path());
        let error = cache
            .index_from_fetch(BASE, Err("network unavailable".into()))
            .unwrap_err();
        assert_eq!(error.to_string(), "network unavailable");
    }

    #[test]
    fn failed_fetch_uses_valid_cache_and_reports_invalid_cache() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::new(root.path());
        std::fs::create_dir_all(&cache.root).unwrap();
        let path = cache.root.join("index.json");
        std::fs::write(&path, r#"{"format":1,"disks":[]}"#).unwrap();
        let offline = cache
            .index_from_fetch(BASE, Err("network unavailable".into()))
            .unwrap();
        assert!(offline.disks.is_empty());
        assert!(!offline.fetched);
        let online = cache
            .index_from_fetch(BASE, Ok(r#"{"format":1,"disks":[]}"#.into()))
            .unwrap();
        assert!(online.fetched);
        std::fs::write(&path, "invalid json").unwrap();
        let error = cache
            .index_from_fetch(BASE, Err("network unavailable".into()))
            .unwrap_err();
        assert!(error
            .downcast_ref::<serde_json::Error>()
            .unwrap()
            .is_syntax());
    }

    #[test]
    fn cached_check_detects_corruption_and_honours_cancellation() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::new(root.path());
        let disk = disk(&crate::sha256_hex(b"abc"));
        let dir = cache.dir_of(&disk);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file_name(&disk)), b"abc").unwrap();
        assert!(cache.check(&disk, &mut |_, _| true).is_ok());
        assert!(matches!(
            cache.check(&disk, &mut |_, _| false),
            Err(DownloadError::Cancelled)
        ));
        std::fs::write(dir.join(file_name(&disk)), b"bad").unwrap();
        assert!(matches!(
            cache.check(&disk, &mut |_, _| true),
            Err(DownloadError::Failed(_))
        ));
        assert!(dir.join(file_name(&disk)).exists());
        std::fs::write(dir.join(file_name(&disk)), b"").unwrap();
        assert_eq!(cache.cached_for_check().unwrap().len(), 1);
        assert!(matches!(
            cache.check(&disk, &mut |_, _| true),
            Err(DownloadError::Failed(_))
        ));
    }

    #[test]
    fn explicit_caches_are_isolated_from_each_other() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let key = "a".repeat(64);
        let dir = first.path().join("disks").join(&key);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("disk.chd"), b"disk").unwrap();
        let a = Cache::new(first.path());
        let b = Cache::new(second.path());
        assert_eq!(a.cached().unwrap().len(), 1);
        assert!(b.cached().unwrap().is_empty());
        b.remove(&key).unwrap();
        assert!(dir.exists());
        a.remove(&key).unwrap();
        assert!(!dir.join("disk.chd").exists());
        assert!(a.cached().unwrap().is_empty());
    }

    #[test]
    fn the_index_keeps_only_disks_on_our_server_and_ignores_contents() {
        let good = "a".repeat(64);
        let foreign = entry("x/y.chd", &good).replace(BASE, "https://example.org/");
        let short = entry("x/z.chd", "abc");
        let text = format!(
            r#"{{"format":1,"disks":[{},{foreign},{short}]}}"#,
            entry("irix/a.chd", &good)
        );
        let disks = parse(&text, BASE).unwrap();
        assert_eq!(disks.len(), 1);
        assert_eq!(disks[0].name, "irix/a.chd");
        assert!(parse(r#"{"format":2,"disks":[]}"#, BASE).is_err());
        let text = format!(
            r#"{{"format":1,"disks":[{{"name":3}},{}]}}"#,
            entry("irix/a.chd", &good)
        );
        assert_eq!(parse(&text, BASE).unwrap().len(), 1);
        let text = format!(
            r#"{{"format":1,"disks":[{{"name":3}},{}]}}"#,
            entry("irix/a.chd", &good)
        );
        assert_eq!(parse(&text, BASE).unwrap().len(), 1);
    }

    #[test]
    fn the_index_reads_the_games_a_disk_adds_and_tolerates_their_absence() {
        let sha = "a".repeat(64);
        let with = |contents: &str| {
            let text = entry("irix/a.chd", &sha).replace(
                r#""contents":["anything"]"#,
                &format!(r#""contents":{contents}"#),
            );
            parse(&format!(r#"{{"format":1,"disks":[{text}]}}"#), BASE).unwrap()
        };
        let games = with(r#"{"based_on":"irix/b.chd","games":["SGI Quake","SGI Doom"]}"#);
        assert_eq!(games[0].games, ["SGI Quake", "SGI Doom"]);
        for contents in [
            r#"{"irix":"6.5.30"}"#,
            r#"["anything"]"#,
            r#"{"games":3}"#,
            r#"{"games":null}"#,
            "null",
        ] {
            let disks = with(contents);
            assert_eq!(disks.len(), 1, "{contents}");
            assert!(disks[0].games.is_empty(), "{contents}");
        }
        let text = entry("irix/a.chd", &sha).replace(r#","contents":["anything"]"#, "");
        let disks = parse(&format!(r#"{{"format":1,"disks":[{text}]}}"#), BASE).unwrap();
        assert!(disks[0].games.is_empty());
    }

    #[test]
    fn the_index_reads_optional_os_and_defaults_to_none() {
        let sha = "a".repeat(64);
        let without = entry("irix/a.chd", &sha);
        let with_linux = without.replace(
            r#""version":"6.5.22""#,
            r#""os":"Linux","version":"2026.1""#,
        );
        let disks = parse(
            &format!(r#"{{"format":1,"disks":[{without},{with_linux}]}}"#),
            BASE,
        )
        .unwrap();
        assert_eq!(disks.len(), 2);
        assert_eq!(disks[0].os, None);
        assert_eq!(disks[1].os.as_deref(), Some("Linux"));
    }

    fn disk(sha: &str) -> Disk {
        Disk {
            name: "irix/a.chd".into(),
            url: format!("{BASE}irix/a.chd"),
            sha256: sha.into(),
            size: 3,
            os: None,
            version: "6.5.22".into(),
            board: "ip30".into(),
            machines: vec!["octane".into()],
            games: Vec::new(),
            login: None,
        }
    }

    #[test]
    fn download_preflight_sees_the_remaining_bytes_after_partial_cleanup() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::new(root.path());
        let item = disk(&crate::sha256_hex(b"abc"));
        let folder = cache.dir_of(&item);
        std::fs::create_dir_all(&folder).unwrap();
        let part = folder.join(format!("{}.part", file_name(&item)));

        for (bytes, remaining) in [
            (b"a".as_slice(), 2),
            (b"abc".as_slice(), 0),
            (b"oversized".as_slice(), 3),
        ] {
            std::fs::write(&part, bytes).unwrap();
            assert_eq!(cache.bytes_left(&item), remaining);
            let result = cache.download_with_preflight(
                &item,
                |dir, needed| {
                    assert_eq!(dir, folder.as_path());
                    assert_eq!(needed, remaining);
                    assert_eq!(part.exists(), bytes.len() as u64 <= item.size);
                    Err(DownloadError::Cancelled)
                },
                &mut |_| panic!("preflight should stop before download"),
            );
            assert!(matches!(result, Err(DownloadError::Cancelled)));
        }
    }

    #[test]
    fn a_complete_cache_hit_skips_download_space_preflight() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::new(root.path());
        let bytes = b"abc";
        let item = disk(&crate::sha256_hex(bytes));
        let folder = cache.dir_of(&item);
        std::fs::create_dir_all(&folder).unwrap();
        let saved = folder.join(file_name(&item));
        let part = folder.join(format!("{}.part", file_name(&item)));
        std::fs::write(&saved, bytes).unwrap();
        std::fs::write(&part, b"abandoned partial").unwrap();

        let found = cache
            .download_with_preflight(
                &item,
                |_, _| panic!("a cached disk must not run download preflight"),
                &mut |_| panic!("a cached disk must not download"),
            )
            .unwrap();
        assert_eq!(found, saved);
        let found = cache
            .download(&item, &mut |_| panic!("a cached disk must not download"))
            .unwrap();
        assert_eq!(found, saved);
        assert!(part.is_file());
    }

    #[test]
    fn a_download_that_fails_its_check_is_deleted_and_a_good_one_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (part, dest) = (dir.path().join("a.part"), dir.path().join("a.chd"));
        let mut go = |_: Event| true;
        std::fs::write(&part, b"abc").unwrap();
        let bad = disk(&"0".repeat(64));
        assert!(matches!(
            finish(&bad, &part, &dest, &mut go),
            Err(DownloadError::Failed(_))
        ));
        assert!(!part.exists() && !dest.exists());
        std::fs::write(&part, b"abc").unwrap();
        let sha = crate::sha256_hex(b"abc");
        finish(&disk(&sha), &part, &dest, &mut go).unwrap();
        assert!(dest.exists() && !part.exists());
    }

    #[test]
    fn a_stalled_download_fails_with_a_retry_message_and_keeps_its_part() {
        // Says when the reader is back for a second read, so its first chunk is queued.
        struct Stall(bool, std::sync::mpsc::Sender<()>);
        impl Read for Stall {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if !self.0 {
                    self.0 = true;
                    buf[..3].copy_from_slice(b"abc");
                    return Ok(3);
                }
                let _ = self.1.send(());
                std::thread::sleep(std::time::Duration::from_secs(5));
                Ok(0)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.part");
        let mut file = std::fs::File::create(&path).unwrap();
        let (stalled, stalling) = std::sync::mpsc::channel();
        let rx = spawn_reader(Stall(false, stalled));
        stalling.recv().unwrap();
        let idle = std::time::Duration::from_millis(200);
        let r = stream(rx, &mut file, 0, 10, idle, &mut |_| true);
        let Err(DownloadError::Failed(text)) = r else {
            panic!("{r:?}")
        };
        assert!(text.contains("Try again"), "{text}");
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        // A cancel is heard well before the idle limit.
        let rx = spawn_reader(Stall(true, std::sync::mpsc::channel().0));
        let start = std::time::Instant::now();
        let long = std::time::Duration::from_secs(60);
        let r = stream(rx, &mut file, 0, 10, long, &mut |_| {
            start.elapsed() < std::time::Duration::from_millis(300)
        });
        assert!(matches!(r, Err(DownloadError::Cancelled)));
        assert!(start.elapsed() < std::time::Duration::from_secs(3));
    }

    #[test]
    fn a_body_that_ends_early_keeps_its_part_and_says_to_try_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = std::fs::File::create(dir.path().join("a.part")).unwrap();
        let rx = spawn_reader(std::io::Cursor::new(b"abc".to_vec()));
        let idle = std::time::Duration::from_secs(5);
        let r = stream(rx, &mut file, 0, 10, idle, &mut |_| true);
        let Err(DownloadError::Failed(text)) = r else {
            panic!("{r:?}")
        };
        assert!(
            text.contains("ended early") && text.contains("Try again"),
            "{text}"
        );
        assert_eq!(std::fs::read(dir.path().join("a.part")).unwrap(), b"abc");
    }

    #[test]
    fn a_dropped_connection_keeps_the_part_and_says_to_try_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = std::fs::File::create(dir.path().join("a.part")).unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(2);
        tx.send(Ok(b"abc".to_vec())).unwrap();
        tx.send(Err(std::io::ErrorKind::ConnectionAborted.into()))
            .unwrap();
        let idle = std::time::Duration::from_secs(5);
        let r = stream(rx, &mut file, 0, 10, idle, &mut |_| true);
        let Err(DownloadError::Failed(text)) = r else {
            panic!("{r:?}")
        };
        assert!(text.contains("carries on from where it stopped"), "{text}");
        assert_eq!(std::fs::read(dir.path().join("a.part")).unwrap(), b"abc");
    }

    #[test]
    fn a_disk_is_not_removed_while_it_is_downloaded_or_copied() {
        let root = tempfile::tempdir().unwrap();
        let key = "b".repeat(64);
        let dir = root.path().join(&key);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.chd"), b"abc").unwrap();
        std::fs::write(dir.join("a.chd.part"), b"ab").unwrap();
        let copying = lock_in(&dir, false).unwrap();
        #[cfg(unix)]
        let lock_before = std::fs::metadata(dir.join("lock")).unwrap();
        // A second copy may share it; a download or a removal may not.
        drop(lock_in(&dir, false).unwrap());
        assert!(lock_in(&dir, true).is_err());
        let refused = remove_in(root.path(), &key).unwrap_err().to_string();
        assert!(refused.contains("being downloaded"), "{refused}");
        assert!(dir.exists());
        drop(copying);
        remove_in(root.path(), &key).unwrap();
        assert!(!dir.join("a.chd").exists() && !dir.join("a.chd.part").exists());
        assert!(dir.join("lock").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let lock_after = std::fs::metadata(dir.join("lock")).unwrap();
            assert_eq!(lock_before.ino(), lock_after.ino());
        }
    }

    /// A child forked by another thread holds the lock's descriptor until it execs.
    #[cfg(unix)]
    #[test]
    fn a_disk_lock_is_released_while_a_forked_child_holds_its_descriptor() {
        use std::io::{Read, Write};
        use std::os::unix::process::CommandExt;
        let root = tempfile::tempdir().unwrap();
        let held = lock_in(root.path(), false).unwrap();
        let (mut forked, forked_tx) = std::io::pipe().unwrap();
        let (go_rx, mut go) = std::io::pipe().unwrap();
        let mut command = std::process::Command::new("true");
        // SAFETY: the hook only reads and writes pipes.
        unsafe {
            command.pre_exec(move || {
                (&forked_tx).write_all(b"x")?;
                (&go_rx).read_exact(&mut [0])
            });
        }
        let child = std::thread::spawn(move || command.status());
        forked.read_exact(&mut [0]).unwrap();
        drop(held);
        let download = lock_in(root.path(), true);
        go.write_all(b"x").unwrap();
        assert!(child.join().unwrap().unwrap().success());
        download.unwrap();
    }

    #[test]
    fn only_a_digest_names_a_cached_disk_to_remove() {
        assert!(remove("../..").is_err());
        assert!(remove("").is_err());
    }
}
