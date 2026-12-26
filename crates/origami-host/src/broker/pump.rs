use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use super::input::{Connection, InputSink};
use super::ring::{Reader, RingWriter};

/// How often an idle output pump looks for a stop request.
const POLL: Duration = Duration::from_millis(100);

/// Feed the ring from the engine's console until it ends, then close the
/// ring so readers see end of output.
pub fn run_producer<R: Read>(mut writer: RingWriter, mut src: R) -> io::Result<()> {
    let mut buf = vec![0u8; 16 * 1024];
    let r = loop {
        match src.read(&mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => writer.append(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => break Err(e),
        }
    };
    writer.close();
    r
}

/// Serve one raw console client: ring output to `to_client` from `reader`,
/// bytes from `from_client` into the broker as this connection's input. Two
/// threads, one per direction, so neither blocks the other. Returns when
/// either side ends; `shutdown` must unblock a blocked `from_client` read.
/// Input the broker drops or fails to write is lost, as on a real line.
pub fn pump<S, R, W>(
    conn: Connection<S>,
    mut reader: Reader,
    mut from_client: R,
    mut to_client: W,
    shutdown: impl Fn() + Sync,
) where
    S: InputSink,
    R: Read,
    W: Write + Send,
{
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            let mut buf = vec![0u8; 16 * 1024];
            while !stop.load(Ordering::Acquire) {
                let o = reader.read_wait(&mut buf, Some(POLL));
                if o.n > 0
                    && to_client
                        .write_all(&buf[..o.n])
                        .and_then(|()| to_client.flush())
                        .is_err()
                {
                    break;
                }
                if o.eof {
                    break;
                }
            }
            stop.store(true, Ordering::Release);
            shutdown();
        });
        let mut buf = vec![0u8; 4096];
        loop {
            match from_client.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let _ = conn.send(&buf[..n]);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
        }
        stop.store(true, Ordering::Release);
        // Release the lease first: a client that vanished must not hold the
        // console while the output thread winds down.
        drop(conn);
    });
}
