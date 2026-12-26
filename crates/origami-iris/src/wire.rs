//! A serial line that stays inside the runner, so that nothing listens for it.

use iris::dev::serial_host::{input_ready, SerialBackend, CLIENT_BACKLOG};
use origami_protocol::{Stream, UnixStream};
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

/// How much typed input waits here for the guest. The runner waits past that.
const INPUT: usize = 4096;

/// The guest's end of the line.
struct Wire {
    /// What the guest printed and the runner has not been given yet.
    output: Mutex<VecDeque<u8>>,
    printed: Condvar,
    input: Mutex<Receiver<u8>>,
}

impl SerialBackend for Wire {
    /// Drops the oldest output when the runner is far behind, as iris's own
    /// lines do: the guest never waits.
    fn send_byte(&self, byte: u8) {
        let mut output = self.output.lock().unwrap();
        if output.len() == CLIENT_BACKLOG {
            output.pop_front();
        }
        output.push_back(byte);
        self.printed.notify_one();
    }

    fn recv_byte(&self) -> io::Result<u8> {
        let input = self.input.lock().unwrap();
        input.try_recv().map_err(|_| ErrorKind::WouldBlock.into())
    }

    fn describe(&self) -> String {
        "the runner".into()
    }
}

/// A new line: the guest's end, for iris, and the runner's.
pub fn pair() -> io::Result<(Arc<dyn SerialBackend>, Stream)> {
    let (mut ours, runner) = UnixStream::pair()?;
    let mut to_runner = ours.try_clone()?;
    let (typed, input) = sync_channel(INPUT);
    let wire = Arc::new(Wire {
        output: Mutex::default(),
        printed: Condvar::new(),
        input: Mutex::new(input),
    });
    let line = wire.clone();
    thread::Builder::new()
        .name("serial-out".into())
        .spawn(move || loop {
            let output = line.output.lock().unwrap();
            let mut output = line.printed.wait_while(output, |o| o.is_empty()).unwrap();
            let bytes = Vec::from(std::mem::take(&mut *output));
            drop(output);
            if to_runner.write_all(&bytes).is_err() {
                break;
            }
        })?;
    thread::Builder::new()
        .name("serial-in".into())
        .spawn(move || {
            let mut bytes = [0; 256];
            while let Ok(n @ 1..) = ours.read(&mut bytes) {
                for &byte in &bytes[..n] {
                    if typed.send(byte).is_err() {
                        return;
                    }
                    input_ready();
                }
            }
        })?;
    Ok((wire, Stream::Unix(runner)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A reader that falls behind gets every byte in order, and typed input
    /// reaches the guest.
    #[test]
    fn a_slow_reader_gets_every_byte_in_order() {
        let (guest, mut runner) = pair().unwrap();
        let byte = |at: usize| (at % 251) as u8;
        // More than the socket holds, and less than what the line keeps.
        let sent = CLIENT_BACKLOG / 2;
        (0..sent).for_each(|at| guest.send_byte(byte(at)));
        let mut got = vec![0; sent];
        runner.read_exact(&mut got).unwrap();
        assert!(got.iter().enumerate().all(|(at, &b)| b == byte(at)));

        assert_eq!(guest.recv_byte().unwrap_err().kind(), ErrorKind::WouldBlock);
        let typed: Vec<u8> = (0..2 * INPUT).map(byte).collect();
        let text = typed.clone();
        let typing = thread::spawn(move || runner.write_all(&text).unwrap());
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut got = Vec::new();
        while got.len() < typed.len() {
            match guest.recv_byte() {
                Ok(byte) => got.push(byte),
                Err(_) => thread::sleep(Duration::from_millis(1)),
            }
            assert!(Instant::now() < deadline, "{} bytes", got.len());
        }
        assert_eq!(got, typed);
        typing.join().unwrap();
    }
}
