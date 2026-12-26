//! Same-user verification for Windows loopback TCP peers and listeners via
//! `GetExtendedTcpTable` and `EqualSid`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// TCP row state as reported by the OS table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TcpState {
    Listen,
    Established,
    Other(u32),
}

/// One row from the OS TCP connection table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcpRow {
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub state: TcpState,
    pub pid: u32,
}

/// Outcome of verifying a loopback peer or existing listener.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow { pid: u32 },
    DenyDifferentUser { pid: u32 },
    DenyUnchecked { pid: Option<u32>, reason: String },
}

/// Check whether the peer's `ESTABLISHED` row (`remote -> local`) belongs to
/// the current user; fails closed if missing, ambiguous, or unchecked.
pub fn decide_established_peer<F>(
    rows: &[TcpRow],
    local: SocketAddr,
    remote: SocketAddr,
    is_same_user: F,
) -> Verdict
where
    F: FnOnce(u32) -> Result<bool, String>,
{
    let mut matched_pid: Option<u32> = None;
    for row in rows {
        if row.state == TcpState::Established && row.local == remote && row.remote == local {
            match matched_pid {
                None => matched_pid = Some(row.pid),
                Some(prev) if prev == row.pid => {}
                Some(_) => {
                    return Verdict::DenyUnchecked {
                        pid: None,
                        reason: "multiple processes matched established TCP row".into(),
                    };
                }
            }
        }
    }
    let Some(pid) = matched_pid else {
        return Verdict::DenyUnchecked {
            pid: None,
            reason: "no matching established TCP row".into(),
        };
    };
    classify_pid(pid, is_same_user)
}

/// Check whether a `LISTEN` row on `endpoint` (exact or wildcard IP) belongs
/// to the current user; fails closed if missing, ambiguous, or unchecked.
pub fn decide_listener_owner<F>(rows: &[TcpRow], endpoint: SocketAddr, is_same_user: F) -> Verdict
where
    F: FnOnce(u32) -> Result<bool, String>,
{
    let wildcard = match endpoint.ip() {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    let mut matched_pid: Option<u32> = None;
    for row in rows {
        if row.state == TcpState::Listen
            && row.local.port() == endpoint.port()
            && (row.local.ip() == endpoint.ip() || row.local.ip() == wildcard)
        {
            match matched_pid {
                None => matched_pid = Some(row.pid),
                Some(prev) if prev == row.pid => {}
                Some(_) => {
                    return Verdict::DenyUnchecked {
                        pid: None,
                        reason: "multiple processes matched listening TCP row".into(),
                    };
                }
            }
        }
    }
    let Some(pid) = matched_pid else {
        return Verdict::DenyUnchecked {
            pid: None,
            reason: "no matching listening TCP row".into(),
        };
    };
    classify_pid(pid, is_same_user)
}

fn classify_pid<F>(pid: u32, is_same_user: F) -> Verdict
where
    F: FnOnce(u32) -> Result<bool, String>,
{
    match is_same_user(pid) {
        Ok(true) => Verdict::Allow { pid },
        Ok(false) => Verdict::DenyDifferentUser { pid },
        Err(reason) => Verdict::DenyUnchecked {
            pid: Some(pid),
            reason,
        },
    }
}

/// Verify the peer connected from `remote` to `local` belongs to this user
/// (Windows only; Unix uses 0700 sockets).
pub fn check_tcp_peer(local: SocketAddr, remote: SocketAddr) -> Verdict {
    #[cfg(windows)]
    {
        match win::tcp_rows(local.is_ipv6()) {
            Ok(rows) => decide_established_peer(&rows, local, remote, win::pid_is_same_user),
            Err(reason) => Verdict::DenyUnchecked { pid: None, reason },
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (local, remote);
        Verdict::Allow { pid: 0 }
    }
}

/// Verify that a listener already bound at `endpoint` belongs to the current
/// user (Windows only).
pub fn check_tcp_listener(endpoint: SocketAddr) -> Verdict {
    #[cfg(windows)]
    {
        match win::tcp_rows(endpoint.is_ipv6()) {
            Ok(rows) => decide_listener_owner(&rows, endpoint, win::pid_is_same_user),
            Err(reason) => Verdict::DenyUnchecked { pid: None, reason },
        }
    }
    #[cfg(not(windows))]
    {
        let _ = endpoint;
        Verdict::Allow { pid: 0 }
    }
}

#[cfg(windows)]
mod win {
    use super::{TcpRow, TcpState};
    use std::ffi::c_void;
    use std::io;
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 23;
    const TCP_TABLE_OWNER_PID_ALL: u32 = 5;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const MIB_TCP_STATE_LISTEN: u32 = 2;
    const MIB_TCP_STATE_ESTAB: u32 = 5;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER_CLASS: u32 = 1;

    type Handle = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MibTcpRowOwnerPid {
        state: u32,
        local_addr: u32,
        local_port: u32,
        remote_addr: u32,
        remote_port: u32,
        owning_pid: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MibTcp6RowOwnerPid {
        local_addr: [u8; 16],
        local_scope_id: u32,
        local_port: u32,
        remote_addr: [u8; 16],
        remote_scope_id: u32,
        remote_port: u32,
        state: u32,
        owning_pid: u32,
    }

    #[repr(C)]
    struct SidAndAttributes {
        sid: *mut c_void,
        attributes: u32,
    }

    #[repr(C)]
    struct TokenUser {
        user: SidAndAttributes,
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetExtendedTcpTable(
            table: *mut c_void,
            size: *mut u32,
            order: i32,
            af: u32,
            table_class: u32,
            reserved: u32,
        ) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(
            token: Handle,
            class: u32,
            info: *mut c_void,
            len: u32,
            return_len: *mut u32,
        ) -> i32;
        fn EqualSid(sid1: *mut c_void, sid2: *mut c_void) -> i32;
    }

    struct OwnedHandle(Handle);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an owned Win32 handle.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    fn map_state(raw: u32) -> TcpState {
        match raw {
            MIB_TCP_STATE_LISTEN => TcpState::Listen,
            MIB_TCP_STATE_ESTAB => TcpState::Established,
            other => TcpState::Other(other),
        }
    }

    pub(super) fn tcp_rows(ipv6: bool) -> Result<Vec<TcpRow>, String> {
        let af = if ipv6 { AF_INET6 } else { AF_INET };
        let mut size = 0u32;
        // SAFETY: size query with null table pointer.
        let r = unsafe {
            GetExtendedTcpTable(
                std::ptr::null_mut(),
                &mut size,
                0,
                af,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        if r != ERROR_INSUFFICIENT_BUFFER && r != ERROR_SUCCESS {
            return Err(format!("GetExtendedTcpTable size query failed: error {r}"));
        }
        let mut buf = vec![0u8; size.max(64) as usize];
        for _ in 0..4 {
            let mut len = buf.len() as u32;
            // SAFETY: `buf` has at least `len` writable bytes.
            let r = unsafe {
                GetExtendedTcpTable(
                    buf.as_mut_ptr().cast(),
                    &mut len,
                    0,
                    af,
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            };
            if r == ERROR_SUCCESS {
                let used = (len as usize).min(buf.len());
                return parse_table(&buf[..used], ipv6);
            }
            if r == ERROR_INSUFFICIENT_BUFFER {
                buf.resize((len as usize).saturating_add(4096), 0);
                continue;
            }
            return Err(format!("GetExtendedTcpTable failed: error {r}"));
        }
        Err("GetExtendedTcpTable kept growing".into())
    }

    fn parse_table(buf: &[u8], ipv6: bool) -> Result<Vec<TcpRow>, String> {
        if buf.len() < 4 {
            return Err("truncated TCP table header".into());
        }
        let count = u32::from_ne_bytes(buf[..4].try_into().unwrap()) as usize;
        let data = &buf[4..];
        let mut out = Vec::with_capacity(count);
        if !ipv6 {
            let step = std::mem::size_of::<MibTcpRowOwnerPid>();
            if data.len() < count.saturating_mul(step) {
                return Err("truncated IPv4 TCP table".into());
            }
            for i in 0..count {
                // SAFETY: bounds checked above; `read_unaligned` handles alignment.
                let row = unsafe {
                    (data.as_ptr().add(i * step) as *const MibTcpRowOwnerPid).read_unaligned()
                };
                let local = SocketAddr::V4(SocketAddrV4::new(
                    Ipv4Addr::from(row.local_addr.to_ne_bytes()),
                    u16::from_be(row.local_port as u16),
                ));
                let remote = SocketAddr::V4(SocketAddrV4::new(
                    Ipv4Addr::from(row.remote_addr.to_ne_bytes()),
                    u16::from_be(row.remote_port as u16),
                ));
                out.push(TcpRow {
                    local,
                    remote,
                    state: map_state(row.state),
                    pid: row.owning_pid,
                });
            }
        } else {
            let step = std::mem::size_of::<MibTcp6RowOwnerPid>();
            if data.len() < count.saturating_mul(step) {
                return Err("truncated IPv6 TCP table".into());
            }
            for i in 0..count {
                // SAFETY: bounds checked above; `read_unaligned` handles alignment.
                let row = unsafe {
                    (data.as_ptr().add(i * step) as *const MibTcp6RowOwnerPid).read_unaligned()
                };
                let local = SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::from(row.local_addr),
                    u16::from_be(row.local_port as u16),
                    0,
                    row.local_scope_id,
                ));
                let remote = SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::from(row.remote_addr),
                    u16::from_be(row.remote_port as u16),
                    0,
                    row.remote_scope_id,
                ));
                out.push(TcpRow {
                    local,
                    remote,
                    state: map_state(row.state),
                    pid: row.owning_pid,
                });
            }
        }
        Ok(out)
    }

    fn token_user_buf(process: Handle) -> Result<Vec<u64>, String> {
        let mut token: Handle = std::ptr::null_mut();
        // SAFETY: `token` receives an owned token handle on success.
        let ok = unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) };
        if ok == 0 || token.is_null() {
            return Err(format!(
                "OpenProcessToken failed: {}",
                io::Error::last_os_error()
            ));
        }
        let token = OwnedHandle(token);
        let mut need = 0u32;
        // SAFETY: size query with null output buffer.
        unsafe {
            GetTokenInformation(
                token.0,
                TOKEN_USER_CLASS,
                std::ptr::null_mut(),
                0,
                &mut need,
            );
        }
        if need == 0 {
            return Err(format!(
                "GetTokenInformation size query failed: {}",
                io::Error::last_os_error()
            ));
        }
        // Aligned to u64 so Win32 writes `TOKEN_USER`'s pointer field aligned.
        let mut buf = vec![0u64; (need as usize).div_ceil(std::mem::size_of::<u64>())];
        // SAFETY: `buf` has at least `need` writable bytes.
        let ok = unsafe {
            GetTokenInformation(
                token.0,
                TOKEN_USER_CLASS,
                buf.as_mut_ptr().cast(),
                need,
                &mut need,
            )
        };
        if ok == 0 {
            return Err(format!(
                "GetTokenInformation failed: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(buf)
    }

    pub(super) fn pid_is_same_user(pid: u32) -> Result<bool, String> {
        // SAFETY: `OpenProcess` returns a fresh handle or null on error.
        let proc = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if proc.is_null() {
            return Err(format!(
                "OpenProcess({pid}) failed: {}",
                io::Error::last_os_error()
            ));
        }
        let proc = OwnedHandle(proc);
        // SAFETY: `GetCurrentProcess` returns the pseudo-handle of this process.
        let mine = token_user_buf(unsafe { GetCurrentProcess() })?;
        let theirs = token_user_buf(proc.0)?;
        let min_words = std::mem::size_of::<TokenUser>().div_ceil(std::mem::size_of::<u64>());
        if mine.len() < min_words || theirs.len() < min_words {
            return Err("TOKEN_USER buffer too small".into());
        }
        // SAFETY: both buffers are aligned and start with a valid `TokenUser`.
        let equal = unsafe {
            let ua = &*(mine.as_ptr() as *const TokenUser);
            let ub = &*(theirs.as_ptr() as *const TokenUser);
            EqualSid(ua.user.sid, ub.user.sid) != 0
        };
        Ok(equal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, SocketAddrV4};

    fn v4(port: u16) -> SocketAddr {
        SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port))
    }

    #[test]
    fn established_peer_matches_exact_peer_four_tuple_and_fails_closed() {
        let local = v4(5000);
        let remote = v4(60001);
        let rows = vec![
            // Our own server-side row (must be ignored).
            TcpRow {
                local,
                remote,
                state: TcpState::Established,
                pid: 100,
            },
            // Listener row (must be ignored).
            TcpRow {
                local,
                remote: v4(0),
                state: TcpState::Listen,
                pid: 100,
            },
            // Peer's client-side row.
            TcpRow {
                local: remote,
                remote: local,
                state: TcpState::Established,
                pid: 200,
            },
        ];

        assert_eq!(
            decide_established_peer(&rows, local, remote, |pid| Ok(pid == 200)),
            Verdict::Allow { pid: 200 }
        );
        assert_eq!(
            decide_established_peer(&rows, local, remote, |_| Ok(false)),
            Verdict::DenyDifferentUser { pid: 200 }
        );
        assert!(matches!(
            decide_established_peer(&rows, local, remote, |_| Err("access denied".into())),
            Verdict::DenyUnchecked { pid: Some(200), .. }
        ));
        assert!(matches!(
            decide_established_peer(&rows, local, v4(60002), |_| Ok(true)),
            Verdict::DenyUnchecked { pid: None, .. }
        ));
    }

    #[test]
    fn established_peer_fails_closed_on_ambiguous_pids() {
        let local = v4(5000);
        let remote = v4(60001);
        let rows = vec![
            TcpRow {
                local: remote,
                remote: local,
                state: TcpState::Established,
                pid: 200,
            },
            TcpRow {
                local: remote,
                remote: local,
                state: TcpState::Established,
                pid: 201,
            },
        ];
        assert!(matches!(
            decide_established_peer(&rows, local, remote, |_| Ok(true)),
            Verdict::DenyUnchecked { pid: None, .. }
        ));
    }

    #[test]
    fn listener_owner_matches_exact_or_wildcard_and_fails_closed() {
        let endpoint = v4(5555);
        let rows = vec![
            TcpRow {
                local: v4(5556),
                remote: v4(0),
                state: TcpState::Listen,
                pid: 10,
            },
            TcpRow {
                local: SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 5555)),
                remote: v4(0),
                state: TcpState::Listen,
                pid: 300,
            },
        ];
        assert_eq!(
            decide_listener_owner(&rows, endpoint, |pid| Ok(pid == 300)),
            Verdict::Allow { pid: 300 }
        );
        assert_eq!(
            decide_listener_owner(&rows, endpoint, |_| Ok(false)),
            Verdict::DenyDifferentUser { pid: 300 }
        );
        assert!(matches!(
            decide_listener_owner(&rows, v4(9999), |_| Ok(true)),
            Verdict::DenyUnchecked { pid: None, .. }
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_live_loopback_peer_and_listener_verify_self_and_reject_system() {
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let local = listener.local_addr().unwrap();
        assert_eq!(
            check_tcp_listener(local),
            Verdict::Allow {
                pid: std::process::id()
            }
        );

        let _client = TcpStream::connect(local).unwrap();
        let (_server, peer) = listener.accept().unwrap();
        assert_eq!(
            check_tcp_peer(local, peer),
            Verdict::Allow {
                pid: std::process::id()
            }
        );

        assert_eq!(win::pid_is_same_user(std::process::id()), Ok(true));
        // PID 4 is the Windows System process; it must never be accepted as the current user.
        assert_ne!(win::pid_is_same_user(4), Ok(true));
    }
}
