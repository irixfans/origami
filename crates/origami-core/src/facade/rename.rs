//! Rename as the apps call it: what its dialog says, what is wrong with a
//! typed name, and the work itself.

use super::core::{left_running, Core};
use super::error::{CoreError, CoreResult, ErrorKind};
use super::event::EventKind;
use super::machine::MachineState;
use crate::clone::{new_name_problem, rename_warning};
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
}
