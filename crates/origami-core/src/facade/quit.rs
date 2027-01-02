//! What quitting asks, waits for and stops. The apps only show the answer.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::machine::StopFacts;
use super::{
    power_off_progress, saving_notice, Core, CoreResult, ErrorKind, Machine, MachineState, StopKind,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuitMachine {
    pub key: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuitStep {
    /// These are up: keep them running, power them off, or cancel.
    Ask { machines: Vec<QuitMachine> },
    /// A power off of these stopped making progress: force quit them, or cancel.
    Stuck { machines: Vec<QuitMachine> },
    /// Show `text`, with Keep Origami open.
    Wait { text: String },
    /// Quit now.
    Quit,
    /// Nothing to show.
    Stay,
}

/// The one quit of a core. It outlives a Cancel, to report a power off that stalls later.
#[derive(Default)]
pub(super) struct QuitSession {
    open: bool,
    /// A question is out, so nothing else is asked until it is answered.
    asking: bool,
    /// Counts the answers, to notice one given while the machines were read.
    answers: u64,
    kept: HashSet<String>,
    /// The power offs this quit waits for, by machine key.
    watched: HashMap<String, Watched>,
}

struct Watched {
    /// Which of the machine's stops, so that a later one is not mistaken for it.
    stop: u64,
    /// Its stall has been asked about.
    told: bool,
}

struct Up {
    machine: QuitMachine,
    facts: StopFacts,
}

impl QuitSession {
    fn step(&mut self, up: Vec<Up>) -> QuitStep {
        // Another step may have asked meanwhile.
        if self.asking {
            return QuitStep::Stay;
        }
        self.watched.retain(|key, watched| {
            up.iter()
                .any(|m| m.machine.key == *key && m.facts.stop == watched.stop)
        });
        if self.open {
            for m in up.iter().filter(|m| m.facts.going) {
                let stop = m.facts.stop;
                let watched = Watched { stop, told: false };
                self.watched.entry(m.machine.key.clone()).or_insert(watched);
            }
        }
        // A slow Shut down it saw is still waited for while the app asks about it.
        let watched = &self.watched;
        let waiting =
            |m: &Up| m.facts.going || (m.facts.slow && watched.contains_key(&m.machine.key));
        let waiting: HashSet<String> = up
            .iter()
            .filter(|m| waiting(m))
            .map(|m| m.machine.key.clone())
            .collect();
        let mut stuck = Vec::new();
        for m in up.iter().filter(|m| !m.facts.going && m.facts.gave_up) {
            if let Some(watched) = self.watched.get_mut(&m.machine.key) {
                if !watched.told {
                    watched.told = true;
                    stuck.push(m.machine.clone());
                }
            }
        }
        if !stuck.is_empty() {
            self.asking = true;
            return QuitStep::Stuck { machines: stuck };
        }
        if !self.open {
            return QuitStep::Stay;
        }
        let ask: Vec<_> = up
            .iter()
            .filter(|m| !waiting.contains(&m.machine.key) && !self.kept.contains(&m.machine.key))
            .map(|m| m.machine.clone())
            .collect();
        if !ask.is_empty() {
            self.asking = true;
            return QuitStep::Ask { machines: ask };
        }
        let going: Vec<_> = up
            .iter()
            .filter(|m| waiting.contains(&m.machine.key))
            .collect();
        if going.is_empty() {
            self.open = false;
            self.watched.clear();
            return QuitStep::Quit;
        }
        let names = |saving: bool| -> Vec<String> {
            let of = going.iter().filter(|m| m.facts.saving || !saving);
            of.map(|m| m.machine.name.clone()).collect()
        };
        let saving = names(true);
        let text = if saving.is_empty() {
            let forced = going.iter().all(|m| m.facts.forced);
            power_off_progress(&names(false).join(", "), forced)
        } else {
            saving_notice(&saving)
        };
        QuitStep::Wait { text }
    }
}

impl Core {
    /// Start quitting. False while a quit is already asking or waiting.
    pub fn quit_begin(&self) -> bool {
        let mut quit = self.inner.quit.lock().unwrap();
        if quit.open || quit.asking {
            return false;
        }
        quit.open = true;
        quit.answers += 1;
        quit.kept.clear();
        // The first step adds back every machine still going down.
        quit.watched.clear();
        true
    }

    /// What to show now. Call it after `quit_begin`, each answer, and each State
    /// or Operation event. Not for a UI thread.
    ///
    /// An app that gets `Ask` or `Stuck` must answer: no quit goes on until it does.
    pub fn quit_step(&self) -> QuitStep {
        loop {
            let answers = {
                let quit = self.inner.quit.lock().unwrap();
                if quit.asking || (!quit.open && quit.watched.is_empty()) {
                    return QuitStep::Stay;
                }
                quit.answers
            };
            // Reads every machine's files, so not under the lock an answer takes.
            let up = self.machines_up();
            #[cfg(test)]
            if let Some(hook) = self.inner.quit_test_hook.lock().unwrap().take() {
                hook();
            }
            let mut quit = self.inner.quit.lock().unwrap();
            if quit.answers == answers {
                return quit.step(up);
            }
        }
    }

    /// Answer to `Ask`: leave these running.
    pub fn quit_keep_running(&self, keys: &[String]) {
        let mut quit = self.inner.quit.lock().unwrap();
        quit.asking = false;
        quit.answers += 1;
        quit.kept.extend(keys.iter().cloned());
    }

    /// Answer to `Ask`: power these off, all at once. An error says why one
    /// could not be asked, and ends the quit.
    pub fn quit_power_off(&self, keys: &[String]) -> CoreResult<()> {
        let mut quit = self.inner.quit.lock().unwrap();
        quit.asking = false;
        quit.answers += 1;
        let mut result = Ok(());
        for key in keys {
            result = result.and(self.stop_for_quit(&mut quit, key, StopKind::Clean));
        }
        quit.open &= result.is_ok();
        result
    }

    /// Answer to `Stuck`: force quit these; any other key is ignored.
    pub fn quit_force(&self, keys: &[String]) -> CoreResult<()> {
        let mut quit = self.inner.quit.lock().unwrap();
        quit.asking = false;
        quit.answers += 1;
        let mut result = Ok(());
        for key in keys {
            let Some(watched) = quit.watched.get(key).filter(|watched| watched.told) else {
                continue;
            };
            // Not a run started since the question.
            let now = self.open_machine(key).map(|m| m.stop_facts().stop);
            if now.is_ok_and(|stop| stop != watched.stop) {
                continue;
            }
            result = result.and(self.stop_for_quit(&mut quit, key, StopKind::Force));
        }
        quit.open &= result.is_ok();
        result
    }

    /// Cancel, or Keep Origami open. Power offs under way carry on.
    pub fn quit_cancel(&self) {
        let mut quit = self.inner.quit.lock().unwrap();
        quit.open = false;
        quit.asking = false;
        quit.answers += 1;
        quit.kept.clear();
    }

    /// Whether the quit is the one to ask about this machine's failed stop, so
    /// the app's own question stays quiet. Never for a slow Shut down.
    pub fn quit_owns(&self, key: &str) -> bool {
        let (open, watched) = {
            let quit = self.inner.quit.lock().unwrap();
            (quit.open, quit.watched.get(key).map(|watched| watched.stop))
        };
        let opened = self.inner.machines.lock().unwrap();
        let facts = opened.get(Path::new(key)).map(Machine::stop_facts);
        facts.map_or(open, |facts| {
            !facts.slow && (open || watched == Some(facts.stop))
        })
    }

    fn stop_for_quit(&self, quit: &mut QuitSession, key: &str, how: StopKind) -> CoreResult<()> {
        let machine = self.open_machine(key)?;
        if let Err(error) = machine.stop(how) {
            // One that ended or is already stopping needs no reason.
            if error.kind != ErrorKind::NotRunning && !machine.stop_facts().going {
                return Err(error);
            }
        }
        let stop = machine.stop_facts().stop;
        let watched = Watched { stop, told: false };
        quit.watched.insert(key.to_owned(), watched);
        Ok(())
    }

    /// Every machine that is up, by name: those opened here, and those left running.
    fn machines_up(&self) -> Vec<Up> {
        let opened: Vec<Machine> = {
            let machines = self.inner.machines.lock().unwrap();
            machines.values().cloned().collect()
        };
        // Stops are read before states: one ending in between must not look like a machine to ask about.
        let opened: Vec<(Machine, StopFacts)> = opened
            .into_iter()
            .map(|machine| {
                let facts = machine.stop_facts();
                (machine, facts)
            })
            .collect();
        #[cfg(test)]
        if let Some(hook) = self.inner.quit_read_test_hook.lock().unwrap().take() {
            hook();
        }
        let up = |(machine, facts): &(Machine, StopFacts)| Up {
            machine: QuitMachine {
                key: machine.key().to_owned(),
                name: machine.name().to_owned(),
            },
            facts: *facts,
        };
        let mut out: Vec<Up> = opened
            .iter()
            .filter(|(machine, _)| {
                matches!(
                    machine.view().state,
                    MachineState::Starting
                        | MachineState::Running
                        | MachineState::Paused
                        | MachineState::Stopping
                )
            })
            .map(up)
            .collect();
        for summary in self.list_machines().unwrap_or_default() {
            if summary.state != MachineState::LeftRunning
                || out.iter().any(|m| m.machine.key == summary.key)
            {
                continue;
            }
            out.push(match opened.iter().find(|(m, _)| m.key() == summary.key) {
                Some(found) => up(found),
                None => Up {
                    machine: QuitMachine {
                        key: summary.key,
                        name: summary.name,
                    },
                    facts: StopFacts::default(),
                },
            });
        }
        out.sort_by(|a, b| a.machine.name.cmp(&b.machine.name));
        out
    }
}
