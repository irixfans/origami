use origami_machine::{ready::DiskLogin, Drive};
use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use std::path::Path;

const RECORD: &str = "state/ready-login.json";
const MAX_RECORD_BYTES: u64 = 4096;

#[derive(Deserialize, Serialize)]
struct Record {
    version: u32,
    bus: u32,
    target: u32,
    backing: Backing,
    login: DiskLogin,
}

#[derive(Deserialize, PartialEq, Eq, Serialize)]
#[serde(tag = "platform", rename_all = "lowercase")]
enum Backing {
    Unix {
        device: u64,
        inode: u64,
        born: std::time::Duration,
    },
    Windows {
        volume: u64,
        file: [u8; 16],
        born: u64,
    },
}

impl Backing {
    fn read(path: &Path) -> Option<Self> {
        #[cfg(any(target_os = "android", all(target_os = "linux", target_env = "gnu")))]
        {
            linux_backing(path)
        }

        #[cfg(all(
            unix,
            not(any(target_os = "android", all(target_os = "linux", target_env = "gnu")))
        ))]
        {
            use std::os::unix::fs::MetadataExt;

            let meta = path.symlink_metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let born = meta
                .created()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?;
            Some(Self::Unix {
                device: meta.dev(),
                inode: meta.ino(),
                born,
            })
        }

        #[cfg(windows)]
        {
            use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
            use windows_sys::Win32::Storage::FileSystem::{
                FileIdInfo, GetFileInformationByHandleEx, FILE_ID_INFO,
            };
            let file = std::fs::File::open(path).ok()?;
            let meta = file.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let mut info = FILE_ID_INFO::default();
            // SAFETY: The file and fixed-size result buffer remain valid throughout the call.
            let result = unsafe {
                GetFileInformationByHandleEx(
                    file.as_raw_handle(),
                    FileIdInfo,
                    std::ptr::from_mut(&mut info).cast(),
                    std::mem::size_of::<FILE_ID_INFO>() as u32,
                )
            };
            let born = meta.creation_time();
            (result != 0 && born != 0 && info.FileId.Identifier != [0; 16]).then_some(
                Self::Windows {
                    volume: info.VolumeSerialNumber,
                    file: info.FileId.Identifier,
                    born,
                },
            )
        }

        #[cfg(not(any(unix, windows)))]
        {
            let _ = path;
            None
        }
    }
}

#[cfg(any(target_os = "android", all(target_os = "linux", target_env = "gnu")))]
fn linux_backing(path: &Path) -> Option<Backing> {
    use std::os::unix::ffi::OsStrExt;

    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let required = libc::STATX_TYPE | libc::STATX_INO | libc::STATX_BTIME;
    let mut info = std::mem::MaybeUninit::<libc::statx>::zeroed();
    // SAFETY: The path and stat buffer remain valid through the system call.
    let result = unsafe {
        libc::syscall(
            libc::SYS_statx,
            libc::AT_FDCWD,
            path.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
            libc::STATX_BASIC_STATS | libc::STATX_BTIME,
            info.as_mut_ptr(),
        )
    };
    if result != 0 {
        return None;
    }
    // SAFETY: The successful call wrote a statx record into the zeroed buffer.
    let info = unsafe { info.assume_init() };
    if info.stx_mask & required != required
        || u32::from(info.stx_mode) & libc::S_IFMT != libc::S_IFREG
        || info.stx_ino == 0
        || info.stx_btime.tv_nsec >= 1_000_000_000
    {
        return None;
    }
    let born = std::time::Duration::new(
        info.stx_btime.tv_sec.try_into().ok()?,
        info.stx_btime.tv_nsec,
    );
    let device = u64::from(info.stx_dev_major) << 32 | u64::from(info.stx_dev_minor);
    Some(Backing::Unix {
        device,
        inode: info.stx_ino,
        born,
    })
}

pub(super) fn record(
    dir: &Path,
    image: &Path,
    bus: u32,
    target: u32,
    login: &DiskLogin,
) -> io::Result<()> {
    let Some(backing) = Backing::read(image) else {
        return Ok(());
    };
    let record = Record {
        version: 1,
        bus,
        target,
        backing,
        login: login.clone(),
    };
    let destination = dir.join(RECORD);
    let mut file = tempfile::NamedTempFile::new_in(dir.join("state"))?;
    serde_json::to_writer(file.as_file_mut(), &record)?;
    file.as_file().sync_all()?;
    file.persist(destination)?;
    Ok(())
}

pub(super) fn read(dir: &Path, drive: &Drive, image: &Path) -> Option<DiskLogin> {
    let mut bytes = Vec::new();
    let path = dir.join(RECORD);
    if !std::fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    file.take(MAX_RECORD_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_RECORD_BYTES {
        return None;
    }
    let record: Record = serde_json::from_slice(&bytes).ok()?;
    (record.version == 1
        && (record.bus, record.target) == (drive.bus, drive.target)
        && record.backing == Backing::read(image)?)
    .then_some(record.login)
}
