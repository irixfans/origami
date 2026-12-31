//! The New machine form's rules, so every shell asks the core whether Create
//! may be pressed and what is wrong with each field.

use super::core::{FirmwareSource, OfferingSummary};
use super::disks::{disk_options_for, DiskChoice, DiskOption};
use super::{Core, CoreResult, UiString};
use origami_machine::vocabulary;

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

/// What [`model_choice`] reads of a catalogue entry.
#[derive(Clone, Copy, Debug)]
pub struct Listed<'a> {
    pub id: &'a str,
    pub engine: &'a str,
    pub product: &'a str,
    pub processor: &'a str,
    pub nodes: u32,
    pub cpus: u32,
    /// Why this host cannot run it at any memory size; see [`host_problem`].
    pub problem: Option<&'a str>,
}

impl<'a> From<&'a OfferingSummary> for Listed<'a> {
    fn from(o: &'a OfferingSummary) -> Self {
        let choices = o.memory_choices.iter();
        Listed {
            id: &o.id,
            engine: &o.engine,
            product: &o.product,
            processor: &o.processor,
            nodes: o.nodes,
            cpus: o.cpus,
            problem: host_problem(choices.map(|c| (c.allowed, c.problem.as_deref()))),
        }
    }
}

/// From each memory size's `(allowed, problem)`: none while any size runs.
pub fn host_problem<'a>(choices: impl Iterator<Item = (bool, Option<&'a str>)>) -> Option<&'a str> {
    let mut first = None;
    for (allowed, problem) in choices {
        if allowed {
            return None;
        }
        first = first.or(problem);
    }
    first
}

/// What a model's menus are set to; all none as the model is picked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelWanted {
    pub processor: Option<String>,
    pub cpus: Option<u32>,
    pub engine: Option<String>,
    /// The configuration picked from the Model menu, or in use now. It is kept
    /// while it matches the three above.
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuChoice {
    pub cpus: u32,
    /// Why this host cannot run that many; grey it where set.
    pub problem: Option<String>,
}

/// The configuration to use and what each menu holds. The menus are set to the
/// configuration's own processor, CPUs and engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelChoice {
    /// An index into the catalogue given.
    pub offering: usize,
    /// Such as `1 CPU · R10000 195 MHz · QEMU`.
    pub line: String,
    /// The line for a screen reader, with commas.
    pub spoken: String,
    pub processors: Vec<String>,
    /// The counts the chosen processor comes with.
    pub cpus: Vec<CpuChoice>,
    /// The engines for the chosen processor and CPUs.
    pub engines: Vec<String>,
    /// Every configuration of the model, for the Model menu.
    pub configurations: Vec<usize>,
}

/// Choose `model`'s configuration, keeping what is wanted while it exists and
/// runs. `ready` holds `engine:id` of those with a ready-made disk.
pub fn model_choice(
    catalogue: &[Listed<'_>],
    model: &str,
    wanted: &ModelWanted,
    ready: &[String],
) -> Option<ModelChoice> {
    let configurations: Vec<usize> = (0..catalogue.len())
        .filter(|&i| catalogue[i].product == model)
        .collect();
    let names = vocabulary::get();
    let fits = |i: &usize| catalogue[*i].problem.is_none();
    // The vocabulary lists processors by family and then speed.
    let order = |name: &str| {
        let mut all = names.processors.iter();
        all.position(|p| names.processor_name(&p.id).as_deref() == Some(name))
            .unwrap_or(usize::MAX)
    };
    // The starter is what `origami create` makes of the product.
    let starts = |c: &Listed| {
        names.starters.iter().any(|s| {
            s.product == model
                && s.engine.as_deref().is_none_or(|e| e == c.engine)
                && names.processor_name(&s.processor).as_deref() == Some(c.processor)
        })
    };

    let kept = wanted.id.as_deref().and_then(|id| {
        configurations.iter().copied().find(|&i| {
            let c = &catalogue[i];
            c.id == id
                && wanted.processor.as_deref().is_none_or(|p| p == c.processor)
                && wanted.cpus.is_none_or(|n| n == c.cpus)
                && wanted.engine.as_deref().is_none_or(|e| e == c.engine)
        })
    });

    let mut set = configurations.clone();
    let has_processor = wanted
        .processor
        .as_deref()
        .is_some_and(|p| set.iter().any(|&i| catalogue[i].processor == p));
    if has_processor {
        set.retain(|&i| Some(catalogue[i].processor) == wanted.processor.as_deref());
    }
    let narrow = |set: &mut Vec<usize>, matches: &dyn Fn(&Listed) -> bool| {
        let left: Vec<usize> = set
            .iter()
            .copied()
            .filter(|&i| matches(&catalogue[i]))
            .collect();
        if left.iter().any(fits) || (!left.is_empty() && !set.iter().any(fits)) {
            *set = left;
        }
    };
    if let Some(cpus) = wanted.cpus {
        narrow(&mut set, &|c| c.cpus == cpus);
    }
    // Under a chosen processor the CPUs are settled before the engine.
    if has_processor {
        let fewest = set.iter().min_by_key(|i| (!fits(i), catalogue[**i].cpus));
        if let Some(cpus) = fewest.map(|&i| catalogue[i].cpus) {
            set.retain(|&i| catalogue[i].cpus == cpus);
        }
    }
    if let Some(engine) = wanted.engine.as_deref() {
        narrow(&mut set, &|c| c.engine == engine);
    }

    let offering = kept.or_else(|| {
        set.iter().copied().min_by_key(|i| {
            let c = &catalogue[*i];
            let disk = ready.contains(&format!("{}:{}", c.engine, c.id));
            let tie = (!starts(c), !disk, order(c.processor), c.nodes);
            (!fits(i), c.engine != "qemu", c.cpus, tie)
        })
    })?;
    let chosen = &catalogue[offering];

    let model_entries = configurations.iter().map(|&i| &catalogue[i]);
    let mut processors: Vec<&str> = model_entries.clone().map(|c| c.processor).collect();
    processors.sort_by_key(|p| (order(p), *p));
    processors.dedup();

    let same_processor = model_entries.filter(|c| c.processor == chosen.processor);
    let mut counts: Vec<u32> = same_processor.clone().map(|c| c.cpus).collect();
    counts.sort_unstable();
    counts.dedup();
    let cpus = counts
        .into_iter()
        .map(|cpus| {
            let of_count = same_processor.clone().filter(|c| c.cpus == cpus);
            let problem = host_problem(of_count.map(|c| (c.problem.is_none(), c.problem)));
            CpuChoice {
                cpus,
                problem: problem.map(str::to_owned),
            }
        })
        .collect();

    // An engine that cannot run this size is left out while another can.
    let of_size = same_processor.filter(|c| c.cpus == chosen.cpus);
    let runs_somewhere = of_size.clone().any(|c| c.problem.is_none());
    let mut engines: Vec<&str> = of_size
        .filter(|c| c.problem.is_none() || !runs_somewhere)
        .map(|c| c.engine)
        .collect();
    engines.sort_by_key(|e| (*e != "qemu", *e));
    engines.dedup();

    // The cache size stays in the menu.
    let short = chosen.processor.split(',').next().unwrap_or_default();
    let count = match chosen.cpus {
        1 => "1 CPU".to_owned(),
        n => format!("{n} CPUs"),
    };
    let parts = [
        count,
        short.to_owned(),
        super::labels::component_name(chosen.engine),
    ];

    Some(ModelChoice {
        offering,
        line: parts.join(" · "),
        spoken: parts.join(", "),
        processors: processors.into_iter().map(str::to_owned).collect(),
        cpus,
        engines: engines.into_iter().map(str::to_owned).collect(),
        configurations,
    })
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
    use super::*;
    use origami_engine::fake::FakeEngine;
    use std::collections::BTreeSet;
    use std::sync::Arc;

    fn listed<'a>(engine: &'a str, id: &'a str, processor: &'a str, cpus: u32) -> Listed<'a> {
        Listed {
            id,
            engine,
            product: "octane2",
            processor,
            nodes: 1,
            cpus,
            problem: None,
        }
    }

    const R10K: &str = "R10000 195 MHz, 1 MB cache";
    const R12K: &str = "R12000 360 MHz, 2 MB cache";
    const R14K: &str = "R14000 600 MHz, 2 MB cache";

    fn choose(catalogue: &[Listed], wanted: ModelWanted, ready: &[&str]) -> (usize, ModelChoice) {
        let ready: Vec<String> = ready.iter().map(|r| r.to_string()).collect();
        let choice = model_choice(catalogue, "octane2", &wanted, &ready).unwrap();
        (choice.offering, choice)
    }

    fn wanted(processor: &str, cpus: u32, engine: &str) -> ModelWanted {
        ModelWanted {
            processor: Some(processor.into()),
            cpus: Some(cpus),
            engine: Some(engine.into()),
            id: None,
        }
    }

    #[test]
    fn a_model_starts_on_qemu_with_the_fewest_cpus_that_run_here() {
        let mut catalogue = [
            listed("iris", "a", R10K, 1),
            listed("qemu", "b", R12K, 2),
            listed("qemu", "c", R12K, 1),
        ];
        let opening = || ModelWanted::default();
        assert_eq!(choose(&catalogue, opening(), &[]).0, 2);
        catalogue[2].problem = Some("too big");
        assert_eq!(choose(&catalogue, opening(), &[]).0, 1);
        // Nothing on QEMU runs, so the engine that does.
        catalogue[1].problem = Some("too big");
        assert_eq!(choose(&catalogue, opening(), &[]).0, 0);
    }

    #[test]
    fn between_processors_the_starter_then_a_ready_disk() {
        let mut catalogue = [
            listed("qemu", "a", R14K, 1),
            listed("qemu", "b", R12K, 1),
            listed("qemu", "c", R10K, 1),
        ];
        // octane2's QEMU starter is an R12000.
        let opening = ModelWanted::default;
        assert_eq!(choose(&catalogue, opening(), &["qemu:a"]).0, 1);
        catalogue[1].processor = "R12000 400 MHz, 2 MB cache";
        assert_eq!(choose(&catalogue, opening(), &["qemu:a"]).0, 0);
        assert_eq!(choose(&catalogue, opening(), &[]).0, 2);
    }

    #[test]
    fn the_fewest_node_boards_unless_the_model_menu_picked_another() {
        let mut catalogue = [
            listed("qemu", "split", R12K, 2),
            listed("qemu", "one", R12K, 2),
            listed("iris", "one", R12K, 2),
            listed("iris", "split", R12K, 2),
        ];
        catalogue[0].nodes = 2;
        catalogue[3].nodes = 2;
        assert_eq!(choose(&catalogue, ModelWanted::default(), &[]).0, 1);
        let picked = ModelWanted {
            id: Some("split".into()),
            ..wanted(R12K, 2, "qemu")
        };
        assert_eq!(choose(&catalogue, picked.clone(), &[]).0, 0);
        // The other engine makes it too.
        let engine = Some("iris".into());
        assert_eq!(
            choose(&catalogue, ModelWanted { engine, ..picked }, &[]).0,
            3
        );
    }

    #[test]
    fn a_later_choice_moves_only_where_it_is_no_longer_possible() {
        let mut catalogue = [
            listed("qemu", "a", R10K, 1),
            listed("qemu", "b", R10K, 2),
            listed("iris", "b", R10K, 2),
            listed("iris", "c", R12K, 1),
            listed("qemu", "d", R12K, 4),
            listed("qemu", "e", R14K, 2),
            listed("iris", "e", R14K, 2),
        ];
        let (at, choice) = choose(&catalogue, wanted(R14K, 2, "iris"), &[]);
        assert_eq!(at, 6);
        assert_eq!(choice.spoken, "2 CPUs, R14000 600 MHz, Iris");
        // R12000 has no 2 CPUs: its fewest, on the engine that has them.
        let (at, choice) = choose(&catalogue, wanted(R12K, 2, "qemu"), &[]);
        assert_eq!(at, 3);
        assert_eq!(choice.engines, ["iris"]);
        assert_eq!(choice.line, "1 CPU · R12000 360 MHz · Iris");
        assert_eq!(choice.processors, [R10K, R12K, R14K]);
        assert_eq!(choice.configurations, [0, 1, 2, 3, 4, 5, 6]);
        // One CPU is QEMU only, so the engine moves.
        assert_eq!(choose(&catalogue, wanted(R10K, 1, "iris"), &[]).0, 0);
        // An engine that cannot run the size here is not offered.
        catalogue[1].problem = Some("too big");
        let (at, choice) = choose(&catalogue, wanted(R10K, 2, "qemu"), &[]);
        assert_eq!((at, choice.engines), (2, vec!["iris".to_owned()]));
        // A count that does not run here is listed with why, and not taken.
        catalogue[2].problem = Some("too big");
        let (at, choice) = choose(&catalogue, wanted(R10K, 2, "qemu"), &[]);
        assert_eq!(at, 0);
        assert_eq!(choice.cpus[1].problem.as_deref(), Some("too big"));
        assert_eq!(choice.cpus[0].problem, None);
    }

    /// The fixture's QEMU machines, and an Iris that makes every other one.
    fn catalogue() -> Vec<OfferingSummary> {
        let reply = include_str!("../../../../tests/fixtures/describe-mips64.json");
        let engines = [("qemu", 1), ("iris", 2)].map(|(id, every)| {
            let engine = FakeEngine::second(id, |machines| {
                let reply = serde_json::from_str(reply).unwrap();
                *machines = origami_engine::Description::read(id, reply).unwrap();
                let mut n = 0;
                machines.builds.retain(|_| {
                    n += 1;
                    n % every == 0
                });
            });
            Arc::new(engine) as Arc<dyn origami_engine::Engine>
        });
        let root = tempfile::tempdir().unwrap();
        let config = super::super::Config::new(root.path());
        let core = Core::new(config, engines.into(), None).unwrap();
        core.catalogue().unwrap()
    }

    #[test]
    fn search_finds_a_machine_by_the_processor_name_it_shows() {
        for o in catalogue() {
            assert!(
                o.search_terms.contains(&o.processor),
                "{}: {}",
                o.processor,
                o.search_terms
            );
        }
    }

    #[test]
    fn every_menu_choice_exists_and_every_configuration_is_reachable() {
        let offered = catalogue();
        let catalogue: Vec<Listed> = offered.iter().map(Into::into).collect();
        let size = |c: &Listed| (c.processor.to_owned(), c.cpus, c.engine.to_owned());
        let models: BTreeSet<&str> = catalogue.iter().map(|c| c.product).collect();
        let mut everywhere = 0;
        for model in models {
            let choose = |wanted: &ModelWanted| {
                let choice = model_choice(&catalogue, model, wanted, &[]).unwrap();
                assert_eq!(catalogue[choice.offering].product, model);
                choice
            };
            let start = choose(&ModelWanted::default());
            let mut seen = BTreeSet::new();
            let mut from = vec![start.offering];
            while let Some(at) = from.pop() {
                if !seen.insert(at) {
                    continue;
                }
                let now = &catalogue[at];
                let (processor, cpus, engine) = size(now);
                let choice = choose(&wanted(&processor, cpus, &engine));
                for p in &choice.processors {
                    let next = choose(&wanted(p, cpus, &engine)).offering;
                    assert_eq!(catalogue[next].processor, p);
                    from.push(next);
                }
                for c in &choice.cpus {
                    let next = choose(&wanted(&processor, c.cpus, &engine)).offering;
                    assert_eq!(size(&catalogue[next]).0, processor);
                    assert_eq!(catalogue[next].cpus, c.cpus);
                    from.push(next);
                }
                for e in &choice.engines {
                    let next = choose(&wanted(&processor, cpus, e)).offering;
                    assert_eq!(size(&catalogue[next]), (processor.clone(), cpus, e.clone()));
                    from.push(next);
                }
            }
            // The menus reach each size; the Model menu reaches the rest.
            let all = &start.configurations;
            let sizes = |of: &mut dyn Iterator<Item = &usize>| -> BTreeSet<_> {
                of.map(|&i| size(&catalogue[i])).collect()
            };
            assert_eq!(sizes(&mut seen.iter()), sizes(&mut all.iter()), "{model}");
            for &i in all {
                let c = &catalogue[i];
                let picked = ModelWanted {
                    id: Some(c.id.into()),
                    ..wanted(c.processor, c.cpus, c.engine)
                };
                assert_eq!(choose(&picked).offering, i, "{model}");
            }
            everywhere += all.len();
        }
        assert_eq!(everywhere, catalogue.len());
    }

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
