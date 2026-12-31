//! An Altix or Prism with two or more CPUs can stop sending console output halfway
//! through getty's login prompt, until a byte arrives on the line.

use crate::link::Link;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Far longer than getty takes between its banner and the end of its prompt.
const QUIET: Duration = Duration::from_secs(10);
/// Enough to hold the banner line and the prompt.
const TAIL: u64 = 512;

/// Sends one Return to an Altix or Prism console stalled in its login prompt.
pub(crate) struct LoginStall {
    link: Arc<Link>,
    len: u64,
    since: Instant,
    looked: bool,
}

impl LoginStall {
    pub(crate) fn new(product: &str, link: Arc<Link>) -> Option<Self> {
        (product.starts_with("altix") || product == "prism").then(|| LoginStall {
            len: link.serial_from(),
            link,
            since: Instant::now(),
            looked: false,
        })
    }

    /// Look at the serial log, which has the output even with no client connected.
    pub(crate) fn poll(&mut self, now: Instant) {
        // Also true once the Return has gone, so there is never a second.
        if self.link.typed() {
            return;
        }
        let len = fs::metadata(self.link.log_path()).map_or(0, |m| m.len());
        if len != self.len {
            (self.len, self.since, self.looked) = (len, now, false);
            return;
        }
        if self.looked || now.duration_since(self.since) < QUIET {
            return;
        }
        self.looked = true;
        if !stopped_in_login_prompt(&self.tail()) {
            return;
        }
        match self.link.write(b"\r", Duration::from_secs(2)) {
            Ok(()) => eprintln!("origami: the login prompt stopped halfway; sent one Return"),
            Err(e) => eprintln!("origami: cannot wake the stopped login prompt: {e}"),
        }
    }

    /// The end of what this run has printed.
    fn tail(&self) -> Vec<u8> {
        let from = self.link.serial_from().max(self.len.saturating_sub(TAIL));
        let mut out = Vec::new();
        if let Ok(mut f) = fs::File::open(self.link.log_path()) {
            if f.seek(SeekFrom::Start(from)).is_ok() {
                let _ = f.take(TAIL).read_to_end(&mut out);
            }
        }
        out
    }
}

/// Whether `output` ends partway through "HOST login: ", after getty's
/// "... HOST ttySG0" banner. Firmware, boot loader and shell print no such pair.
fn stopped_in_login_prompt(output: &[u8]) -> bool {
    let text = String::from_utf8_lossy(output);
    let mut lines = text.rsplit('\n');
    let partial = lines.next().unwrap_or_default();
    let banner = lines
        .map(|l| l.trim_end_matches('\r'))
        .find(|l| !l.is_empty());
    let Some(host) = banner
        .and_then(|l| l.strip_suffix(" ttySG0"))
        .and_then(|l| l.split(' ').next_back())
    else {
        return false;
    };
    let prompt = format!("{host} login: ");
    !partial.is_empty() && partial != prompt && prompt.starts_with(partial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};

    const BANNER: &str = "[   48.1] PTP clock support registered\r\n\r\n\
                          Debian GNU/Linux 7 altix ttySG0\r\n\r\n";

    /// A console line and its log, which the test writes as QEMU would.
    struct Fake {
        dir: tempfile::TempDir,
        link: Arc<Link>,
        listener: TcpListener,
        peer: Option<TcpStream>,
        _ring: Arc<crate::broker::ring::Ring>,
    }

    impl Fake {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir_all(dir.path().join("logs")).unwrap();
            fs::create_dir_all(dir.path().join("state")).unwrap();
            let (link, _) = Link::new(dir.path());
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            link.set_port(listener.local_addr().unwrap().port());
            let (writer, ring) = crate::broker::ring::new(1024);
            link.set_writer(writer);
            Fake {
                dir,
                link,
                listener,
                peer: None,
                _ring: ring,
            }
        }

        fn print(&self, text: &str) {
            let log = self.dir.path().join("logs/serial.log");
            let mut f = fs::File::options().append(true).create(true).open(log);
            f.as_mut().unwrap().write_all(text.as_bytes()).unwrap();
        }

        /// What reached the line, waiting briefly for it.
        fn received(&mut self) -> Vec<u8> {
            std::thread::sleep(Duration::from_millis(50));
            if self.peer.is_none() {
                self.peer = self.listener.accept().ok().map(|(s, _)| s);
            }
            let mut got = Vec::new();
            if let Some(peer) = &mut self.peer {
                peer.set_nonblocking(true).unwrap();
                let _ = peer.read_to_end(&mut got);
            }
            got
        }
    }

    /// Poll as the runner does, then again after a long silence.
    fn fall_silent(stall: &mut LoginStall, now: &mut Instant) {
        stall.poll(*now);
        *now += QUIET;
        stall.poll(*now);
    }

    /// What an Altix's line receives when `output` is followed by silence.
    fn after(output: &str) -> Vec<u8> {
        let mut fake = Fake::new();
        let mut stall = LoginStall::new("altix330", fake.link.clone()).unwrap();
        fake.print(output);
        fall_silent(&mut stall, &mut Instant::now());
        fake.received()
    }

    #[test]
    fn a_stalled_prompt_gets_one_return_and_never_a_second() {
        let mut fake = Fake::new();
        let mut stall = LoginStall::new("altix330", fake.link.clone()).unwrap();
        let mut now = Instant::now();
        fake.print(&format!("{BANNER}altix "));
        stall.poll(now);
        stall.poll(now + QUIET - Duration::from_secs(1));
        assert_eq!(fake.received(), b"", "too soon");
        fall_silent(&mut stall, &mut now);
        assert_eq!(fake.received(), b"\r");
        let report = b"\x1b[41;49R";
        fake.link.write(report, Duration::from_secs(1)).unwrap();
        assert_eq!(fake.received(), report);
        fake.print(&format!("login: \r\n{BANNER}altix "));
        fall_silent(&mut stall, &mut now);
        assert_eq!(fake.received(), b"");
    }

    #[test]
    fn a_prism_is_watched_too() {
        let mut fake = Fake::new();
        let mut stall = LoginStall::new("prism", fake.link.clone()).unwrap();
        fake.print(&format!("{BANNER}altix "));
        fall_silent(&mut stall, &mut Instant::now());
        assert_eq!(fake.received(), b"\r");
    }

    #[test]
    fn nothing_is_sent_once_something_was_typed() {
        let mut fake = Fake::new();
        let mut stall = LoginStall::new("altix350", fake.link.clone()).unwrap();
        fake.link.write(b"x", Duration::from_secs(1)).unwrap();
        fake.print(&format!("{BANNER}altix "));
        fall_silent(&mut stall, &mut Instant::now());
        assert_eq!(fake.received(), b"x");
    }

    /// What the line receives when `writes` precede a stalled prompt.
    fn after_input(writes: &[&str]) -> Vec<u8> {
        let mut fake = Fake::new();
        let mut stall = LoginStall::new("altix330", fake.link.clone()).unwrap();
        for data in writes {
            let data = data.as_bytes();
            fake.link.write(data, Duration::from_secs(1)).unwrap();
        }
        fake.print(&format!("{BANNER}altix "));
        fall_silent(&mut stall, &mut Instant::now());
        fake.received()
    }

    #[test]
    fn a_terminals_cursor_report_is_not_typing() {
        for reports in [
            &["\x1b[41;49R"][..],
            &["\x1b[41;49R\x1b[1;1R"],
            &["\x1b[41;49R", "\x1b[24;80R"],
        ] {
            let sent = reports.concat() + "\r";
            assert_eq!(after_input(reports), sent.as_bytes(), "{reports:?}");
        }
        for typed in [
            &["\x1b[41;49R", "x"][..],
            &["\x1b[41;49Rx"],
            &["x\x1b[41;49R"],
            // A report split over two writes is not recognised.
            &["\x1b[41;", "49R"],
            &["\x1b[A"],
            &["\x1bOR"],
            &["\x1b[1;5R"],
            &["\x1b"],
        ] {
            assert_eq!(after_input(typed), typed.concat().as_bytes(), "{typed:?}");
        }
    }

    #[test]
    fn only_a_prompt_cut_short_after_the_banner_counts() {
        for partial in ["a", "altix", "altix ", "altix login:"] {
            assert_eq!(after(&format!("{BANNER}{partial}")), b"\r", "{partial:?}");
        }
        for output in [
            format!("{BANNER}altix login: "),
            // A banner with nothing after it is not a stall anyone has recorded.
            BANNER.into(),
            // A kernel message flushes the queued prompt ahead of itself.
            format!("{BANNER}altix login: [ 85.4] Oops: timer tick before it's due\r\n"),
            // A kernel line inside the prompt is left alone.
            format!("{BANNER}altix [ 85.4] Oops: timer tick before it's due\r\n"),
            "Debian GNU/Linux 7 altix ttyS".into(),
            "Shell> ".into(),
            "root@altix:~# ".into(),
            "altix ".into(),
        ] {
            assert_eq!(after(&output), b"", "{output:?}");
        }
    }

    #[test]
    fn other_machines_are_not_watched() {
        let fake = Fake::new();
        for product in ["octane", "origin350"] {
            assert!(LoginStall::new(product, fake.link.clone()).is_none());
        }
    }
}
