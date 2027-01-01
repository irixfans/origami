//! Where a child starts: here with std's `Command`, or on Android in the app, whose Java runtime
//! forks natively (a fork from translated arm64 code can hang). Android code stays in this file.

use crate::supervisor::{ChildIo, ManagedChild};
use std::io;
use std::process::{Command, Output};

// Linux hosts build it for tests too; it needs pipe2 and SOCK_CLOEXEC, which macOS lacks.
#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
mod android_spawn;

#[cfg(target_os = "android")]
mod arm {
    use super::android_spawn::spawn;
    use super::*;
    use std::io::Read;

    pub use super::android_spawn::{set_service, RemoteChild};

    /// Losing the broker reply does not prove the child never started.
    pub const START_ERROR_MAY_LEAVE_CHILD: bool = true;

    /// Every child of the app is tied to it: the service kills one whose connection closes.
    pub fn start(command: Command, io: ChildIo, _private: bool) -> io::Result<ManagedChild> {
        Ok(ManagedChild::Remote(spawn(&command, io, true)?))
    }

    pub fn output(command: &mut Command) -> io::Result<Output> {
        use crate::supervisor::Io;
        let mut child = spawn(command, ChildIo::new(Io::Null, Io::Pipe, Io::Pipe), true)?;
        let mut stderr = child.take_stderr();
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(pipe) = stderr.as_mut() {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        });
        let mut stdout = Vec::new();
        if let Some(mut pipe) = child.take_pipes().1 {
            pipe.read_to_end(&mut stdout)?;
        }
        let status = child.wait()?;
        let stderr = reader.join().unwrap_or_default();
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    }

    /// Code that forks here with std instead of through `start` is refused.
    pub fn may_fork(what: &str) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("{what} is not started on Android"),
        ))
    }

    /// A child gets its standard streams only: no descriptor and no `pre_exec`.
    pub fn children_inherit_descriptors() -> bool {
        false
    }
}

#[cfg(not(target_os = "android"))]
mod arm {
    use super::*;
    use std::path::PathBuf;
    use std::process::{ChildStderr, ChildStdin, ChildStdout, ExitStatus};

    /// There is no spawn service here, so there is no such child.
    pub enum RemoteChild {}

    impl RemoteChild {
        pub fn id(&self) -> u32 {
            match *self {}
        }
        pub fn kill(&mut self) -> io::Result<()> {
            match *self {}
        }
        pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            match *self {}
        }
        pub fn wait(&mut self) -> io::Result<ExitStatus> {
            match *self {}
        }
        pub fn take_pipes(&mut self) -> (Option<ChildStdin>, Option<ChildStdout>) {
            match *self {}
        }
        pub fn take_stderr(&mut self) -> Option<ChildStderr> {
            match *self {}
        }
    }

    pub fn set_service(_: PathBuf) {}

    pub const START_ERROR_MAY_LEAVE_CHILD: bool = false;

    pub fn start(mut command: Command, io: ChildIo, private: bool) -> io::Result<ManagedChild> {
        command.stdin(io.stdin).stdout(io.stdout).stderr(io.stderr);
        hide_console(&mut command);
        if private {
            #[cfg(target_os = "linux")]
            return Ok(ManagedChild::Private(crate::supervisor::spawn_private(
                command,
            )?));
            #[cfg(not(target_os = "linux"))]
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "private child supervision is unavailable",
            ));
        }
        Ok(ManagedChild::Ordinary(command.spawn()?))
    }

    pub fn output(command: &mut Command) -> io::Result<Output> {
        hide_console(command);
        command.output()
    }

    pub fn may_fork(_: &str) -> io::Result<()> {
        Ok(())
    }

    pub fn children_inherit_descriptors() -> bool {
        true
    }
}

/// The app has no console, so each console program it started would open a window of its own.
/// With a console to share, as from a terminal, nothing changes.
pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::{Console::GetConsoleCP, Threading::CREATE_NO_WINDOW};
        // SAFETY: no arguments; it answers 0 when this process has no console.
        if unsafe { GetConsoleCP() } == 0 {
            command.creation_flags(CREATE_NO_WINDOW);
        }
    }
    #[cfg(not(windows))]
    let _ = command;
}

pub(crate) use arm::start;
pub use arm::{
    children_inherit_descriptors, may_fork, output, set_service, RemoteChild,
    START_ERROR_MAY_LEAVE_CHILD,
};

#[cfg(windows)]
#[cfg(test)]
mod console_tests {
    use crate::supervisor::{ChildIo, Io, ManagedChild};
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use windows_sys::Win32::System::Console::{GetConsoleCP, GetConsoleWindow};
    use windows_sys::Win32::System::Threading::DETACHED_PROCESS;

    const ROLE: &str = "ORIGAMI_TEST_CONSOLE";

    fn this_test_as(role: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["spawn_backend::console_tests", "--nocapture"]);
        command.env(ROLE, role);
        command
    }

    #[test]
    fn a_child_of_a_process_with_no_console_gets_no_window() {
        match std::env::var(ROLE).as_deref() {
            // SAFETY: no arguments, and the window handle is only compared with null.
            Ok("child") => unsafe {
                println!(
                    "console={} window={}",
                    GetConsoleCP() != 0,
                    !GetConsoleWindow().is_null()
                );
            },
            // Stands in for the app, which has no console.
            Ok("app") => {
                let io = ChildIo::new(Io::Null, Io::Pipe, Io::Inherit);
                let mut child = ManagedChild::spawn(this_test_as("child"), io, false).unwrap();
                let mut said = String::new();
                let mut stdout = child.take_pipes().1.unwrap();
                stdout.read_to_string(&mut said).unwrap();
                child.wait().unwrap();
                println!("{said}");
            }
            _ => {
                let app = this_test_as("app")
                    .creation_flags(DETACHED_PROCESS)
                    .output()
                    .unwrap();
                let said = String::from_utf8_lossy(&app.stdout);
                assert!(said.contains("console=true window=false"), "{said}");
            }
        }
    }
}
