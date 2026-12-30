//! The New machine form's rules, so every shell asks the core whether Create
//! may be pressed and what is wrong with each field.

use super::core::{FirmwareSource, OfferingSummary};
use super::disks::{disk_options_for, DiskChoice, DiskOption};
use super::{Core, CoreResult, UiString};

/// What the person has chosen so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMachineForm {
    /// The chosen configuration and its engine.
    pub offering: Option<(String, String)>,
    pub name: String,
    /// The memory per node, or the configuration's default.
    pub memory_mib: Option<u32>,
    pub disk: DiskChoice,
    /// Whether a ready-made disk is chosen and loaded.
    pub ready_chosen: bool,
    /// Whether a disk image file is chosen.
    pub image_chosen: bool,
    /// Whether a boot PROM file is chosen.
    pub firmware_chosen: bool,
    /// Whether the catalogue offers a ready-made disk for this machine.
    pub ready_available: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormField {
    Offering,
    Name,
    Memory,
    Disk,
    Firmware,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormProblemKind {
    Missing,
    Invalid,
    NameTaken,
    NotOffered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormProblem {
    pub field: FormField,
    pub kind: FormProblemKind,
    pub message: String,
}

/// A disk choice with whether this host offers it, and why not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskChoiceState {
    pub option: DiskOption,
    pub offered: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMachineCheck {
    pub problems: Vec<FormProblem>,
    pub disks: Vec<DiskChoiceState>,
    /// Whether Create may be pressed: no field has a problem.
    pub can_create: bool,
}

impl Core {
    /// A starting name for a selection. Create reserves the chosen name independently.
    pub fn suggested_machine_name(&self, model: &str) -> String {
        // QEMU's id for the Altix 3300; the apps show the SGI name.
        let model = if model == "altix3000" {
            "altix3300"
        } else {
            model
        };
        if self.machine_name_problem(model).is_none() {
            return model.to_owned();
        }
        let root = self.root();
        let entries = std::fs::read_dir(root).map_or(0, |entries| entries.count());
        (2..=entries.saturating_add(2))
            .map(|n| format!("{model}-{n}"))
            .find(|name| self.machine_name_problem(name).is_none())
            .unwrap_or_else(|| model.to_owned())
    }

    /// Check the form against the host's rules. Reads the library folder and
    /// the catalogue: off the UI thread.
    pub fn check_new_machine(&self, form: &NewMachineForm) -> CoreResult<NewMachineCheck> {
        let profile = self.inner.config.profile;
        let mut problems = Vec::new();
        let mut problem = |field, kind, message: &str| {
            problems.push(FormProblem {
                field,
                kind,
                message: message.into(),
            })
        };
        let catalogue = self.catalogue()?;
        let offering: Option<&OfferingSummary> = form.offering.as_ref().and_then(|(id, engine)| {
            catalogue
                .iter()
                .find(|o| o.id == *id && o.engine == *engine)
        });
        if offering.is_none() {
            problem(
                FormField::Offering,
                FormProblemKind::Missing,
                "Choose a machine.",
            );
        }
        match self.machine_name_problem(&form.name) {
            None => {}
            Some(message) if super::core::name_problem(&form.name, cfg!(windows)).is_some() => {
                problem(FormField::Name, FormProblemKind::Invalid, &message)
            }
            Some(message) => problem(FormField::Name, FormProblemKind::NameTaken, &message),
        }
        if let Some(offering) = offering {
            let mib = form.memory_mib.unwrap_or(offering.memory_default_mib);
            match offering.memory_choices.iter().find(|c| c.mib == mib) {
                Some(choice) if choice.allowed => {}
                Some(choice) => problem(
                    FormField::Memory,
                    FormProblemKind::NotOffered,
                    choice
                        .problem
                        .as_deref()
                        .unwrap_or("This memory size is not available."),
                ),
                None => problem(
                    FormField::Memory,
                    FormProblemKind::Invalid,
                    "This machine does not take that memory size.",
                ),
            }
        }
        let runs_irix = offering.is_none_or(|o| o.runs_irix);
        let disks: Vec<DiskChoiceState> = disk_options_for(form.ready_available, runs_irix)
            .into_iter()
            .map(|option| {
                let offered = !(option.choice == DiskChoice::Install && profile.media_copied_in);
                DiskChoiceState {
                    offered,
                    reason: (!offered).then(|| {
                        "Installing IRIX from discs is not available on this device.".into()
                    }),
                    option,
                }
            })
            .collect();
        let chosen = disks.iter().find(|d| d.option.choice == form.disk);
        let ready = match form.disk {
            DiskChoice::Ready => form.ready_chosen,
            DiskChoice::Image => form.image_chosen,
            DiskChoice::NoDisk | DiskChoice::Install | DiskChoice::Empty => true,
        };
        match chosen {
            Some(d) if !d.offered => problem(
                FormField::Disk,
                FormProblemKind::NotOffered,
                d.reason.as_deref().unwrap_or_default(),
            ),
            None => problem(FormField::Disk, FormProblemKind::Invalid, "Choose a disk."),
            Some(_) if !ready => {
                problem(FormField::Disk, FormProblemKind::Missing, "Choose a disk.")
            }
            Some(_) => {}
        }
        if let Some(offering) = offering {
            if offering.firmware == FirmwareSource::UserSupplied
                && form.disk != DiskChoice::Install
                && !form.firmware_chosen
            {
                problem(
                    FormField::Firmware,
                    FormProblemKind::Missing,
                    "Choose the firmware file.",
                );
            }
        }
        Ok(NewMachineCheck {
            can_create: problems.is_empty(),
            problems,
            disks,
        })
    }
}

/// The note for a machine with no screen. Only the Linux machines lack IRIX.
pub(super) fn screen_note(has_display: bool, runs_irix: bool, not_yet: bool) -> Option<String> {
    let text = if not_yet {
        UiString::ThisMachineHasNoScreenInOrigamiYet
    } else {
        UiString::ThisMachineHasNoScreen
    };
    let mut note = text.text().to_owned();
    if !runs_irix {
        note = format!("{note} {}", UiString::ItRunsLinuxNotIrix.text());
    }
    (!has_display).then_some(note)
}

pub(super) fn machine_family(product: &str) -> &'static str {
    match product {
        "indigo" | "indy" | "indigo2" | "indigo2-ip28" => "Indy and Indigo2",
        "o2" | "o2plus" | "octane" | "octane2" => "O2 and Octane",
        "fuel" | "tezro" | "tezro-rack" => "Fuel and Tezro",
        product if product.starts_with("altix") || product == "prism" => "Altix and Prism (Linux)",
        "visws320" | "visws540" => "Visual Workstation (Windows)",
        product if product.starts_with("origin") => "Origin servers",
        product if product.starts_with("onyx") => "Onyx graphics systems",
        _ => "Other machines",
    }
}

#[cfg(test)]
mod tests {
    use super::screen_note;

    #[test]
    fn a_machine_with_no_screen_says_so_and_a_linux_one_says_why() {
        let vocabulary = origami_machine::vocabulary::get();
        let note = |product, has_display| {
            let not_yet = vocabulary.screen_not_yet(product);
            screen_note(has_display, vocabulary.runs_irix(product), not_yet)
        };
        for altix in ["altix330", "altix350", "altix3000", "altix3700bx2"] {
            assert_eq!(
                note(altix, false).as_deref(),
                Some("This machine has no screen. It runs Linux, not IRIX.")
            );
        }
        assert_eq!(
            note("prism", false).as_deref(),
            Some("This machine has no screen in Origami yet. It runs Linux, not IRIX.")
        );
        assert_eq!(
            note("origin200", false).as_deref(),
            Some("This machine has no screen.")
        );
        assert_eq!(note("octane2", true), None);
    }
}
