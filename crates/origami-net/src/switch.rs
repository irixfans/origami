//! The switch: two listening sockets for QEMU's stream netdevs and the
//! rule that moves frames between them and the stack.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
#[cfg(windows)]
use std::time::Duration;

use origami_nfs::Server;

use crate::frame::{frames, push_frame, route, Framer, Route};
use crate::hub::{mac_at, Hub, Joined};
use crate::pcap::{Capture, Subscription};
use crate::stack::{Stack, StackConfig};
use crate::transport::{self, Bind, Conn, Endpoint, Listener};

/// Configures [`Switch::start`].
#[derive(Clone, Debug)]
pub struct SwitchConfig {
    pub stack: StackConfig,
    /// Where QEMU's guest NIC (A) connects. Port 0 takes any free port.
    pub guest: SocketAddr,
    /// Where QEMU's hub port on the machine's network (B) connects.
    pub network: SocketAddr,
    /// Listen on Unix sockets made in this directory instead of on
    /// loopback ports, for any side whose address is left at port 0. The
    /// switch removes the directory when it stops.
    pub socket_dir: Option<PathBuf>,
    /// Listen for the guest on a Unix socket made at this path.
    pub guest_path: Option<PathBuf>,
    /// Carry several guests at once. Otherwise each new guest connection
    /// replaces the last.
    pub shared: bool,
    /// Optional path to write classic libpcap captures of forwarded frames.
    pub pcap_file: Option<PathBuf>,
}

impl SwitchConfig {
    pub fn new(stack: StackConfig) -> SwitchConfig {
        let any = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        SwitchConfig {
            stack,
            guest: any,
            network: any,
            socket_dir: None,
            guest_path: None,
            shared: false,
            pcap_file: None,
        }
    }

    fn bind(&self, addr: SocketAddr, name: &str) -> Bind {
        match &self.socket_dir {
            Some(dir) if addr.port() == 0 => Bind::Unix(dir.join(name)),
            _ => Bind::Tcp(addr),
        }
    }
}

/// One QEMU connection, replaced when QEMU reconnects.
#[derive(Default)]
struct Slot(Mutex<SlotState>);

#[derive(Default)]
struct SlotState {
    connection: Option<SlotConnection>,
    /// Set by `close`: a connection accepted just before the switch stopped
    /// must not be installed after it, or nothing would wake its reader.
    closed: bool,
    #[cfg(test)]
    waiter_count: usize,
}

struct SlotConnection {
    id: u64,
    writer: Arc<Mutex<Conn>>,
    shutdown: Conn,
    proven: bool,
}

enum Accepted {
    Immediate(u64),
    Waiting {
        wid: u64,
        evicted: Arc<AtomicBool>,
        assigned_id: Arc<AtomicU64>,
    },
    Rejected,
}

impl Slot {
    /// Install `conn` immediately if the slot is empty or its holder closed;
    /// otherwise queue it in `waiting` until it sends a valid frame or the holder exits.
    fn accept(&self, conn: Conn, current: &AtomicU64, waiting: &Mutex<Waiting>) -> Accepted {
        let mut slot = self.0.lock().unwrap();
        if slot.closed {
            let _ = conn.shutdown(Shutdown::Both);
            return Accepted::Rejected;
        }
        let open = slot
            .connection
            .as_ref()
            .is_none_or(|c| c.shutdown.peer_closed());
        if open {
            let Ok(shutdown) = conn.try_clone() else {
                let _ = conn.shutdown(Shutdown::Both);
                return Accepted::Rejected;
            };
            let id = current.fetch_add(1, Ordering::SeqCst) + 1;
            let connection = SlotConnection {
                id,
                writer: Arc::new(Mutex::new(conn)),
                shutdown,
                proven: false,
            };
            if let Some(old) = slot.connection.replace(connection) {
                let _ = old.shutdown.shutdown(Shutdown::Both);
            }
            return Accepted::Immediate(id);
        }
        let mut waiters = waiting.lock().unwrap();
        let (wid, evicted, assigned_id) = waiters.push(conn);
        #[cfg(test)]
        {
            slot.waiter_count = waiters.conns.len();
        }
        Accepted::Waiting {
            wid,
            evicted,
            assigned_id,
        }
    }

    /// Mark holder `id` proven and close any pending waiters.
    fn mark_proven(&self, id: u64, waiting: &Mutex<Waiting>) -> bool {
        let mut slot = self.0.lock().unwrap();
        let Some(conn) = slot.connection.as_mut() else {
            return false;
        };
        if conn.id != id {
            return false;
        }
        if !conn.proven {
            conn.proven = true;
            waiting.lock().unwrap().close_all();
            #[cfg(test)]
            {
                slot.waiter_count = 0;
            }
        }
        true
    }

    /// Promote waiter `wid` as the proven holder unless a live proven holder
    /// already owns the slot; closes remaining waiters on promotion.
    fn promote_waiter(
        &self,
        wid: u64,
        assigned_id: &AtomicU64,
        current: &AtomicU64,
        waiting: &Mutex<Waiting>,
    ) -> Option<u64> {
        let mut slot = self.0.lock().unwrap();
        let mut waiters = waiting.lock().unwrap();
        let already = assigned_id.load(Ordering::SeqCst);
        if already != 0 {
            if slot.closed {
                return None;
            }
            let conn = slot.connection.as_mut()?;
            if conn.id != already {
                return None;
            }
            if !conn.proven {
                conn.proven = true;
                waiters.close_all();
            }
            return Some(already);
        }
        let conn = waiters.remove(wid)?;
        if slot.closed
            || slot
                .connection
                .as_ref()
                .is_some_and(|c| c.proven && !c.shutdown.peer_closed())
        {
            let _ = conn.shutdown(Shutdown::Both);
            return None;
        }
        let Ok(shutdown) = conn.try_clone() else {
            let _ = conn.shutdown(Shutdown::Both);
            return None;
        };
        let id = current.fetch_add(1, Ordering::SeqCst) + 1;
        let connection = SlotConnection {
            id,
            writer: Arc::new(Mutex::new(conn)),
            shutdown,
            proven: true,
        };
        if let Some(old) = slot.connection.replace(connection) {
            let _ = old.shutdown.shutdown(Shutdown::Both);
        }
        waiters.close_all();
        Some(id)
    }

    fn transfer_oldest_waiter_locked(
        slot: &mut SlotState,
        waiters: &mut Waiting,
        current: &AtomicU64,
    ) {
        if slot.closed || slot.connection.is_some() {
            return;
        }
        while let Some(w) = waiters.pop_front() {
            if w.conn.peer_closed() {
                w.evicted.store(true, Ordering::SeqCst);
                let _ = w.conn.shutdown(Shutdown::Both);
                continue;
            }
            let Ok(shutdown) = w.conn.try_clone() else {
                w.evicted.store(true, Ordering::SeqCst);
                let _ = w.conn.shutdown(Shutdown::Both);
                continue;
            };
            let new_id = current.fetch_add(1, Ordering::SeqCst) + 1;
            w.assigned_id.store(new_id, Ordering::SeqCst);
            slot.connection = Some(SlotConnection {
                id: new_id,
                writer: Arc::new(Mutex::new(w.conn)),
                shutdown,
                proven: false,
            });
            break;
        }
    }

    /// Clears the slot when the reader for `id` exits and transfers the oldest
    /// live waiter into the empty slot as an unproven holder.
    fn clear_if(&self, id: u64, current: &AtomicU64, waiting: &Mutex<Waiting>) {
        let mut slot = self.0.lock().unwrap();
        let mut waiters = waiting.lock().unwrap();
        if slot.connection.as_ref().is_some_and(|c| c.id == id) {
            if let Some(old) = slot.connection.take() {
                let _ = old.shutdown.shutdown(Shutdown::Both);
            }
        }
        #[cfg(test)]
        {
            slot.waiter_count = waiters.conns.len();
        }
        Self::transfer_oldest_waiter_locked(&mut slot, &mut waiters, current);
        #[cfg(test)]
        {
            slot.waiter_count = waiters.conns.len();
        }
    }

    /// Cleans up a waiter that exited before proving itself, clearing its slot
    /// and handing off to the next live waiter if it had already been promoted.
    fn drop_waiter(
        &self,
        wid: u64,
        assigned_id: &AtomicU64,
        current: &AtomicU64,
        waiting: &Mutex<Waiting>,
    ) {
        let mut slot = self.0.lock().unwrap();
        let mut waiters = waiting.lock().unwrap();
        let already = assigned_id.load(Ordering::SeqCst);
        if already != 0 {
            if slot.connection.as_ref().is_some_and(|c| c.id == already) {
                if let Some(old) = slot.connection.take() {
                    let _ = old.shutdown.shutdown(Shutdown::Both);
                }
            }
            Self::transfer_oldest_waiter_locked(&mut slot, &mut waiters, current);
        } else if let Some(conn) = waiters.remove(wid) {
            let _ = conn.shutdown(Shutdown::Both);
        }
        #[cfg(test)]
        {
            slot.waiter_count = waiters.conns.len();
        }
    }

    /// Sends frames already carrying their lengths, in one write.
    fn send_framed(&self, framed: &[u8]) {
        if framed.is_empty() {
            return;
        }
        let writer = self
            .0
            .lock()
            .unwrap()
            .connection
            .as_ref()
            .map(|c| c.writer.clone());
        if let Some(writer) = writer {
            let failed = writer.lock().unwrap().write_all(framed).is_err();
            if failed {
                let mut slot = self.0.lock().unwrap();
                if slot
                    .connection
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(&current.writer, &writer))
                {
                    if let Some(old) = slot.connection.take() {
                        let _ = old.shutdown.shutdown(Shutdown::Both);
                    }
                }
            }
        }
    }

    #[cfg(all(test, unix))]
    fn replace(&self, id: u64, s: Conn) {
        let Ok(shutdown) = s.try_clone() else {
            let _ = s.shutdown(Shutdown::Both);
            return;
        };
        let connection = SlotConnection {
            id,
            writer: Arc::new(Mutex::new(s)),
            shutdown,
            proven: false,
        };
        let mut slot = self.0.lock().unwrap();
        if slot.closed {
            let _ = connection.shutdown.shutdown(Shutdown::Both);
            return;
        }
        if let Some(old) = slot.connection.replace(connection) {
            let _ = old.shutdown.shutdown(Shutdown::Both);
        }
    }

    #[cfg(test)]
    fn is_connected(&self) -> bool {
        self.0.lock().unwrap().connection.is_some()
    }

    #[cfg(test)]
    fn waiter_count(&self) -> usize {
        self.0.lock().unwrap().waiter_count
    }

    /// Drops the connection and refuses any later one.
    fn close(&self) {
        let mut slot = self.0.lock().unwrap();
        slot.closed = true;
        if let Some(connection) = slot.connection.take() {
            let _ = connection.shutdown.shutdown(Shutdown::Both);
        }
    }
}

struct Shared {
    stack: Mutex<Option<Stack>>,
    guest: Slot,
    /// Holds the guests instead of `guest` on a shared network.
    hub: Option<Hub>,
    network: Slot,
    cfg: StackConfig,
    /// The stack's address and its aliases.
    ips: Vec<Ipv4Addr>,
    capture: Capture,
}

/// Cloneable handle for subscribing to live pcap frames from a [`Switch`].
#[derive(Clone)]
pub struct PcapHandle(Arc<Shared>);

impl PcapHandle {
    pub fn subscribe(&self) -> Subscription {
        self.0.capture.subscribe()
    }
}

/// A running switch and stack. Dropping it stops both.
pub struct Switch {
    shared: Arc<Shared>,
    guest_endpoint: Endpoint,
    network_endpoint: Endpoint,
    socket_dir: Option<PathBuf>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Switch {
    pub fn start(cfg: SwitchConfig, server: Option<Arc<Server>>) -> io::Result<Switch> {
        let guest_l = Listener::bind(&match &cfg.guest_path {
            Some(path) => Bind::Unix(path.clone()),
            None => cfg.bind(cfg.guest, "guest.sock"),
        })?;
        let network_l = Listener::bind(&cfg.bind(cfg.network, "net.sock"))?;
        let guest_endpoint = guest_l.endpoint()?;
        let network_endpoint = network_l.endpoint()?;
        let capture = Capture::new();
        if let Some(path) = cfg.pcap_file.as_deref() {
            capture.set_file(Some(path))?;
        }
        let shared = Arc::new(Shared {
            stack: Mutex::new(None),
            guest: Slot::default(),
            hub: cfg.shared.then(Hub::default),
            network: Slot::default(),
            cfg: cfg.stack.clone(),
            ips: std::iter::once(cfg.stack.ip)
                .chain(cfg.stack.aliases.iter().copied())
                .collect(),
            capture,
        });
        let out = shared.clone();
        let stack = Stack::start(cfg.stack, server, move |f| {
            out.capture.capture_frame(&f);
            if let Some(hub) = &out.hub {
                return hub.forward(None, &f);
            }
            let mut framed = Vec::with_capacity(4 + f.len());
            push_frame(&mut framed, &f);
            out.guest.send_framed(&framed)
        });
        *shared.stack.lock().unwrap() = Some(stack);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let threads = vec![
            spawn_accept(shared.clone(), guest_l, true, stop.clone()),
            spawn_accept(shared.clone(), network_l, false, stop.clone()),
        ];
        Ok(Switch {
            shared,
            guest_endpoint,
            network_endpoint,
            socket_dir: cfg.socket_dir,
            stop,
            threads,
        })
    }

    /// Where the guest NIC's stream netdev connects, for a switch
    /// listening on loopback TCP.
    ///
    /// # Panics
    ///
    /// If the switch listens on a Unix socket; see
    /// [`Switch::guest_endpoint`].
    pub fn guest_addr(&self) -> SocketAddr {
        match &self.guest_endpoint {
            Endpoint::Tcp(a) => *a,
            Endpoint::Unix(_) => panic!("the guest side listens on a Unix socket"),
        }
    }

    /// Where the machine's network joins, for a switch listening on
    /// loopback TCP.
    ///
    /// # Panics
    ///
    /// If the switch listens on a Unix socket; see
    /// [`Switch::network_endpoint`].
    pub fn network_addr(&self) -> SocketAddr {
        match &self.network_endpoint {
            Endpoint::Tcp(a) => *a,
            Endpoint::Unix(_) => panic!("the network side listens on a Unix socket"),
        }
    }

    /// Where the guest NIC's stream netdev connects.
    pub fn guest_endpoint(&self) -> &Endpoint {
        &self.guest_endpoint
    }

    /// Where the machine's network joins.
    pub fn network_endpoint(&self) -> &Endpoint {
        &self.network_endpoint
    }

    /// Enables classic libpcap capture to `path`, or flushes and closes it.
    pub fn set_pcap_file(&self, path: Option<&Path>) -> io::Result<()> {
        self.shared.capture.set_file(path)
    }

    /// Subscribes to a live classic libpcap byte stream of forwarded frames.
    pub fn subscribe_pcap(&self) -> Subscription {
        self.shared.capture.subscribe()
    }

    /// Returns a cloneable handle for subscribing to live pcap frames.
    pub fn pcap_handle(&self) -> PcapHandle {
        PcapHandle(self.shared.clone())
    }

    pub fn stop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.shared.guest.close();
        if let Some(hub) = &self.shared.hub {
            hub.close();
        }
        self.shared.network.close();
        // Wake the accept loops.
        self.guest_endpoint.poke();
        self.network_endpoint.poke();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        self.shared.stack.lock().unwrap().take();
        self.shared.capture.close();
        if let Some(dir) = self.socket_dir.take() {
            transport::remove_dir(&dir);
        }
    }
}

impl Drop for Switch {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How often an idle reader looks at whether it should stop.
#[cfg(windows)]
const READ_POLL: Duration = Duration::from_millis(250);

/// Waits until a read would not block, or false once the reader should stop.
/// Windows' `shutdown` does not wake a read, and a receive timeout can lose data.
#[cfg(windows)]
fn wait_for_data(
    conn: &Conn,
    stop: &std::sync::atomic::AtomicBool,
    current: &AtomicU64,
    id: u64,
) -> bool {
    loop {
        match conn.wait_readable(READ_POLL) {
            Ok(true) => return true,
            Ok(false) => {
                if stop.load(Ordering::Relaxed) || current.load(Ordering::SeqCst) != id {
                    return false;
                }
            }
            Err(_) => return false,
        }
    }
}

/// Elsewhere `shutdown` wakes a blocked read, so reads just block.
#[cfg(not(windows))]
fn wait_for_data(
    _conn: &Conn,
    _stop: &std::sync::atomic::AtomicBool,
    _current: &AtomicU64,
    _id: u64,
) -> bool {
    true
}

/// Unproven connections waiting to displace a live slot.
const MAX_UNPROVEN: usize = 8;
const MIN_ETHERNET_FRAME: usize = 14;

struct Waiter {
    wid: u64,
    conn: Conn,
    evicted: Arc<AtomicBool>,
    assigned_id: Arc<AtomicU64>,
}

/// Bounded FIFO of unproven waiting connections; evicts the oldest waiter, never the holder.
#[derive(Default)]
struct Waiting {
    next_id: u64,
    conns: VecDeque<Waiter>,
}

impl Waiting {
    fn push(&mut self, conn: Conn) -> (u64, Arc<AtomicBool>, Arc<AtomicU64>) {
        self.next_id += 1;
        let wid = self.next_id;
        let evicted = Arc::new(AtomicBool::new(false));
        let assigned_id = Arc::new(AtomicU64::new(0));
        self.conns.push_back(Waiter {
            wid,
            conn,
            evicted: evicted.clone(),
            assigned_id: assigned_id.clone(),
        });
        while self.conns.len() > MAX_UNPROVEN {
            if let Some(old) = self.conns.pop_front() {
                old.evicted.store(true, Ordering::SeqCst);
                let _ = old.conn.shutdown(Shutdown::Both);
            }
        }
        (wid, evicted, assigned_id)
    }

    fn pop_front(&mut self) -> Option<Waiter> {
        self.conns.pop_front()
    }

    fn remove(&mut self, id: u64) -> Option<Conn> {
        let pos = self.conns.iter().position(|w| w.wid == id)?;
        self.conns.remove(pos).map(|w| w.conn)
    }

    fn close_all(&mut self) {
        for w in self.conns.drain(..) {
            w.evicted.store(true, Ordering::SeqCst);
            let _ = w.conn.shutdown(Shutdown::Both);
        }
    }
}

#[cfg(windows)]
fn wait_for_waiter_data(
    conn: &Conn,
    stop: &AtomicBool,
    evicted: &AtomicBool,
    current: &AtomicU64,
    assigned_id: &AtomicU64,
) -> bool {
    loop {
        if stop.load(Ordering::Relaxed) || evicted.load(Ordering::SeqCst) {
            return false;
        }
        let assigned = assigned_id.load(Ordering::SeqCst);
        if assigned != 0 && current.load(Ordering::SeqCst) != assigned {
            return false;
        }
        match conn.wait_readable(READ_POLL) {
            Ok(true) => return true,
            Ok(false) => continue,
            Err(_) => return false,
        }
    }
}

#[cfg(not(windows))]
fn wait_for_waiter_data(
    _conn: &Conn,
    stop: &AtomicBool,
    evicted: &AtomicBool,
    current: &AtomicU64,
    assigned_id: &AtomicU64,
) -> bool {
    let assigned = assigned_id.load(Ordering::SeqCst);
    !stop.load(Ordering::Relaxed)
        && !evicted.load(Ordering::SeqCst)
        && (assigned == 0 || current.load(Ordering::SeqCst) == assigned)
}

/// Wait for a valid framed Ethernet packet (14..=65536 bytes) with no short
/// deadline so strays cannot displace a slot and slow-booting guests survive.
fn await_valid_frame(
    read_half: &mut Conn,
    framer: &mut Framer,
    stop: &AtomicBool,
    evicted: &AtomicBool,
    current: &AtomicU64,
    assigned_id: &AtomicU64,
) -> Option<usize> {
    while wait_for_waiter_data(read_half, stop, evicted, current, assigned_id) {
        match framer.fill(read_half) {
            Ok(0) => return None,
            Ok(_) => {}
            Err(_) => return None,
        }
        if stop.load(Ordering::Relaxed) || evicted.load(Ordering::SeqCst) {
            return None;
        }
        let assigned = assigned_id.load(Ordering::SeqCst);
        if assigned != 0 && current.load(Ordering::SeqCst) != assigned {
            return None;
        }
        let whole = framer.whole().ok()?;
        if !whole.is_empty() {
            if frames(whole).all(|f| f.len() >= MIN_ETHERNET_FRAME) {
                return Some(whole.len());
            }
            return None;
        }
    }
    None
}

fn dispatch_frames(shared: &Shared, guest: bool, id: u64, whole: &[u8], out: &mut Vec<u8>) {
    if guest {
        from_guest(shared, id, whole, out);
    } else {
        for frame in frames(whole) {
            shared.capture.capture_frame(frame);
        }
        match &shared.hub {
            Some(hub) => frames(whole).for_each(|f| hub.forward(None, f)),
            None => shared.guest.send_framed(whole),
        }
    }
}

fn spawn_accept(
    shared: Arc<Shared>,
    listener: Listener,
    guest: bool,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        // A superseded reader may be blocked writing to a stalled peer, so
        // join readers when the switch stops, not before the next connection.
        let mut readers: Vec<JoinHandle<()>> = Vec::new();
        let current = Arc::new(AtomicU64::new(0));
        let waiting = Arc::new(Mutex::new(Waiting::default()));
        loop {
            let conn = listener.accept(&stop);
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let Ok(conn) = conn else { continue };
            let Ok(mut read_half) = conn.try_clone() else {
                continue;
            };
            let slot = if guest {
                &shared.guest
            } else {
                &shared.network
            };
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            readers.retain(|r| !r.is_finished());
            let hub = shared.hub.as_ref().filter(|_| guest);
            if let Some(hub) = hub {
                let Some(Joined { id, live, writer }) = hub.join(conn) else {
                    continue;
                };
                readers.push(writer);
                let shared = shared.clone();
                let stop = stop.clone();
                readers.push(thread::spawn(move || {
                    let mut framer = Framer::new();
                    let mut out = Vec::new();
                    while wait_for_data(&read_half, &stop, &live, id) {
                        let Ok(n) = framer.fill(&mut read_half) else {
                            break;
                        };
                        if n == 0 {
                            break;
                        }
                        let Ok(whole) = framer.whole() else { break };
                        if live.load(Ordering::SeqCst) != id {
                            break;
                        }
                        dispatch_frames(&shared, true, id, whole, &mut out);
                        let len = whole.len();
                        framer.consume(len);
                    }
                    if let Some(hub) = shared.hub.as_ref() {
                        hub.leave(id);
                    }
                }));
                continue;
            }

            let (mut id, pending) = match slot.accept(conn, &current, &waiting) {
                Accepted::Immediate(id) => (id, None),
                Accepted::Waiting {
                    wid,
                    evicted,
                    assigned_id,
                } => (0, Some((wid, evicted, assigned_id))),
                Accepted::Rejected => continue,
            };
            let current = current.clone();
            let waiting = waiting.clone();
            let shared = shared.clone();
            let stop = stop.clone();
            readers.push(thread::spawn(move || {
                let mut framer = Framer::new();
                let mut out = Vec::new();
                let slot = if guest {
                    &shared.guest
                } else {
                    &shared.network
                };
                let mut proven = false;
                if let Some((wid, evicted, assigned_id)) = pending {
                    let first_len = await_valid_frame(
                        &mut read_half,
                        &mut framer,
                        &stop,
                        &evicted,
                        &current,
                        &assigned_id,
                    );
                    let Some(first_len) = first_len else {
                        slot.drop_waiter(wid, &assigned_id, &current, &waiting);
                        return;
                    };
                    let Some(new_id) = slot.promote_waiter(wid, &assigned_id, &current, &waiting)
                    else {
                        return;
                    };
                    id = new_id;
                    proven = true;
                    if let Ok(whole) = framer.whole() {
                        dispatch_frames(&shared, guest, id, whole, &mut out);
                    }
                    framer.consume(first_len);
                }
                // Each read takes whatever QEMU has sent, many frames
                // during a transfer, and goes on with one write.
                while wait_for_data(&read_half, &stop, &current, id) {
                    let Ok(n) = framer.fill(&mut read_half) else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    let Ok(whole) = framer.whole() else { break };
                    if current.load(Ordering::SeqCst) != id {
                        break;
                    }
                    if !proven
                        && !whole.is_empty()
                        && frames(whole).all(|f| f.len() >= MIN_ETHERNET_FRAME)
                    {
                        if !slot.mark_proven(id, &waiting) {
                            break;
                        }
                        proven = true;
                    }
                    dispatch_frames(&shared, guest, id, whole, &mut out);
                    let len = whole.len();
                    framer.consume(len);
                }
                slot.clear_if(id, &current, &waiting);
            }));
        }
        waiting.lock().unwrap().close_all();
        for reader in readers {
            let _ = reader.join();
        }
    })
}

/// Sends on what the guest wrote: `whole` is whole frames with their
/// lengths, `out` a buffer to reuse. A frame for the network is copied once,
/// into the buffer; only one for the stack is allocated.
fn from_guest(shared: &Shared, id: u64, whole: &[u8], out: &mut Vec<u8>) {
    out.clear();
    let mut to_stack = Vec::new();
    for frame in frames(whole) {
        shared.capture.capture_frame(frame);
        let r = route(frame, shared.cfg.mac, &shared.ips);
        if let Some(hub) = shared.hub.as_ref().filter(|_| frame.len() >= 14) {
            hub.learn(id, mac_at(frame, 6));
            if matches!(r, Route::Network | Route::Both) {
                hub.forward(Some(id), frame);
            }
        }
        if matches!(r, Route::Network | Route::Both) {
            push_frame(out, frame);
        }
        if matches!(r, Route::Stack | Route::Both) {
            to_stack.push(frame.to_vec());
        }
    }
    // The stack first: a network peer that has stopped reading blocks the
    // write below, and must not keep the stack from answering the guest.
    if !to_stack.is_empty() {
        if let Some(s) = shared.stack.lock().unwrap().as_ref() {
            for frame in to_stack {
                s.receive(frame);
            }
        }
    }
    shared.network.send_framed(out);
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn switch_stops_with_stalled_peer_and_reconnecting_guest() {
        let root = tempfile::tempdir().unwrap();
        let sockets = root.path().join("switch");
        std::fs::create_dir(&sockets).unwrap();
        let mut cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 4],
            ip: Ipv4Addr::new(10, 98, 0, 4),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        cfg.socket_dir = Some(sockets);
        let switch = Switch::start(cfg, None).unwrap();
        let Endpoint::Unix(network) = switch.network_endpoint() else {
            panic!("network is not Unix")
        };
        let peer = UnixStream::connect(network).unwrap();
        let Endpoint::Unix(guest) = switch.guest_endpoint() else {
            panic!("guest is not Unix")
        };
        let guest_path = guest.clone();
        let mut guest = UnixStream::connect(&guest_path).unwrap();
        thread::sleep(Duration::from_millis(100));
        let writer = thread::spawn(move || {
            let mut frame = vec![0; 1514];
            frame[..6].copy_from_slice(&[0x52, 0x55, 0, 0, 0, 2]);
            frame[12..14].copy_from_slice(&[8, 0]);
            let mut packet = (frame.len() as u32).to_be_bytes().to_vec();
            packet.extend_from_slice(&frame);
            for _ in 0..10_000 {
                if guest.write_all(&packet).is_err() {
                    break;
                }
            }
        });
        thread::sleep(Duration::from_millis(100));
        let reconnects: Vec<_> = (0..8)
            .map(|_| UnixStream::connect(&guest_path).unwrap())
            .collect();
        let (done_tx, done_rx) = mpsc::channel();
        let shutdown = thread::spawn(move || {
            drop(switch);
            done_tx.send(()).unwrap();
        });
        let stopped = done_rx.recv_timeout(Duration::from_secs(3)).is_ok();
        drop(reconnects);
        drop(peer);
        writer.join().unwrap();
        shutdown.join().unwrap();
        assert!(stopped, "switch stop waited on a stalled peer");
    }

    #[test]
    fn reconnecting_guest_is_served_while_the_peer_is_stalled() {
        use std::io::Read;
        let root = tempfile::tempdir().unwrap();
        let sockets = root.path().join("switch");
        std::fs::create_dir(&sockets).unwrap();
        let mut cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 4],
            ip: Ipv4Addr::new(10, 98, 0, 4),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        cfg.socket_dir = Some(sockets);
        let switch = Switch::start(cfg, None).unwrap();
        let Endpoint::Unix(network) = switch.network_endpoint() else {
            panic!("network is not Unix")
        };
        // Connects and never reads.
        let peer = UnixStream::connect(network).unwrap();
        let Endpoint::Unix(guest_path) = switch.guest_endpoint().clone() else {
            panic!("guest is not Unix")
        };
        let mut first = UnixStream::connect(&guest_path).unwrap();
        first
            .set_write_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        thread::sleep(Duration::from_millis(100));
        // Stall first's reader on the unread peer, then disconnect first as a restarting guest would.
        let mut frame = vec![0; 1514];
        frame[..6].copy_from_slice(&[0x52, 0x55, 0, 0, 0, 2]);
        frame[12..14].copy_from_slice(&[8, 0]);
        let mut packet = (frame.len() as u32).to_be_bytes().to_vec();
        packet.extend_from_slice(&frame);
        for _ in 0..10_000 {
            if first.write_all(&packet).is_err() {
                break;
            }
        }
        drop(first);
        let mut second = UnixStream::connect(&guest_path).unwrap();
        second
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut arp = vec![0xff; 6];
        arp.extend_from_slice(&[0x52, 0x55, 0, 0, 0, 3, 8, 6, 0, 1, 8, 0, 6, 4, 0, 1]);
        arp.extend_from_slice(&[0x52, 0x55, 0, 0, 0, 3, 10, 98, 0, 9]);
        arp.extend_from_slice(&[0; 6]);
        arp.extend_from_slice(&[10, 98, 0, 4]);
        let mut packet = (arp.len() as u32).to_be_bytes().to_vec();
        packet.extend_from_slice(&arp);
        second.write_all(&packet).unwrap();
        let mut len = [0; 4];
        let reply = second.read_exact(&mut len);
        drop(peer);
        drop(second);
        drop(switch);
        reply.expect("the reconnected guest got no ARP reply");
    }

    #[test]
    fn old_writer_failure_does_not_clear_replacement() {
        use std::io::Read;
        let (first, first_peer) = UnixStream::pair().unwrap();
        let slot = Arc::new(Slot::default());
        slot.replace(1, Conn::Unix(first));
        let writing = slot.clone();
        let (started_tx, started_rx) = mpsc::channel();
        let writer = thread::spawn(move || {
            started_tx.send(()).unwrap();
            writing.send_framed(&vec![0; 8 * 1024 * 1024]);
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        thread::sleep(Duration::from_millis(100));
        let (second, mut second_peer) = UnixStream::pair().unwrap();
        second_peer
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        slot.replace(2, Conn::Unix(second));
        writer.join().unwrap();
        slot.send_framed(b"new");
        let mut got = [0; 3];
        second_peer.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"new");
        drop(first_peer);
    }

    #[test]
    fn a_connection_replaced_in_after_close_is_shut() {
        use std::io::Read;
        let (ours, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let slot = Slot::default();
        slot.close();
        slot.replace(1, Conn::Unix(ours));
        let mut byte = [0; 1];
        assert_eq!(
            peer.read(&mut byte).unwrap(),
            0,
            "the late connection stayed open"
        );
    }

    #[test]
    fn close_interrupts_a_backpressured_writer() {
        let (sender, peer) = UnixStream::pair().unwrap();
        let slot = Arc::new(Slot::default());
        slot.replace(1, Conn::Unix(sender));
        let (started_tx, started_rx) = mpsc::channel();
        let writing = slot.clone();
        let writer = thread::spawn(move || {
            started_tx.send(()).unwrap();
            writing.send_framed(&vec![0; 8 * 1024 * 1024]);
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        thread::sleep(Duration::from_millis(100));
        let (closed_tx, closed_rx) = mpsc::channel();
        let closing = slot.clone();
        let closer = thread::spawn(move || {
            closing.close();
            closed_tx.send(()).unwrap();
        });
        let closed = closed_rx.recv_timeout(Duration::from_secs(2)).is_ok();
        drop(peer);
        writer.join().unwrap();
        closer.join().unwrap();
        assert!(closed, "slot close waited for the blocked writer");
    }
}

#[cfg(test)]
mod tcp_tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpStream;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn stopping_does_not_wait_for_a_peer_that_stays_connected() {
        let cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 4],
            ip: Ipv4Addr::new(10, 98, 0, 4),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        let switch = Switch::start(cfg, None).unwrap();
        let guest = TcpStream::connect(switch.guest_addr()).unwrap();
        let network = TcpStream::connect(switch.network_addr()).unwrap();
        // Let both accept threads install their connection and start reading.
        thread::sleep(Duration::from_millis(300));
        let (done_tx, done_rx) = mpsc::channel();
        let stopper = thread::spawn(move || {
            drop(switch);
            done_tx.send(()).unwrap();
        });
        let stopped = done_rx.recv_timeout(Duration::from_secs(10)).is_ok();
        drop((guest, network));
        stopper.join().unwrap();
        assert!(stopped, "the switch's stop waited on a connected peer");
    }

    fn numbered_frame(n: u32) -> Vec<u8> {
        let mut frame = vec![n as u8; 100];
        frame[..6].copy_from_slice(&[0x52, 0x55, 0, 0, 0, 2]);
        frame[12..14].copy_from_slice(&[0x88, 0xb5]);
        frame[14..18].copy_from_slice(&n.to_be_bytes());
        let mut packet = (frame.len() as u32).to_be_bytes().to_vec();
        packet.extend_from_slice(&frame);
        packet
    }

    /// Sends frames 0.. with an idle gap before each, then a burst.
    fn send_across_gaps(mut to: TcpStream, count: u32) {
        for n in 0..count {
            // Around the interval at which Windows' readers poll, so arrivals meet its expiry.
            if cfg!(windows) && n < 24 {
                thread::sleep(Duration::from_millis(238 + n as u64));
            }
            to.write_all(&numbered_frame(n)).unwrap();
        }
    }

    fn expect_in_order(mut from: TcpStream, count: u32) {
        from.set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        for n in 0..count {
            let mut packet = numbered_frame(n);
            from.read_exact(&mut packet)
                .unwrap_or_else(|e| panic!("frame {n}: {e}"));
            assert_eq!(
                packet,
                numbered_frame(n),
                "frame {n} arrived damaged or out of order"
            );
        }
    }

    #[test]
    fn frames_sent_across_idle_gaps_all_arrive_in_order() {
        let cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 4],
            ip: Ipv4Addr::new(10, 98, 0, 4),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        let switch = Switch::start(cfg, None).unwrap();
        let guest = TcpStream::connect(switch.guest_addr()).unwrap();
        let network = TcpStream::connect(switch.network_addr()).unwrap();
        // A frame sent before the connection is installed is dropped.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !(switch.shared.guest.is_connected() && switch.shared.network.is_connected()) {
            assert!(
                std::time::Instant::now() < deadline,
                "a connection was never installed"
            );
            thread::sleep(Duration::from_millis(5));
        }
        const COUNT: u32 = 224;
        let (guest_tx, network_tx) = (guest.try_clone().unwrap(), network.try_clone().unwrap());
        let senders = [
            thread::spawn(move || send_across_gaps(guest_tx, COUNT)),
            thread::spawn(move || send_across_gaps(network_tx, COUNT)),
        ];
        let receivers = [
            thread::spawn(move || expect_in_order(network, COUNT)),
            thread::spawn(move || expect_in_order(guest, COUNT)),
        ];
        for t in senders.into_iter().chain(receivers) {
            t.join().unwrap();
        }
        drop(switch);
    }

    #[test]
    fn http_request_does_not_disturb_connected_guest() {
        let cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 4],
            ip: Ipv4Addr::new(10, 98, 0, 4),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        let switch = Switch::start(cfg, None).unwrap();
        let mut guest = TcpStream::connect(switch.guest_addr()).unwrap();
        let mut network = TcpStream::connect(switch.network_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !(switch.shared.guest.is_connected() && switch.shared.network.is_connected()) {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        // A stray HTTP request on the guest port must not displace the live guest.
        let mut stray = TcpStream::connect(switch.guest_addr()).unwrap();
        stray
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        thread::sleep(Duration::from_millis(100));

        // The original guest still sends and receives frames cleanly.
        let frame = numbered_frame(42);
        guest.write_all(&frame).unwrap();
        network
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got = vec![0u8; frame.len()];
        network.read_exact(&mut got).unwrap();
        assert_eq!(got, frame);

        let reply = numbered_frame(43);
        network.write_all(&reply).unwrap();
        guest
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got_reply = vec![0u8; reply.len()];
        guest.read_exact(&mut got_reply).unwrap();
        assert_eq!(got_reply, reply);
        drop(stray);
        drop(switch);
    }

    #[test]
    fn valid_reconnect_replaces_guest_and_empty_slot_takes_immediately() {
        let cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 4],
            ip: Ipv4Addr::new(10, 98, 0, 4),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        let switch = Switch::start(cfg, None).unwrap();
        let guest1 = TcpStream::connect(switch.guest_addr()).unwrap();
        let mut network = TcpStream::connect(switch.network_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !(switch.shared.guest.is_connected() && switch.shared.network.is_connected()) {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        // A reconnecting guest sending a valid frame takes over from guest1.
        let mut guest2 = TcpStream::connect(switch.guest_addr()).unwrap();
        let frame = numbered_frame(7);
        guest2.write_all(&frame).unwrap();
        network
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got = vec![0u8; frame.len()];
        network.read_exact(&mut got).unwrap();
        assert_eq!(got, frame);
        drop(guest1);

        // Once guest2 closes, the slot becomes empty and guest3 receives frames without sending first.
        drop(guest2);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while switch.shared.guest.is_connected() {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        let mut guest3 = TcpStream::connect(switch.guest_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !switch.shared.guest.is_connected() {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        let down = numbered_frame(9);
        network.write_all(&down).unwrap();
        guest3
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got_down = vec![0u8; down.len()];
        guest3.read_exact(&mut got_down).unwrap();
        assert_eq!(got_down, down);
        drop(switch);
    }

    #[test]
    fn oldest_waiting_connection_is_dropped_without_disturbing_holder() {
        let cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 5],
            ip: Ipv4Addr::new(10, 98, 0, 5),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        let switch = Switch::start(cfg, None).unwrap();
        let mut holder = TcpStream::connect(switch.guest_addr()).unwrap();
        let mut network = TcpStream::connect(switch.network_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !(switch.shared.guest.is_connected() && switch.shared.network.is_connected()) {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }

        // Fill the waiting queue and push one more: the oldest waiter must be dropped,
        // while the current holder stays connected.
        let mut waiters: Vec<TcpStream> = (0..=MAX_UNPROVEN)
            .map(|_| TcpStream::connect(switch.guest_addr()).unwrap())
            .collect();
        waiters[0]
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buf = [0u8; 1];
        let evicted = waiters[0].read(&mut buf);
        assert!(
            matches!(evicted, Ok(0) | Err(_)),
            "oldest waiter should be closed when queue exceeds {MAX_UNPROVEN}: {evicted:?}"
        );

        // Holder still receives traffic until a waiter proves itself.
        let down = numbered_frame(11);
        network.write_all(&down).unwrap();
        holder
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got_down = vec![0u8; down.len()];
        holder.read_exact(&mut got_down).unwrap();
        assert_eq!(got_down, down);

        // The newest waiter sends a valid frame and takes over the slot.
        let frame = numbered_frame(12);
        waiters.last_mut().unwrap().write_all(&frame).unwrap();
        network
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got = vec![0u8; frame.len()];
        network.read_exact(&mut got).unwrap();
        assert_eq!(got, frame);

        drop(waiters);
        drop(holder);
        drop(switch);
    }

    #[test]
    fn proven_holder_is_not_displaced_by_second_valid_sender() {
        let cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 6],
            ip: Ipv4Addr::new(10, 98, 0, 6),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        let switch = Switch::start(cfg, None).unwrap();
        let mut holder = TcpStream::connect(switch.guest_addr()).unwrap();
        let mut network = TcpStream::connect(switch.network_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !(switch.shared.guest.is_connected() && switch.shared.network.is_connected()) {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }

        let first = numbered_frame(1);
        holder.write_all(&first).unwrap();
        network
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got = vec![0u8; first.len()];
        network.read_exact(&mut got).unwrap();
        assert_eq!(got, first);

        // A second sender with a valid frame must be closed and never displace holder.
        let mut second = TcpStream::connect(switch.guest_addr()).unwrap();
        let intruder = numbered_frame(2);
        let _ = second.write_all(&intruder);
        second
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buf = [0u8; 1];
        let closed = second.read(&mut buf);
        assert!(
            matches!(closed, Ok(0) | Err(_)),
            "second valid sender should be closed while proven holder lives: {closed:?}"
        );

        let third = numbered_frame(3);
        holder.write_all(&third).unwrap();
        let mut got_third = vec![0u8; third.len()];
        network.read_exact(&mut got_third).unwrap();
        assert_eq!(got_third, third);

        let down = numbered_frame(4);
        network.write_all(&down).unwrap();
        holder
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got_down = vec![0u8; down.len()];
        holder.read_exact(&mut got_down).unwrap();
        assert_eq!(got_down, down);

        drop(second);
        drop(holder);
        drop(switch);
    }

    #[test]
    fn unproven_holder_proving_itself_closes_waiters() {
        let cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 7],
            ip: Ipv4Addr::new(10, 98, 0, 7),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        let switch = Switch::start(cfg, None).unwrap();
        let mut holder = TcpStream::connect(switch.guest_addr()).unwrap();
        let mut network = TcpStream::connect(switch.network_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !(switch.shared.guest.is_connected() && switch.shared.network.is_connected()) {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }

        let mut waiter = TcpStream::connect(switch.guest_addr()).unwrap();
        thread::sleep(Duration::from_millis(50));

        let frame = numbered_frame(21);
        holder.write_all(&frame).unwrap();
        network
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got = vec![0u8; frame.len()];
        network.read_exact(&mut got).unwrap();
        assert_eq!(got, frame);

        waiter
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buf = [0u8; 1];
        let closed = waiter.read(&mut buf);
        assert!(
            matches!(closed, Ok(0) | Err(_)),
            "waiter should be closed once holder proves itself: {closed:?}"
        );

        drop(waiter);
        drop(holder);
        drop(switch);
    }

    #[test]
    fn concurrent_waiters_sending_valid_frames_yield_one_proven_winner() {
        let cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 8],
            ip: Ipv4Addr::new(10, 98, 0, 8),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        let switch = Switch::start(cfg, None).unwrap();
        let mut holder = TcpStream::connect(switch.guest_addr()).unwrap();
        let mut network = TcpStream::connect(switch.network_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !(switch.shared.guest.is_connected() && switch.shared.network.is_connected()) {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }

        let mut w1 = TcpStream::connect(switch.guest_addr()).unwrap();
        let mut w2 = TcpStream::connect(switch.guest_addr()).unwrap();
        // Set before the switch can close them: macOS refuses options on a closed connection.
        for peer in [&holder, &w1, &w2] {
            peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        }
        thread::sleep(Duration::from_millis(50));

        let f1 = numbered_frame(31);
        let f2 = numbered_frame(32);
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let b1 = barrier.clone();
        let b2 = barrier.clone();
        let mut w1_tx = w1.try_clone().unwrap();
        let mut w2_tx = w2.try_clone().unwrap();
        let f1_send = f1.clone();
        let f2_send = f2.clone();
        let t1 = thread::spawn(move || {
            b1.wait();
            let _ = w1_tx.write_all(&f1_send);
        });
        let t2 = thread::spawn(move || {
            b2.wait();
            let _ = w2_tx.write_all(&f2_send);
        });
        t1.join().unwrap();
        t2.join().unwrap();

        network
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut first_got = vec![0u8; f1.len()];
        network.read_exact(&mut first_got).unwrap();
        assert!(
            first_got == f1 || first_got == f2,
            "network should receive one winner's frame"
        );
        let (winner, loser) = if first_got == f1 {
            (&mut w1, &mut w2)
        } else {
            (&mut w2, &mut w1)
        };

        // Both the unproven holder and the losing waiter must be closed.
        for (name, peer) in [("holder", &mut holder), ("loser", loser)] {
            let mut buf = [0u8; 1];
            let closed = peer.read(&mut buf);
            assert!(
                matches!(closed, Ok(0) | Err(_)),
                "{name} should be closed after winner promotion: {closed:?}"
            );
        }

        // Only the winner's next frame arrives (loser's initial frame was not forwarded).
        let next = numbered_frame(33);
        winner.write_all(&next).unwrap();
        let mut got_next = vec![0u8; next.len()];
        network.read_exact(&mut got_next).unwrap();
        assert_eq!(got_next, next);

        drop(holder);
        drop(switch);
    }

    #[test]
    fn overlapping_passive_reconnect_receives_frames_when_old_holder_exits() {
        let cfg = SwitchConfig::new(StackConfig {
            mac: [8, 0, 0x69, 0, 0, 9],
            ip: Ipv4Addr::new(10, 98, 0, 9),
            prefix: 24,
            aliases: vec![],
            addressing: None,
        });
        let switch = Switch::start(cfg, None).unwrap();
        let mut guest1 = TcpStream::connect(switch.guest_addr()).unwrap();
        let mut network = TcpStream::connect(switch.network_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !(switch.shared.guest.is_connected() && switch.shared.network.is_connected()) {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }

        // Prove guest1, then connect a passive replacement BEFORE guest1 exits.
        let f1 = numbered_frame(41);
        guest1.write_all(&f1).unwrap();
        network
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut got1 = vec![0u8; f1.len()];
        network.read_exact(&mut got1).unwrap();
        assert_eq!(got1, f1);

        let mut guest2 = TcpStream::connect(switch.guest_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while switch.shared.guest.waiter_count() == 0 {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        // Send a partial frame header before handoff so we also verify buffered bytes survive.
        let partial = numbered_frame(42);
        guest2.write_all(&partial[..2]).unwrap();

        // Drop the old holder: guest2 must take the slot and receive frames without sending first.
        drop(guest1);
        let down = numbered_frame(43);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        guest2
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let mut got_down = vec![0u8; down.len()];
        loop {
            network.write_all(&down).unwrap();
            match guest2.read_exact(&mut got_down) {
                Ok(()) => break,
                Err(_) if std::time::Instant::now() < deadline => continue,
                Err(e) => panic!("overlapping passive guest did not receive frame: {e}"),
            }
        }
        assert_eq!(got_down, down);

        // Finishing guest2's earlier partial frame delivers it intact and proves guest2.
        guest2.write_all(&partial[2..]).unwrap();
        let mut got2 = vec![0u8; partial.len()];
        network.read_exact(&mut got2).unwrap();
        assert_eq!(got2, partial);

        drop(switch);
    }
}
