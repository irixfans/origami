//! Ctrl-C as the cancel of a start that is waiting for QEMU. The binary that
//! owns the process installs it; the library only reads it.

use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(unix, windows))]
use std::sync::Mutex;

static RAISED: AtomicBool = AtomicBool::new(false);

/// The handlers to put back, and how many guards hold the signals.
#[cfg(unix)]
static HELD: Mutex<(usize, Vec<libc::sigaction>)> = Mutex::new((0, Vec::new()));

#[cfg(windows)]
static HELD: Mutex<usize> = Mutex::new(0);

#[cfg(unix)]
const SIGNALS: [libc::c_int; 2] = [libc::SIGINT, libc::SIGTERM];

#[cfg(unix)]
extern "C" fn raise(_: libc::c_int) {
    RAISED.store(true, Ordering::SeqCst);
}

#[cfg(windows)]
unsafe extern "system" fn raise_console(event: u32) -> i32 {
    RAISED.store(true, Ordering::SeqCst);
    // Windows ends the process when a close handler returns, so leave it to the stop.
    if event > windows_sys::Win32::System::Console::CTRL_BREAK_EVENT {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
    1
}

/// Holds SIGINT and SIGTERM, or on Windows the console's Ctrl-C and close
/// events, raising a flag instead of ending the process, until dropped.
pub struct Interrupt(());

impl Interrupt {
    /// Hold the signals. Guards nest: the first saves the handlers, the last puts them back.
    pub fn catch() -> Self {
        #[cfg(unix)]
        {
            let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
            if held.0 == 0 {
                RAISED.store(false, Ordering::SeqCst);
                held.1 = SIGNALS
                    .iter()
                    .map(|&signal| {
                        // SAFETY: the handler only stores to an atomic.
                        unsafe {
                            let mut new: libc::sigaction = std::mem::zeroed();
                            new.sa_sigaction = raise as *const () as libc::sighandler_t;
                            libc::sigemptyset(&mut new.sa_mask);
                            // What signal() did, so a read or wait the signal hits goes on.
                            new.sa_flags = libc::SA_RESTART;
                            let mut old: libc::sigaction = std::mem::zeroed();
                            libc::sigaction(signal, &new, &mut old);
                            old
                        }
                    })
                    .collect();
            }
            held.0 += 1;
        }
        #[cfg(windows)]
        {
            let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
            if *held == 0 {
                RAISED.store(false, Ordering::SeqCst);
                // SAFETY: the handler only stores to an atomic and sleeps.
                unsafe {
                    windows_sys::Win32::System::Console::SetConsoleCtrlHandler(
                        Some(raise_console),
                        1,
                    )
                };
            }
            *held += 1;
        }
        Self(())
    }
}

#[cfg(unix)]
impl Drop for Interrupt {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        held.0 -= 1;
        if held.0 == 0 {
            for (&signal, old) in SIGNALS.iter().zip(&held.1) {
                // SAFETY: puts back the action `catch` replaced, flags included.
                unsafe { libc::sigaction(signal, old, std::ptr::null_mut()) };
            }
        }
    }
}

#[cfg(windows)]
impl Drop for Interrupt {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        *held -= 1;
        if *held == 0 {
            // SAFETY: removes the handler `catch` added.
            unsafe {
                windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(raise_console), 0)
            };
        }
    }
}

/// Whether a signal arrived since the first guard was taken. It stays true
/// after the guards drop, so a signal that came with QEMU's greeting is not lost.
pub fn raised() -> bool {
    RAISED.load(Ordering::SeqCst)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn action(signal: libc::c_int) -> libc::sigaction {
        let mut old: libc::sigaction = unsafe { std::mem::zeroed() };
        unsafe { libc::sigaction(signal, std::ptr::null(), &mut old) };
        old
    }

    /// One test, because the signals and the flag belong to the process.
    #[test]
    fn a_caught_signal_is_kept_and_the_old_action_comes_back_whole() {
        // An action with flags that signal() would lose.
        let mut mine: libc::sigaction = unsafe { std::mem::zeroed() };
        mine.sa_sigaction = libc::SIG_IGN;
        mine.sa_flags = libc::SA_RESTART | libc::SA_NODEFER;
        unsafe { libc::sigaction(libc::SIGTERM, &mine, std::ptr::null_mut()) };

        let outer = Interrupt::catch();
        assert_ne!(action(libc::SIGTERM).sa_flags & libc::SA_RESTART, 0);
        let inner = Interrupt::catch();
        assert!(!raised());
        unsafe { libc::raise(libc::SIGTERM) };
        assert!(raised());
        // A second guard going away does not put the handlers back under the first.
        drop(inner);
        assert_eq!(
            action(libc::SIGTERM).sa_sigaction,
            raise as *const () as libc::sighandler_t
        );
        drop(outer);
        let back = action(libc::SIGTERM);
        assert_eq!(back.sa_sigaction, libc::SIG_IGN);
        assert_ne!(back.sa_flags & libc::SA_NODEFER, 0);
        // The signal caught in the last round is still known.
        assert!(raised());
        let default: libc::sigaction = unsafe { std::mem::zeroed() };
        unsafe { libc::sigaction(libc::SIGTERM, &default, std::ptr::null_mut()) };
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::Console::{
        AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, GetConsoleWindow,
        SetConsoleCtrlHandler, CTRL_C_EVENT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

    const ROLE: &str = "ORIGAMI_TEST_INTERRUPT";
    const DIR: &str = "ORIGAMI_TEST_INTERRUPT_DIR";

    fn this_test_as(role: &str, dir: &std::path::Path) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["interrupt::windows_tests", "--nocapture"]);
        command.env(ROLE, role).env(DIR, dir);
        command
    }

    fn appears(file: PathBuf) -> bool {
        let end = Instant::now() + Duration::from_secs(20);
        while !file.exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        file.exists()
    }

    /// One test, because a console and its handlers belong to a process.
    #[test]
    fn ctrl_c_and_closing_the_console_raise_the_flag() {
        match std::env::var(ROLE).as_deref() {
            // Stands in for `origami run`, in a console of its own.
            Ok("run") => {
                let dir = PathBuf::from(std::env::var_os(DIR).unwrap());
                // SAFETY: takes back a Ctrl-C a parent may have switched off.
                unsafe { SetConsoleCtrlHandler(None, 0) };
                let _held = Interrupt::catch();
                std::fs::write(dir.join("pid"), std::process::id().to_string()).unwrap();
                std::fs::rename(dir.join("pid"), dir.join("ready")).unwrap();
                let end = Instant::now() + Duration::from_secs(60);
                while !raised() {
                    assert!(Instant::now() < end, "nothing raised the flag");
                    std::thread::sleep(Duration::from_millis(20));
                }
                std::fs::write(dir.join("stopped"), "").unwrap();
            }
            // Stands in for the person at that console.
            Ok(role) => {
                let (how, pid) = role.split_once(' ').unwrap();
                // SAFETY: plain console calls in a process of its own.
                unsafe {
                    FreeConsole();
                    assert_ne!(AttachConsole(pid.parse().unwrap()), 0);
                    if how == "close" {
                        assert_ne!(PostMessageW(GetConsoleWindow(), WM_CLOSE, 0, 0), 0);
                    } else {
                        SetConsoleCtrlHandler(None, 1);
                        assert_ne!(GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0), 0);
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
            }
            Err(_) => {
                for how in ["ctrl-c", "close"] {
                    let dir = tempfile::tempdir().unwrap();
                    // Windows Terminal, where it is the default, has no window to close here.
                    // Start-Process hands conhost no pipes, which would leave it without one too.
                    let start = format!(
                        "Start-Process conhost.exe -ArgumentList '\"{}\" interrupt::windows_tests'",
                        std::env::current_exe().unwrap().display()
                    );
                    let started = Command::new("powershell")
                        .args(["-NoProfile", "-Command", &start])
                        .env(ROLE, "run")
                        .env(DIR, dir.path())
                        .status()
                        .unwrap();
                    assert!(started.success(), "{how}");
                    assert!(appears(dir.path().join("ready")), "{how}");
                    let pid = std::fs::read_to_string(dir.path().join("ready")).unwrap();
                    let sent = this_test_as(&format!("{how} {pid}"), dir.path())
                        .status()
                        .unwrap();
                    // The close reaches the sender too, which is attached to that console.
                    assert!(how == "close" || sent.success(), "{how}");
                    assert!(appears(dir.path().join("stopped")), "{how}");
                }
            }
        }
    }
}
