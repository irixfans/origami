//! The sockets QEMU's stream netdevs connect to: loopback TCP everywhere,
//! and Unix sockets where the platform has them, which cost the kernel
//! less per frame (QEMU writes each frame with its own `sendmsg`).

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::time::Duration;

/// Where a listener is, as QEMU is told to connect to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    Tcp(SocketAddr),
    Unix(PathBuf),
}

/// Where to listen.
#[derive(Clone, Debug)]
pub enum Bind {
    Tcp(SocketAddr),
    /// A socket file to create. It is removed when the listener goes.
    Unix(PathBuf),
}

pub enum Listener {
    Tcp(TcpListener),
    #[cfg(unix)]
    Unix(UnixListener, PathBuf),
}

impl Listener {
    pub fn bind(bind: &Bind) -> io::Result<Listener> {
        match bind {
            Bind::Tcp(addr) => Ok(Listener::Tcp(TcpListener::bind(addr)?)),
            #[cfg(unix)]
            Bind::Unix(path) => Ok(Listener::Unix(UnixListener::bind(path)?, path.clone())),
            #[cfg(not(unix))]
            Bind::Unix(path) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("Unix sockets are not available here ({})", path.display()),
            )),
        }
    }

    pub fn endpoint(&self) -> io::Result<Endpoint> {
        match self {
            Listener::Tcp(l) => Ok(Endpoint::Tcp(l.local_addr()?)),
            #[cfg(unix)]
            Listener::Unix(_, path) => Ok(Endpoint::Unix(path.clone())),
        }
    }

    pub fn accept(&self, stop: &AtomicBool) -> io::Result<Conn> {
        match self {
            Listener::Tcp(l) => {
                let (s, peer_addr) = l.accept()?;
                if stop.load(Ordering::Relaxed) {
                    let _ = s.shutdown(Shutdown::Both);
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "listener stopping",
                    ));
                }
                #[cfg(windows)]
                {
                    let local_addr = s.local_addr()?;
                    match crate::peer::check_tcp_peer(local_addr, peer_addr) {
                        crate::peer::Verdict::Allow { .. } => {}
                        crate::peer::Verdict::DenyDifferentUser { pid } => {
                            eprintln!(
                                "origami-net: refused loopback peer {peer_addr} (pid {pid}): different user"
                            );
                            let _ = s.shutdown(Shutdown::Both);
                            return Err(io::Error::new(
                                io::ErrorKind::PermissionDenied,
                                format!("loopback peer {peer_addr} (pid {pid}) belongs to a different user"),
                            ));
                        }
                        crate::peer::Verdict::DenyUnchecked { pid, reason } => {
                            let pid_text = pid.map_or_else(|| "unknown".into(), |p| p.to_string());
                            eprintln!(
                                "origami-net: refused loopback peer {peer_addr} (pid {pid_text}): couldn't be checked ({reason})"
                            );
                            let _ = s.shutdown(Shutdown::Both);
                            return Err(io::Error::new(
                                io::ErrorKind::PermissionDenied,
                                format!("loopback peer {peer_addr} couldn't be checked: {reason}"),
                            ));
                        }
                    }
                }
                #[cfg(not(windows))]
                let _ = peer_addr;
                // Frames are sent as soon as they are whole.
                let _ = s.set_nodelay(true);
                Ok(Conn::Tcp(s))
            }
            #[cfg(unix)]
            Listener::Unix(l, _) => {
                let (s, _) = l.accept()?;
                if stop.load(Ordering::Relaxed) {
                    let _ = s.shutdown(Shutdown::Both);
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "listener stopping",
                    ));
                }
                Ok(Conn::Unix(s))
            }
        }
    }
}

impl Endpoint {
    /// Connects and drops at once, to wake a thread blocked in `accept`.
    pub fn poke(&self) {
        match self {
            Endpoint::Tcp(addr) => {
                let _ = TcpStream::connect(addr);
            }
            #[cfg(unix)]
            Endpoint::Unix(path) => {
                let _ = UnixStream::connect(path);
            }
            #[cfg(not(unix))]
            Endpoint::Unix(_) => {}
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Listener::Unix(_, path) = self {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub enum Conn {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(UnixStream),
}

impl Conn {
    pub fn try_clone(&self) -> io::Result<Conn> {
        match self {
            Conn::Tcp(s) => Ok(Conn::Tcp(s.try_clone()?)),
            #[cfg(unix)]
            Conn::Unix(s) => Ok(Conn::Unix(s.try_clone()?)),
        }
    }

    /// Waits up to `timeout` for a read that would not block (data, close
    /// or error). Windows readers poll because `shutdown` does not wake them.
    #[cfg(windows)]
    pub fn wait_readable(&self, timeout: Duration) -> io::Result<bool> {
        use std::os::windows::io::AsRawSocket;
        let Conn::Tcp(s) = self;
        let mut fd = winsock::PollFd {
            fd: s.as_raw_socket() as usize,
            events: winsock::POLLRDNORM,
            revents: 0,
        };
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        // SAFETY: `fd` is one valid WSAPOLLFD and the count says so.
        match unsafe { winsock::WSAPoll(&mut fd, 1, ms) } {
            0 => Ok(false),
            n if n > 0 => Ok(true),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Non-blocking check for whether the remote peer has already closed.
    #[cfg(unix)]
    pub fn peer_closed(&self) -> bool {
        use std::os::fd::AsRawFd;
        let fd = match self {
            Conn::Tcp(s) => s.as_raw_fd(),
            Conn::Unix(s) => s.as_raw_fd(),
        };
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: pfd points to one valid pollfd.
        if unsafe { libc::poll(&mut pfd, 1, 0) } <= 0 {
            return false;
        }
        if pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
            return true;
        }
        if pfd.revents & libc::POLLIN != 0 {
            let mut byte = 0u8;
            // SAFETY: valid 1-byte buffer for non-blocking peek.
            let n = unsafe {
                libc::recv(
                    fd,
                    (&mut byte as *mut u8).cast(),
                    1,
                    libc::MSG_PEEK | libc::MSG_DONTWAIT,
                )
            };
            return n == 0;
        }
        false
    }

    /// Non-blocking check for whether the remote peer has already closed.
    #[cfg(windows)]
    pub fn peer_closed(&self) -> bool {
        use std::os::windows::io::AsRawSocket;
        let Conn::Tcp(s) = self;
        let mut fd = winsock::PollFd {
            fd: s.as_raw_socket() as usize,
            events: winsock::POLLRDNORM,
            revents: 0,
        };
        // SAFETY: `fd` is one valid WSAPOLLFD and the count says so.
        let r = unsafe { winsock::WSAPoll(&mut fd, 1, 0) };
        r > 0 && (fd.revents & (winsock::POLLHUP | winsock::POLLERR | winsock::POLLNVAL) != 0)
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        let done = match self {
            Conn::Tcp(s) => s.shutdown(how),
            #[cfg(unix)]
            Conn::Unix(s) => s.shutdown(how),
        };
        #[cfg(windows)]
        self.cancel_io();
        done
    }

    /// Windows' `shutdown` leaves a blocked send waiting for the peer to read.
    #[cfg(windows)]
    fn cancel_io(&self) {
        use std::os::windows::io::AsRawSocket;
        let Conn::Tcp(s) = self;
        // SAFETY: the socket is open, and a null overlapped means all its I/O.
        unsafe { winsock::CancelIoEx(s.as_raw_socket() as usize, std::ptr::null_mut()) };
    }
}

/// WSAPoll, which std does not wrap; std already links ws2_32.
#[cfg(windows)]
mod winsock {
    pub const POLLERR: i16 = 0x0001;
    pub const POLLHUP: i16 = 0x0002;
    pub const POLLNVAL: i16 = 0x0004;
    pub const POLLRDNORM: i16 = 0x0100;

    #[repr(C)]
    pub struct PollFd {
        pub fd: usize,
        pub events: i16,
        pub revents: i16,
    }

    #[link(name = "ws2_32")]
    extern "system" {
        pub fn WSAPoll(fds: *mut PollFd, count: u32, timeout_ms: i32) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn CancelIoEx(file: usize, overlapped: *mut std::ffi::c_void) -> i32;
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Conn::Tcp(s) => s.read(buf),
            #[cfg(unix)]
            Conn::Unix(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Conn::Tcp(s) => s.write(buf),
            #[cfg(unix)]
            Conn::Unix(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A directory for the switch's Unix sockets, private to this user. None
/// where there are no Unix sockets or no short enough path for one
/// (`sun_path` holds about 100 bytes).
#[cfg(unix)]
pub fn socket_dir() -> Option<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("origami-sw-{}-{}", std::process::id(), next_id()));
    if dir.as_os_str().len() > 80 {
        return None;
    }
    std::fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
    Some(dir)
}

#[cfg(not(unix))]
pub fn socket_dir() -> Option<PathBuf> {
    None
}

#[cfg(unix)]
fn next_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

/// Removes a directory made by [`socket_dir`], and anything left in it.
pub fn remove_dir(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}
