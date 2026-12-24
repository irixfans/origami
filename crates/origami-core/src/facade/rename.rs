//! Rename and clone as the apps call them: what their dialog says, what is
//! wrong with a typed name, and the work itself.

use super::core::{left_running, Core};
use super::error::{CoreError, CoreResult, ErrorKind};
use super::event::EventKind;
use super::machine::MachineState;
use super::operation::Operation;
use crate::clone::{clone_machine_with, copy_name, new_name_problem, rename_warning, CloneOptions};
use crate::report::Kind;
use origami_machine::MachineFile;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// What the dialog that asks for a machine's new name shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameDialog {
    pub title: String,
    /// The button that goes ahead.
    pub confirm: String,
    /// What the name field starts with.
    pub name: String,
    /// What the person should know first, under the field.
    pub note: Option<String>,
}

fn clone_note(file: &MachineFile) -> String {
    let mut note = "The clone gets its own disks, machine ID and Ethernet address. Software licensed to this machine's host ID, such as Flame, will not run in it.".to_string();
    if !file.network.forward.is_empty() {
        note.push_str(" It has no port forwards, which two machines cannot share.");
    }
    if file.network.mode == "tap" || file.network.mode == "vmnet" {
        note.push_str(
            " IRIX in the clone keeps the same name and IP address: change them before running both.",
        );
    }
    if !file.share.is_empty() {
        let bridged = matches!(file.network.mode.as_str(), "tap" | "vmnet");
        note.push_str(if bridged {
            " It has no shared folders: each machine needs its own address for them."
        } else {
            " Both machines use the same shared folders."
        });
    }
    note
}

/// A library entry whose machine is stopped.
struct Stopped {
    entry: PathBuf,
    target: PathBuf,
    name: String,
}

impl Core {
    fn stopped(&self, key: &str, action: &str) -> CoreResult<Stopped> {
        let (entry, target, removed) = self.removal(key)?;
        let name = removed.name;
        let held = self
            .inner
            .machines
            .lock()
            .unwrap()
            .get(&target)
            .map(|m| m.view().state);
        let idle = matches!(
            held,
            None | Some(MachineState::NotRunning | MachineState::Exited)
        );
        if !idle || left_running(&target) {
            return Err(CoreError::new(
                ErrorKind::Busy,
                format!("{name} is running. Power off to {action} it."),
            ));
        }
        Ok(Stopped {
            entry,
            target,
            name,
        })
    }

    /// The Rename dialog for the stopped machine at `key`.
    pub fn rename_dialog(&self, key: &str) -> CoreResult<NameDialog> {
        let machine = self.stopped(key, "rename")?;
        Ok(NameDialog {
            title: format!("Rename {}", machine.name),
            confirm: "Rename".into(),
            note: rename_warning(&machine.entry),
            name: machine.name,
        })
    }

    /// The Clone dialog for the stopped machine at `key`.
    pub fn clone_dialog(&self, key: &str) -> CoreResult<NameDialog> {
        let machine = self.stopped(key, "clone")?;
        let file = origami_machine::read_machine(&machine.target).map_err(CoreError::machine)?;
        Ok(NameDialog {
            title: format!("Clone {}", machine.name),
            confirm: "Clone".into(),
            name: copy_name(&self.root(), &machine.name),
            note: Some(clone_note(&file)),
        })
    }

    /// Why `name` cannot be the new name of the machine at `key`, as typed.
    pub fn rename_problem(&self, key: &str, name: &str) -> Option<String> {
        let (entry, ..) = self.removal(key).ok()?;
        let name = name.trim();
        (entry.file_name().is_none_or(|old| old != name))
            .then(|| new_name_problem(&self.root(), name, Some(&entry)))
            .flatten()
    }

    /// Whether the dialog's button goes ahead: `name`, as typed, is a usable
    /// name the machine does not have already.
    pub fn can_rename(&self, key: &str, name: &str) -> bool {
        let Ok((entry, ..)) = self.removal(key) else {
            return false;
        };
        entry.file_name().is_some_and(|old| old != name.trim())
            && self.rename_problem(key, name).is_none()
    }

    /// Why `name` cannot be the name of a clone, as typed.
    pub fn clone_problem(&self, name: &str) -> Option<String> {
        new_name_problem(&self.root(), name.trim(), None)
    }

    /// Rename the stopped machine at `key`, and return its new key. Handles to
    /// the old key are dead. Quick: the folder moves, nothing is copied.
    pub fn rename_machine(&self, key: &str, name: &str) -> CoreResult<String> {
        let name = name.trim();
        let machine = self.stopped(key, "rename")?;
        if let Some(problem) = self.rename_problem(key, name) {
            return Err(CoreError::new(ErrorKind::Invalid, problem));
        }
        let old_key = machine.target.to_string_lossy().into_owned();
        self.while_no_install(&old_key, || {
            let mut machines = self.inner.machines.lock().unwrap();
            let rename = || crate::rename_machine(&machine.entry, name).map_err(CoreError::machine);
            let renamed = match machines.get(&machine.target) {
                Some(held) if machine.entry.file_name().is_some_and(|old| old != name) => {
                    held.while_stopped(rename)?
                }
                _ => rename()?,
            };
            let new_key = dunce::canonicalize(&renamed).unwrap_or(renamed);
            machines.remove(&machine.target);
            self.inner.machine_epoch.fetch_add(1, Ordering::Relaxed);
            self.inner.slot.raise(&[EventKind::Library]);
            Ok(new_key.to_string_lossy().into_owned())
        })
    }

    /// Clone the stopped machine at `key` as `name`; the finished operation's
    /// `result_machine` is the clone's key. A failed one leaves nothing.
    pub fn clone_machine(&self, key: &str, name: &str) -> CoreResult<Operation> {
        let name = name.trim().to_string();
        let machine = self.stopped(key, "clone")?;
        if let Some(problem) = self.clone_problem(&name) {
            return Err(CoreError::new(ErrorKind::Invalid, problem));
        }
        let engine = self.engine_of(&machine.target);
        let destination = self.root().join(&name);
        let title = format!("Cloning {}", machine.name);
        let slot = self.inner.slot.clone();
        let library = slot.clone();
        Ok(self
            .inner
            .operation(&title.clone(), None, true, slot, move |control| {
                control.progress(format!("{title}…"));
                let options = CloneOptions {
                    keep_mac: false,
                    progress: &|done, total| {
                        control.fraction(done as f32 / total.max(1) as f32);
                        control.progress(format!("{title}…"));
                    },
                    cancelled: &|| control.is_cancelled(),
                };
                let report =
                    clone_machine_with(engine.as_ref(), &machine.target, &destination, &options)
                        .map_err(|error| {
                            if control.is_cancelled() {
                                CoreError::new(ErrorKind::Cancelled, "the clone was cancelled")
                            } else {
                                CoreError::machine(error)
                            }
                        })?;
                let dropped: Vec<_> = report
                    .lines
                    .iter()
                    .filter(|line| line.kind == Kind::Note)
                    .map(|line| line.text.as_str())
                    .collect();
                if !dropped.is_empty() {
                    control.notice(dropped.join("\n\n"));
                }
                library.raise(&[EventKind::Library]);
                let key = dunce::canonicalize(&destination).unwrap_or(destination);
                Ok(Some(key.to_string_lossy().into_owned()))
            }))
    }

    /// The engine the machine's file names, else the first.
    fn engine_of(&self, dir: &std::path::Path) -> std::sync::Arc<dyn origami_engine::Engine> {
        let named = origami_machine::read_machine(dir)
            .ok()
            .map(|file| file.engine.id);
        self.inner
            .engines
            .iter()
            .find(|e| Some(e.info().id) == named)
            .unwrap_or(&self.inner.engines[0])
            .clone()
    }
}
