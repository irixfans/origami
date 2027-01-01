//! The machines iris runs, from its own description of itself. Only the names
//! machine files and QEMU have for their parts are written here.

use crate::external::FlagSet;
use crate::ENGINE;
use origami_engine::Result;
use origami_machine::describe::{Ask, Problem, Request, Store};
use origami_machine::graphics::Pipe;
use origami_machine::modules::{Cable, Module};
use origami_machine::{vocabulary, Build, Description};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// What `iris --machine help --json` says, as far as it is of use here.
#[derive(Debug, Deserialize, Serialize)]
pub struct Iris {
    schema: u32,
    machines: Vec<Profile>,
    /// The program does not describe itself, and this is the kept description. It
    /// then takes no `[[modules]]` and no files of an O2 by key.
    #[serde(skip)]
    pub(crate) assumed: bool,
}

/// One machine iris builds.
#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Profile {
    name: String,
    processors: Vec<Processor>,
    node_boards: Counts,
    module_types: Vec<ModuleType>,
    memory: Memory,
    files: Vec<StateFile>,
    slots: Vec<Slot>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Processor {
    /// iris's `machine.cpu`.
    name: String,
    family: String,
    mhz: u32,
    revision: String,
    cache_kb: Option<u32>,
    /// How many a node board takes, ascending.
    counts: Vec<u32>,
    default: bool,
}

#[derive(Debug, Deserialize, Serialize)]
struct Counts {
    counts: Vec<u32>,
}

#[derive(Debug, Deserialize, Serialize)]
struct ModuleType {
    r#type: String,
    letter: Option<String>,
    node_boards: u32,
    ports: Vec<Port>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Port {
    name: String,
}

/// The memory of a node board, in banks filled from the first.
#[derive(Debug, Deserialize, Serialize)]
struct Memory {
    banks: usize,
    /// Ascending.
    sizes_mb: Vec<u32>,
    default_mb: Vec<u32>,
    min_banks: usize,
    equal_pairs: bool,
    refused: Vec<Refused>,
}

/// Bank sizes that do not go with a processor.
#[derive(Debug, Deserialize, Serialize)]
struct Refused {
    processor: String,
    sizes_mb: Vec<u32>,
}

/// A file the machine keeps something in.
#[derive(Debug, Deserialize, Serialize)]
struct StateFile {
    role: String,
    /// Where the configuration names it, as `machine.flash`.
    key: Option<String>,
    bytes: Option<u64>,
    optional: bool,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct Slot {
    path: String,
    /// The chip behind an Ethernet connector.
    #[serde(skip_serializing_if = "Option::is_none")]
    part: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    aliases: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    takes: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    boards: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    boards_only_if_named: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default: Option<Value>,
}

/// What machine files call the parts of a product, and what Origami offers of
/// it where that is less than iris has.
#[derive(Clone, Copy)]
pub(crate) struct Names {
    product: &'static str,
    /// The type and location of the one module of a machine iris lists none for.
    module: Option<(&'static str, &'static str)>,
    /// The bricks beside the C-bricks, each cabled to a C-brick of its own.
    bricks: &'static [&'static str],
    /// Per node, in MiB: what is offered, where not all, and what a new machine
    /// has, where not iris's default.
    offered_mib: &'static [u32],
    default_mib: Option<u32>,
    /// What a new machine has, where not iris's default.
    default_processor: Option<&'static str>,
    graphics: Graphics,
    buses: &'static [&'static str],
    /// Whether the PROM's console is the system controller's, and not the first
    /// serial line.
    pub l1: bool,
    /// The lines on `serial1` and `serial2`, with what each is.
    lines: &'static [(&'static str, &'static str)],
    /// What the guest calls its Ethernet.
    interface: &'static str,
    /// Each store by iris's role for the file, with how a new one starts.
    stores: &'static [(&'static str, &'static str, &'static str)],
}

#[derive(Clone, Copy)]
enum Graphics {
    None,
    /// Part of the board, with nothing to choose.
    BuiltIn,
    Slot {
        name: &'static str,
        /// Family and product.
        default: Option<(&'static str, &'static str)>,
        /// Boards iris has here and Origami does not offer.
        not_offered: &'static [&'static str],
        /// Whether the machine is offered without a board.
        bare: bool,
    },
}

const V12: Option<(&str, &str)> = Some(("odyssey", "v12"));
const SI: Option<(&str, &str)> = Some(("mgras", "si"));
const NVRAM: (&str, &str, &str) = ("nvram0", "clock_ram", "zero");
const ORIGIN_LINES: &[(&str, &str)] = &[("ioc3_a", "console"), ("ioc3_b", "tablet")];
const FUEL_LINES: &[(&str, &str)] = &[("ioc3_a", "second-port"), ("ioc3_b", "tablet")];
/// The I-brick has port A only.
const I_BRICK_LINES: &[(&str, &str)] = &[("ioc3_a", "second-port")];

const fn slot(name: &'static str, default: Option<(&'static str, &'static str)>) -> Graphics {
    Graphics::Slot {
        name,
        default,
        not_offered: &[],
        bare: true,
    }
}

const INDY: Names = Names {
    product: "indy",
    module: None,
    bricks: &[],
    offered_mib: &[32, 64, 128, 256],
    default_mib: Some(128),
    default_processor: None,
    graphics: Graphics::Slot {
        name: "gio-graphics",
        default: Some(("newport", "xl24")),
        not_offered: &[],
        bare: false,
    },
    buses: &["scsi.0"],
    l1: false,
    lines: &[("tty1", "console"), ("tty2", "second-port")],
    interface: "ec0",
    stores: &[("nvram", "clock_ram", "indy-nvram")],
};

const INDIGO2: Names = Names {
    product: "indigo2",
    buses: &["scsi.0", "scsi.1"],
    stores: &[("nveeprom", "eeprom", "indigo2-eeprom")],
    ..INDY
};

const OCTANE: Names = Names {
    product: "octane",
    offered_mib: &[],
    default_mib: None,
    // iris gives an Octane the Octane2's crossbar with these.
    graphics: Graphics::Slot {
        name: "widget-11",
        default: SI,
        not_offered: &["v10", "v12"],
        bare: true,
    },
    buses: &["scsi.0", "scsi.1"],
    lines: &[("ioc3_a", "console"), ("ioc3_b", "second-port")],
    interface: "ef0",
    stores: &[NVRAM],
    ..INDY
};

const ORIGIN200: Names = Names {
    product: "origin200",
    module: Some(("origin200-module", "0")),
    graphics: Graphics::None,
    lines: ORIGIN_LINES,
    stores: &[
        NVRAM,
        ("module0-nvram", "controller_ram", "controller-nvram"),
    ],
    ..OCTANE
};

const ORIGIN2000: Names = Names {
    product: "origin2000-deskside",
    module: None,
    ..ORIGIN200
};

const FUEL: Names = Names {
    product: "fuel",
    graphics: slot("widget-13", V12),
    l1: true,
    lines: FUEL_LINES,
    ..OCTANE
};

const ORIGIN3200: Names = Names {
    product: "origin3200",
    bricks: &["i-brick"],
    default_mib: Some(1024),
    graphics: Graphics::None,
    buses: &["scsi.0"],
    lines: I_BRICK_LINES,
    ..FUEL
};

const PRODUCTS: &[Names] = &[
    INDY,
    INDIGO2,
    Names {
        product: "indigo2-ip28",
        offered_mib: &[],
        default_mib: None,
        graphics: Graphics::Slot {
            name: "gio-graphics",
            default: SI,
            not_offered: &[],
            bare: false,
        },
        buses: &["scsi.0"],
        stores: &[("nveeprom", "eeprom", "erased")],
        ..INDIGO2
    },
    Names {
        product: "o2",
        // QEMU's too, so that a new O2 can move between the engines.
        default_processor: Some("r10000-195mhz-1mb"),
        graphics: Graphics::BuiltIn,
        buses: &["aic0.0", "aic1.0"],
        lines: &[("mace_a", "console"), ("mace_b", "second-port")],
        interface: "ec0",
        stores: &[("node0-flash", "flash", "boot-prom"), NVRAM],
        ..OCTANE
    },
    OCTANE,
    Names {
        product: "octane2",
        graphics: slot("widget-11", V12),
        ..OCTANE
    },
    ORIGIN200,
    ORIGIN2000,
    Names {
        product: "origin2000-rack",
        ..ORIGIN2000
    },
    Names {
        product: "onyx2-deskside",
        graphics: slot("io4", Some(("kona", "ir2"))),
        ..ORIGIN2000
    },
    FUEL,
    Names {
        product: "tezro",
        module: Some(("tezro", "1")),
        graphics: slot("widget-12", V12),
        lines: &[
            ("ioc4_serial_0", "second-port"),
            ("ioc4_serial_1", "second-port"),
        ],
        interface: "tg0",
        ..FUEL
    },
    ORIGIN3200,
    Names {
        product: "onyx3000",
        bricks: &["i-brick", "v-brick"],
        // The V-brick is there to hold its V12.
        graphics: Graphics::Slot {
            name: "vbrick-v12",
            default: V12,
            not_offered: &["ir3"],
            bare: false,
        },
        ..ORIGIN3200
    },
];

impl Names {
    /// The name of the line the PROM's console is on.
    pub fn console(&self) -> &'static str {
        if self.l1 {
            "l1"
        } else {
            self.lines[0].0
        }
    }

    /// The names of `serial1` and, where the machine has it, `serial2`.
    pub fn serial(&self) -> impl Iterator<Item = &'static str> {
        self.lines.iter().map(|(name, _)| *name)
    }
}

impl Iris {
    fn read(text: &str) -> Result<Self> {
        let mut iris: Self = serde_json::from_str(text)?;
        if iris.schema != 1 {
            return Err(format!("its description has the unknown form {}", iris.schema).into());
        }
        for machine in &mut iris.machines {
            let memory = &machine.memory;
            let default: u32 = memory.default_mb.iter().sum();
            if memory.sizes_mb.is_empty() || memory.sizes_mb.contains(&0) || default == 0 {
                return Err(format!("it gives no usable memory sizes for {}", machine.name).into());
            }
            let used = |slot: &Slot| {
                let takes = |device: &String| device == "hdd" || device == "net";
                slot.takes.iter().any(takes)
                    || !slot.boards.is_empty()
                    || !slot.boards_only_if_named.is_empty()
            };
            machine.slots.retain(used);
        }
        Ok(iris)
    }

    fn kept() -> Self {
        Self::read(include_str!("machines.json")).expect("the kept description")
    }

    /// An iris that cannot say what it builds.
    pub(crate) fn assumed() -> Self {
        Self {
            assumed: true,
            ..Self::kept()
        }
    }

    /// The iris this build links. The front ends do not link it, so what it
    /// says is kept in a file, which a test holds to the library's own answer.
    pub fn built_in() -> Arc<Self> {
        static IRIS: OnceLock<Arc<Iris>> = OnceLock::new();
        IRIS.get_or_init(|| Self::kept().into()).clone()
    }

    /// The iris in the program `bin`, whose `--help` lists `flags`.
    pub fn of(bin: &Path, flags: &FlagSet) -> Result<Arc<Self>> {
        if !["--config", "--machine"].iter().all(|flag| flags.has(flag)) {
            let bin = bin.display();
            return Err(format!("{bin} is not iris: --help lists no --config or --machine").into());
        }
        // Upstream took up [[devices]] and --device together.
        if !flags.has("--json") && !flags.has("--device") {
            let bin = bin.display();
            return Err(format!(
                "{bin} is too old: its --help lists no --device, and Origami needs an iris \
                 that takes a list of devices"
            )
            .into());
        }
        if !flags.has("--json") {
            return Ok(Self::assumed().into());
        }
        let mut help = std::process::Command::new(bin);
        help.args(["--machine", "help", "--json"]);
        let asked = origami_machine::supervisor::output(&mut help)
            .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
        let iris = Self::read(&String::from_utf8_lossy(&asked.stdout)).map_err(|error| {
            let said = String::from_utf8_lossy(&asked.stderr);
            let (bin, said) = (bin.display(), said.trim());
            format!("{bin} did not describe its machines ({error}): {said}")
        })?;
        Ok(iris.into())
    }

    /// What to tell the user of a program that cannot say what it builds.
    pub fn warning(&self) -> Option<&'static str> {
        self.assumed.then_some(
            "this iris does not describe its machines; Origami goes by the iris it was \
             built for, and this one may differ",
        )
    }

    /// What to say of a machine whose modules iris puts at places of its own.
    pub fn moved(&self, build: &Build) -> Option<String> {
        let model = self.model(build).ok().filter(|_| self.assumed)?;
        let usual = model.usual(&build.cpus_per_node);
        let at = |modules: &[Module]| {
            let mut places: Vec<_> = modules.iter().map(|m| m.at.clone()).collect();
            places.sort();
            places.join(", ")
        };
        let (ours, theirs) = (at(&build.modules), at(&usual));
        (ours != theirs).then(|| {
            format!(
                "this iris cannot place modules: the guest sees {theirs}, not {ours}. IRIX \
                 names hardware by module, so controller and network numbers may change"
            )
        })
    }

    /// The model `build` is.
    pub(crate) fn model(&self, build: &Build) -> Result<Model<'_>> {
        self.models()
            .find(|model| model.names.product == build.product)
            .ok_or_else(|| format!("iris does not build {}", build.id).into())
    }

    fn models(&self) -> impl Iterator<Item = Model<'_>> {
        PRODUCTS.iter().filter_map(|names| {
            let name = vocabulary::get().iris.profile(names.product);
            let profile = self.machines.iter().find(|m| m.name == name)?;
            let model = Model { names, profile };
            (!model.processors().is_empty()).then_some(model)
        })
    }
}

/// A product, as iris and as machine files have it.
#[derive(Clone, Copy)]
pub(crate) struct Model<'a> {
    pub names: &'static Names,
    pub profile: &'a Profile,
}

impl Processor {
    /// The vocabulary's id for it. One iris has and the vocabulary lacks is not offered.
    fn id(&self) -> Option<String> {
        let mib = self.cache_kb.unwrap_or(0) / 1024;
        let id = format!("{}-{}mhz-{mib}mb", self.family, self.mhz);
        let revised = format!("{id}-rev{}", self.revision.replace('.', ""));
        // An R4400 at 150 MHz has one cache size, which its id leaves out.
        let plain = format!("{}-{}mhz", self.family, self.mhz);
        let known = |id: &String| vocabulary::get().processor(id).is_some();
        [revised, id, plain].into_iter().find(known)
    }
}

impl Memory {
    /// The banks that make `mib`, the largest first; None if they cannot.
    fn fill(&self, mib: u32, processor: &str) -> Option<Vec<u32>> {
        let refused = |size: &u32| {
            let mut rules = self.refused.iter().filter(|r| r.processor == processor);
            rules.any(|rule| rule.sizes_mb.contains(size))
        };
        let step = if self.equal_pairs { 2 } else { 1 };
        let fill = |most: u32| {
            let mut left = mib;
            let mut filled = vec![];
            while left > 0 && filled.len() < self.banks {
                let mut sizes = self.sizes_mb.iter().rev().copied();
                let size = sizes.find(|s| *s <= most && s * step <= left && !refused(s))?;
                filled.extend(std::iter::repeat_n(size, step as usize));
                left -= size * step;
            }
            (left == 0 && filled.len() >= self.min_banks.max(1)).then_some(filled)
        };
        // An Octane has banks over 512 MiB only where smaller ones are not enough.
        let usual = if self.equal_pairs { u32::MAX } else { 512 };
        fill(usual).or_else(|| fill(u32::MAX))
    }

    /// Every total they make.
    fn totals(&self, processor: &str) -> Vec<u32> {
        let (least, most) = (self.sizes_mb[0], self.sizes_mb[self.sizes_mb.len() - 1]);
        let totals = (1..=most / least * self.banks as u32).map(|n| n * least);
        totals
            .filter(|&mib| self.fill(mib, processor).is_some())
            .collect()
    }
}

/// The type of iris's device for the boards of `family`.
fn device(family: &str) -> &str {
    match family {
        "gr2" => "express",
        "mgras" => "impact",
        "odyssey" => "vpro",
        other => other,
    }
}

/// A problem with one part of a machine, as an answer.
type Refusal = Vec<Problem>;

fn refuse<T>(code: &str, part: &str, message: String) -> std::result::Result<T, Refusal> {
    Err(vec![Problem::new(code, part, message)])
}

impl Model<'_> {
    /// iris's `machine.profile`.
    pub fn profile(&self) -> &str {
        &self.profile.name
    }

    /// The processors both iris and the vocabulary have, a new machine's first.
    fn processors(&self) -> Vec<(String, &Processor)> {
        let all = self.profile.processors.iter();
        let mut known: Vec<_> = all.filter_map(|p| Some((p.id()?, p))).collect();
        let named = self.names.default_processor;
        known.sort_by_key(|(id, p)| (Some(id.as_str()) != named, !p.default));
        known
    }

    fn processor(&self, build: &Build) -> Result<&Processor> {
        let mut known = self.processors().into_iter();
        known
            .find(|(id, _)| *id == build.processor.id)
            .map(|(_, processor)| processor)
            .ok_or_else(|| format!("iris does not build {}", build.id).into())
    }

    /// iris's `machine.cpu`.
    pub fn cpu(&self, build: &Build) -> Result<&str> {
        Ok(&self.processor(build)?.name)
    }

    /// The banks of each node of `build`, which has `mib` a node.
    pub fn banks(&self, build: &Build, mib: u32) -> Result<Vec<u32>> {
        let memory = &self.profile.memory;
        memory.fill(mib, self.cpu(build)?).ok_or_else(|| {
            let sizes = &memory.sizes_mb;
            format!("{mib} MiB cannot be made from iris's {sizes:?} MiB banks").into()
        })
    }

    /// The paths of the SCSI buses and loops, less the target, with the targets.
    fn buses(&self) -> Vec<(&str, Vec<u32>)> {
        let mut buses: Vec<(&str, Vec<u32>)> = vec![];
        let slots = self.profile.slots.iter();
        for slot in slots.filter(|slot| slot.takes.iter().any(|t| t == "hdd")) {
            let bus = slot.path.trim_end_matches(|c: char| c.is_ascii_digit());
            let target = slot.path[bus.len()..].parse().unwrap_or(0);
            match buses.iter_mut().find(|(known, _)| *known == bus) {
                Some((_, targets)) => targets.push(target),
                None => buses.push((bus, vec![target])),
            }
        }
        buses
    }

    /// The slot `drive` goes in, or why it has none.
    pub fn drive_slot(&self, drive: &origami_machine::Drive) -> Result<String> {
        let identity = [
            &drive.vendor,
            &drive.product,
            &drive.serial,
            &drive.vendor_specific,
        ];
        if identity.iter().any(|value| value.is_some()) {
            return Err(format!(
                "iris cannot give {} its own vendor, product, serial or vendor-specific text; \
                 run this machine on QEMU, or attach the drive again without them",
                drive.name
            )
            .into());
        }
        let buses = self.buses();
        let (bus, _) = buses
            .get(drive.bus as usize)
            .ok_or_else(|| format!("iris has no bus {} for {}", drive.bus, drive.name))?;
        let path = format!("{bus}{}", drive.target);
        let device = if drive.kind == "cdrom" {
            "cdrom"
        } else {
            "hdd"
        };
        let slot = self.profile.slots.iter().find(|slot| slot.path == path);
        match slot.is_some_and(|slot| slot.takes.iter().any(|t| t == device)) {
            true => Ok(path),
            false if self.fibre() => {
                Err(format!("only disks go on a Fibre Channel loop ({})", drive.name).into())
            }
            false => Err(format!("iris has no place for {} at {path}", drive.name).into()),
        }
    }

    /// Whether the disks are on a loop.
    fn fibre(&self) -> bool {
        self.buses().iter().any(|(bus, _)| bus.ends_with("loop"))
    }

    /// The boards offered in the graphics slot by family, in iris's order.
    fn boards(&self, not_offered: &[&str]) -> Vec<(&'static str, Vec<&'static str>)> {
        let slots = self.profile.slots.iter();
        let names = slots.flat_map(|slot| slot.boards.iter().chain(&slot.boards_only_if_named));
        let mut families: Vec<(&str, Vec<&str>)> = vec![];
        for name in names.filter(|name| !not_offered.contains(&name.as_str())) {
            let all = vocabulary::get().graphics.iter();
            for board in all.filter(|b| self.board_name(&b.family, &b.board) == name) {
                match families
                    .iter_mut()
                    .find(|(known, _)| *known == board.family)
                {
                    Some((_, boards)) if boards.contains(&board.board.as_str()) => (),
                    Some((_, boards)) => boards.push(&board.board),
                    None => families.push((&board.family, vec![&board.board])),
                }
            }
        }
        families
    }

    /// iris's name for a board of ours; empty for one it has not got here.
    fn board_name<'b>(&self, family: &str, board: &'b str) -> &'b str {
        // The Octane's boards with texture memory are iris's High and Maximum too.
        let octane = self.names.product.starts_with("octane");
        match (family, board) {
            ("newport", "xl24") => "newport",
            ("mgras", "si") => "solid",
            ("mgras", "si-t") if octane => "high",
            ("mgras", "mxi") if octane => "max",
            ("mgras", "high-impact") if !octane => "high",
            ("mgras", "max-impact") if !octane => "max",
            ("gr2" | "odyssey" | "kona", board) => board,
            _ => "",
        }
    }

    /// The `[[devices]]` entry that makes the graphics what `pipes` has, if it
    /// takes one. iris puts a board in the slot the machine has for it.
    pub fn graphics(&self, pipes: &[Pipe]) -> Option<toml::Table> {
        let mut entry = toml::Table::new();
        let Some(pipe) = pipes.first() else {
            let mut slots = self.profile.slots.iter();
            let own = slots.find(|slot| slot.aliases.iter().any(|a| a == "graphics"))?;
            own.default.as_ref()?;
            entry.insert("type".into(), "none".into());
            entry.insert("at".into(), "graphics".into());
            return Some(entry);
        };
        let name = self.board_name(&pipe.family, &pipe.product).to_owned();
        entry.insert("type".into(), device(&pipe.family).into());
        if name != "newport" {
            entry.insert("model".into(), name.into());
        }
        if pipe.settings.get("rm-count").is_some_and(|n| n == "2") {
            entry.insert("raster_managers".into(), 2.into());
        }
        Some(entry)
    }

    /// The files iris needs or the machine has, each by its key in the
    /// configuration and with the machine's store for it.
    pub fn files<'b>(
        &'b self,
        build: &'b Build,
    ) -> impl Iterator<Item = (&'b str, Option<&'b Store>)> {
        let store = |role: &str| {
            let (name, ..) = self
                .names
                .stores
                .iter()
                .find(|(_, known, _)| *known == role)?;
            build.stores.iter().find(|store| store.name == *name)
        };
        self.profile.files.iter().filter_map(move |file| {
            let store = store(&file.role);
            (store.is_some() || !file.optional).then_some((file.key.as_deref()?, store))
        })
    }

    /// Whether iris takes the machine as a list of modules.
    pub fn lists_modules(&self) -> bool {
        !self.profile.module_types.is_empty()
    }

    /// Whether the machine is offered without the graphics board it has.
    pub fn runs_bare(&self) -> bool {
        matches!(self.names.graphics, Graphics::Slot { bare: true, .. })
    }

    /// Whether the machine is put together from bricks.
    fn of_bricks(&self) -> bool {
        !self.names.bricks.is_empty()
    }

    /// The type and usual location of a machine of one module.
    fn module(&self) -> Option<(&str, &str)> {
        let listed = self.profile.module_types.first();
        let listed = listed.filter(|_| !self.of_bricks());
        self.names.module.or(listed.map(|m| (&*m.r#type, "1")))
    }

    /// The equal node boards it is sold with, the usual size first.
    fn sizes(&self, processor: &Processor) -> Vec<Vec<u32>> {
        let boards = self.profile.node_boards.counts.iter();
        // Each brick beside the C-bricks takes the Crosstalk port of one.
        let boards = boards.filter(|n| **n as usize >= self.names.bricks.len());
        let mut sizes: Vec<_> = boards
            .flat_map(|n| processor.counts.iter().map(|cpus| vec![*cpus; *n as usize]))
            .collect();
        if self.names.l1 {
            sizes.reverse();
        }
        sizes
    }

    /// The machine type, with the processors it takes.
    fn describe(&self) -> Value {
        let known = self.processors();
        let processors = known.iter().enumerate().map(|(index, (id, p))| {
            let mut counts = p.counts.clone();
            counts.reverse();
            let accepted = match self.names.offered_mib {
                [] => self.profile.memory.totals(&p.name),
                offered => offered.to_vec(),
            };
            let default = self.profile.memory.default_mb.iter().sum();
            json!({
                "id": id,
                "default": index == 0,
                "cpu-type": p.family.to_uppercase(),
                "clock-hz": u64::from(p.mhz) * 1_000_000,
                "cache-mib": p.cache_kb.unwrap_or(0) / 1024,
                "cpus-per-node": counts,
                "memory": {
                    "accepted-mib": accepted,
                    "default-mib": self.names.default_mib.unwrap_or(default),
                },
            })
        });
        let modules: Vec<_> = match self.module() {
            Some((kind, _)) => vec![kind],
            None if self.of_bricks() => [&["c-brick"], self.names.bricks].concat(),
            None => vec![],
        };
        let boards = self.profile.node_boards.counts.iter().max().unwrap_or(&1);
        let most = match self.module() {
            Some(_) => Some(1),
            None => self
                .of_bricks()
                .then(|| *boards as usize + self.names.bricks.len()),
        };
        json!({
            "name": self.names.product,
            "sizes": self.sizes(known[0].1)
                .iter()
                .map(|boards| json!({"smp": boards.iter().sum::<u32>(), "nodes": boards.len()}))
                .collect::<Vec<_>>(),
            "processors": processors.collect::<Vec<_>>(),
            "modules": modules,
            "max-modules": most,
            "hostid-source": "address",
        })
    }

    /// The modules of the machine with `population` as it comes, at QEMU's
    /// locations.
    fn usual(&self, population: &[u32]) -> Vec<Module> {
        let module = |at: &str, kind: &str, nodes: &[u32]| Module {
            at: at.into(),
            kind: kind.into(),
            nodes: nodes.to_vec(),
            partition: None,
        };
        if let Some((kind, at)) = self.module() {
            return vec![module(at, kind, population)];
        }
        if !self.of_bricks() {
            return vec![];
        }
        let c_bricks = ["001c04", "001c07"].into_iter().zip(population);
        let c_bricks = c_bricks.map(|(at, cpus)| module(at, "c-brick", &[*cpus]));
        let others = ["001i14", "001x10"].into_iter().zip(self.names.bricks);
        c_bricks
            .chain(others.map(|(at, kind)| module(at, kind, &[])))
            .collect()
    }

    /// The machine `request` describes, whole.
    fn configure(&self, request: &Request) -> std::result::Result<Value, Refusal> {
        let product = self.names.product;
        let known = self.processors();
        let asked = |(id, _): &&(String, &Processor)| request.processor.as_ref() == Some(id);
        let (id, processor) = match &request.processor {
            None => &known[0],
            Some(id) => match known.iter().find(asked) {
                Some(found) => found,
                None => return refuse("processor", "processor", format!("iris has no {id} in it")),
            },
        };
        let modules = match request.modules.is_empty() {
            true => self.usual(&request.population),
            false => {
                self.check_modules(&request.modules)?;
                request.modules.clone()
            }
        };
        let boards = modules.iter().flat_map(|module| &module.nodes);
        let population: Vec<_> = match modules.is_empty() {
            true => request.population.clone(),
            false => boards.copied().collect(),
        };
        let usual = self.usual_cables(&modules);
        let cables = match request.cables.is_empty() {
            true => usual,
            false if joins(&modules, &request.cables) == joins(&modules, &usual) => {
                request.cables.clone()
            }
            false => {
                let error = format!("iris runs {product} with its standard cabling alone");
                return refuse("cable", "system", error);
            }
        };
        let nodes = &self.profile.node_boards.counts;
        let sized = nodes.contains(&(population.len() as u32))
            && population.len() >= self.names.bricks.len();
        let part = if request.modules.is_empty() {
            "processor"
        } else {
            "system"
        };
        if !sized {
            let least = self.names.bricks.len().max(1) as u32;
            let nodes: Vec<_> = nodes.iter().filter(|n| **n >= least).collect();
            let error = format!("iris makes {product} with {nodes:?} node boards");
            return refuse("population", part, error);
        }
        if let Some(cpus) = population.iter().find(|n| !processor.counts.contains(n)) {
            let counts = &processor.counts;
            let error = format!("iris puts {counts:?} processors {id} on a node board, not {cpus}");
            return refuse("population", part, error);
        }
        Ok(self.configuration(id, &population, modules, cables))
    }

    /// Whether iris makes the machine from modules of these types.
    fn check_modules(&self, modules: &[Module]) -> std::result::Result<(), Refusal> {
        let product = self.names.product;
        if let Some(module) = modules.iter().find(|m| m.partition.is_some()) {
            let error = format!("iris cannot divide {product} into partitions");
            return refuse("module", &module.at, error);
        }
        if let Some((kind, _)) = self.module() {
            let only = &modules[0];
            if modules.len() > 1 || only.kind != kind {
                let error = format!("iris makes {product} from one {kind} alone");
                return refuse("module", &modules[modules.len() - 1].at, error);
            }
            return Ok(());
        }
        if !self.of_bricks() {
            let error = format!("iris's {product} is one box, with no modules to list");
            return refuse("module", &modules[0].at, error);
        }
        let mut wanted = self.names.bricks.to_vec();
        let kinds = format!("C-bricks and one each of {}", wanted.join(", "));
        for module in modules {
            let place = wanted.iter().position(|kind| *kind == module.kind);
            match (place, module.nodes.len()) {
                (Some(index), 0) => drop(wanted.remove(index)),
                (None, 1) if module.kind == "c-brick" => (),
                _ => {
                    let error = format!("iris makes {product} from {kinds} alone");
                    return refuse("module", &module.at, error);
                }
            }
        }
        match wanted[..] {
            [] => Ok(()),
            _ => refuse(
                "module",
                "system",
                format!("iris makes {product} from {kinds}"),
            ),
        }
    }

    /// The cables of a machine of `modules` as it comes: the C-bricks to each
    /// other, and each other brick to a C-brick of its own.
    fn usual_cables(&self, modules: &[Module]) -> Vec<Cable> {
        let cable = |a: &Module, a_port: &str, b: &Module, b_port: &str| Cable {
            ends: [format!("{}/{a_port}", a.at), format!("{}/{b_port}", b.at)],
        };
        let of_kind = |kind: &'static str| modules.iter().filter(move |m| m.kind == kind);
        let c_bricks: Vec<_> = of_kind("c-brick").collect();
        let pairs = c_bricks.windows(2);
        let links = pairs.map(|pair| cable(pair[0], "link", pair[1], "link"));
        let others = self.names.bricks.iter().flat_map(|kind| of_kind(kind));
        let others = c_bricks.iter().zip(others);
        links
            .chain(others.map(|(c_brick, other)| cable(c_brick, "xio", other, "a")))
            .collect()
    }

    /// Why iris cannot have `build` where it takes no list of cables: a C-brick at one of its
    /// own places has another brick on it there. C-bricks elsewhere take the places left.
    pub fn odd_cable(&self, build: &Build) -> Option<String> {
        let usual = self.usual(&build.cpus_per_node);
        let cables = self.usual_cables(&usual);
        let ours = |place: &&Module| {
            let same = |m: &Module| m.kind == "c-brick" && m.at == place.at;
            build.modules.iter().any(same)
        };
        usual.iter().filter(ours).find_map(|Module { at, .. }| {
            let wants = brick_on(&usual, &cables, at);
            let has = brick_on(&build.modules, &build.cables, at);
            let first = *at == usual[0].at;
            let place = if first { "first" } else { "second" };
            (wants != has).then(|| {
                let on = wants.map_or("no other brick".into(), |kind| format!("the {kind}"));
                format!(
                    "this iris takes no list of cables: it has {on} on {at}. List {at} \
                         {place}, or give the cables that way"
                )
            })
        })
    }

    fn configuration(
        &self,
        processor: &str,
        population: &[u32],
        modules: Vec<Module>,
        cables: Vec<Cable>,
    ) -> Value {
        // The I-brick has the machine's own I/O, and its console is on the
        // system controller of the C-brick it is cabled to.
        let of_kind = |kind: &str| modules.iter().find(|m| m.kind == kind).map(|m| &m.at);
        let (i_brick, v_brick) = (of_kind("i-brick"), of_kind("v-brick"));
        let c_brick = first_c_brick(&modules, &cables);
        let mut lines: Vec<_> = self.names.lines.iter().map(|l| (l, i_brick)).collect();
        if self.names.l1 {
            lines.insert(0, (&("l1", "console"), c_brick));
        }
        let lines = lines.iter().enumerate().map(|(serial, ((name, kind), at))| {
            json!({"kind": kind, "node": 0, "chardev": name, "serial": serial, "at": at})
        });
        let kind = if self.fibre() { "fc-loop" } else { "" };
        let buses = self.names.buses.iter().zip(self.buses());
        let buses = buses
            .map(|(name, (_, targets))| json!({"bus": name, "type": kind, "targets": targets}));
        let stores = self.names.stores.iter().map(|(name, role, initial)| {
            let file = self.profile.files.iter().find(|file| file.role == *role);
            let size = file.and_then(|file| file.bytes);
            json!({"name": name, "size": size, "initial": initial, "at": i_brick})
        });
        let mut slots = self.profile.slots.iter();
        let ethernet = slots.find(|slot| slot.takes.iter().any(|device| device == "net"));
        let chip = ethernet.and_then(|slot| slot.part.as_deref());
        let network = format!("{}-ethernet", chip.unwrap_or("no"));
        let picture = match self.names.graphics {
            Graphics::None => false,
            Graphics::BuiltIn => true,
            Graphics::Slot { default, .. } => default.is_some(),
        };
        json!({
            "machine": self.names.product,
            "population": population,
            "processor": processor,
            "graphics": self.slot(v_brick),
            "stores": stores.collect::<Vec<_>>(),
            "scsi-buses": buses.collect::<Vec<_>>(),
            "serial-lines": lines.collect::<Vec<_>>(),
            "networks": [{"kind": network, "interface": self.names.interface, "default": true, "mac": {"derived": true}}],
            "engine": {ENGINE: {"display": picture}},
            "modules": modules,
            "cables": cables,
        })
    }

    fn slot(&self, at: Option<&String>) -> Value {
        let Graphics::Slot {
            name,
            default,
            not_offered,
            bare,
        } = self.names.graphics
        else {
            return Value::Null;
        };
        let families = self.boards(not_offered);
        let families = families.into_iter().map(|(family, boards)| {
            let products = boards.iter().map(|product| {
                json!({
                    "product": product,
                    "description": "",
                    "fidelity": "implemented",
                    "settings": settings(product),
                })
            });
            let products: Vec<_> = products.collect();
            json!({"family": family, "device": family, "products": products})
        });
        let default = default.map(|(family, product)| {
            let settings = settings(product).into_iter();
            let settings = settings.map(|s| json!({"name": s["name"], "value": s["default"]}));
            json!({
                "family": family,
                "product": product,
                "settings": settings.collect::<Vec<_>>(),
            })
        });
        json!({
            "max-pipes": 1,
            "headless": bare,
            "headless-refused": "iris has no such machine without a board",
            "slots": [{
                "name": name,
                "at": at,
                "description": "the graphics slot",
                "placement": [],
                "default": default,
                "changeable": false,
                "families": families.collect::<Vec<_>>(),
            }],
        })
    }
}

/// The C-brick the I-brick of a machine is cabled to.
fn first_c_brick<'a>(modules: &'a [Module], cables: &[Cable]) -> Option<&'a String> {
    let kind = |end: &str, kind: &str| {
        let at = end.split_once('/').map_or(end, |(at, _)| at);
        modules.iter().find(|m| m.at == at && m.kind == kind)
    };
    cables
        .iter()
        .find_map(|Cable { ends: [a, b] }| {
            kind(a, "i-brick")
                .and(kind(b, "c-brick"))
                .or_else(|| kind(b, "i-brick").and(kind(a, "c-brick")))
        })
        .map(|module| &module.at)
}

/// The kind of the brick, other than a C-brick, that is cabled to the C-brick `at`.
fn brick_on<'a>(modules: &'a [Module], cables: &[Cable], at: &str) -> Option<&'a str> {
    let brick = |end: &str| end.split_once('/').map_or(end, |(at, _)| at).to_owned();
    cables.iter().find_map(|cable| {
        let [a, b] = cable.ends.each_ref().map(|end| brick(end));
        let other = [(&a, &b), (&b, &a)]
            .into_iter()
            .find(|(own, _)| *own == at)?;
        let other = modules.iter().find(|m| m.at == *other.1)?;
        (other.kind != "c-brick").then_some(&*other.kind)
    })
}

/// The two kinds of port `cable` joins, in either order: `c-brick/link`.
fn joined(modules: &[Module], cable: &Cable) -> [String; 2] {
    let mut ends = cable.ends.clone().map(|end| {
        let (at, port) = end.split_once('/').unwrap_or((&end, ""));
        let module = modules.iter().find(|m| m.at == at);
        format!("{}/{port}", module.map_or(at, |m| &m.kind))
    });
    ends.sort();
    ends
}

/// What `cables` join, in no order. A port used twice joins nothing.
fn joins(modules: &[Module], cables: &[Cable]) -> Option<Vec<[String; 2]>> {
    let mut ends: Vec<_> = cables.iter().flat_map(|cable| &cable.ends).collect();
    ends.sort();
    ends.dedup();
    let mut joins: Vec<_> = cables.iter().map(|cable| joined(modules, cable)).collect();
    joins.sort();
    (ends.len() == 2 * cables.len()).then_some(joins)
}

/// The choices of an InfiniteReality pipe, by QEMU's names. iris presents a
/// DG5-8 display board with every one.
fn settings(product: &str) -> Vec<Value> {
    let (geometry, manager, managers, texture): (_, _, &[&str], _) = match product {
        "ir2" => ("ge14-4", "rm7", &["1", "2"], "64"),
        "ir2e" => ("ge16-4", "rm9", &["1", "2"], "64"),
        "ir3" => ("ge16-4", "rm9", &["1"], "256"),
        _ => return vec![],
    };
    let setting = |name: &str, description: &str, values: &[&str]| {
        let offered = values.iter().map(|v| json!({"value": v, "description": v}));
        json!({
            "name": name,
            "description": description,
            "values": offered.collect::<Vec<_>>(),
            "default": values[values.len() - 1],
            "changeable": false,
        })
    };
    vec![
        setting("geometry", "geometry board", &[geometry]),
        setting("rm-type", "raster-manager board", &[manager]),
        setting("rm-count", "raster-manager boards in the pipe", managers),
        setting(
            "texture-mb",
            "texture memory on each raster manager, in MB",
            &[texture],
        ),
        setting("display", "display generator board", &["dg5-8"]),
    ]
}

/// What `iris` can build.
pub fn description(iris: &Arc<Iris>) -> Description {
    let mut configurations = vec![];
    for model in iris.models() {
        for (id, processor) in model.processors() {
            for population in model.sizes(processor) {
                let request = Request {
                    product: model.names.product.into(),
                    population,
                    processor: Some(id.clone()),
                    ..Request::default()
                };
                let whole = model.configure(&request).expect("a size it is sold with");
                configurations.push(whole);
            }
        }
    }
    let mut modules = BTreeMap::new();
    let mut add = |name: &str, letter: Option<&str>, nodes: u32, ports: Vec<&str>| {
        let known = vocabulary::get().modules.iter().find(|m| m.id == name);
        let module = json!({
            "name": name, "description": known.map_or(name, |m| &m.name), "letter": letter,
            "nodes": nodes, "processors": [], "ports": ports,
        });
        modules.insert(name.to_owned(), module);
    };
    for model in iris.models() {
        if let Some((name, _)) = model.names.module {
            add(name, None, 1, vec![]);
        }
        for kind in &model.profile.module_types {
            let ports = kind.ports.iter().map(|port| port.name.as_str()).collect();
            add(
                &kind.r#type,
                kind.letter.as_deref(),
                kind.node_boards,
                ports,
            );
        }
    }
    let mut description = Description::read(
        ENGINE,
        json!({
            "machines": iris.models().map(|model| model.describe()).collect::<Vec<_>>(),
            "configurations": configurations,
            "modules": modules.into_values().collect::<Vec<_>>(),
        }),
    )
    .expect("the names here fit the description");
    let iris = iris.clone();
    description.ask = Some(Ask::new(move |machine, request| {
        let mut models = iris.models();
        let model = models.find(|model| model.names.product == machine.name);
        model
            .expect("iris lists its own machines")
            .configure(request)
    }));
    description
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn machines() -> Description {
        description(&Iris::built_in())
    }

    fn build(id: &str) -> Option<Build> {
        machines().configuration(&id.parse().unwrap())
    }

    fn banks_for(build: &Build, mib: u32) -> Result<Vec<u32>> {
        Iris::built_in().model(build)?.banks(build, mib)
    }

    /// The kept description is the linked library's.
    #[test]
    #[cfg(feature = "runner")]
    fn the_kept_description_is_what_the_linked_iris_says() {
        let now = serde_json::to_string(&iris::describe::description()).unwrap();
        let now = Iris::read(&now).unwrap();
        if std::env::var_os("ORIGAMI_UPDATE_SNAPSHOT").is_some() {
            let machines = now
                .machines
                .iter()
                .map(|m| serde_json::to_string(m).unwrap());
            let machines = machines.collect::<Vec<_>>().join(",\n");
            let text = format!(
                "{{\"schema\":{},\"machines\":[\n{machines}\n]}}\n",
                now.schema
            );
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/machines.json");
            std::fs::write(path, text).unwrap();
        }
        let kept =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/machines.json"));
        let kept = Iris::read(&kept.unwrap()).unwrap();
        for (now, kept) in now.machines.iter().zip(&kept.machines) {
            assert_eq!(serde_json::json!(now), serde_json::json!(kept));
        }
        assert_eq!(now.machines.len(), kept.machines.len());
    }

    /// Every name written here is of a part iris has.
    #[test]
    fn iris_has_every_part_named_here() {
        let iris = Iris::built_in();
        assert_eq!(iris.models().count(), PRODUCTS.len());
        for model in iris.models() {
            let product = model.names.product;
            assert_eq!(
                model.processors().len(),
                model.profile.processors.len(),
                "{product}"
            );
            assert!(model.buses().len() >= model.names.buses.len(), "{product}");
            for (store, role, _) in model.names.stores {
                assert!(
                    model.profile.files.iter().any(|f| f.role == *role),
                    "{product} {store}"
                );
            }
            for brick in model.names.bricks {
                assert!(model
                    .profile
                    .module_types
                    .iter()
                    .any(|m| m.r#type == *brick));
            }
        }
    }

    #[test]
    fn a_description_without_memory_sizes_is_refused() {
        let mut said: Value = serde_json::from_str(include_str!("machines.json")).unwrap();
        for (key, sizes) in [
            ("sizes_mb", json!([])),
            ("sizes_mb", json!([0, 32])),
            ("default_mb", json!([])),
        ] {
            let kept = said["machines"][0]["memory"][key].take();
            said["machines"][0]["memory"][key] = sizes;
            let error = Iris::read(&said.to_string()).unwrap_err().to_string();
            assert!(
                error.contains("no usable memory sizes for indy_ip24"),
                "{error}"
            );
            said["machines"][0]["memory"][key] = kept;
        }
    }

    #[test]
    fn banks_fill_largest_first_and_refuse_what_they_cannot_make() {
        let fill = |id: &str, mib| banks_for(&build(id).unwrap(), mib).ok();
        assert_eq!(fill("indy.1", 256), Some(vec![128, 128]));
        assert_eq!(fill("indy.1", 192), Some(vec![128, 64]));
        assert_eq!(fill("indy.1", 32), Some(vec![32]));
        assert_eq!(fill("indy.1", 1024), None);
        assert_eq!(fill("indy.1", 4), None);
        // 2 GiB banks only where smaller ones are not enough.
        assert_eq!(fill("octane2.1", 1024), Some(vec![512, 512]));
        assert_eq!(fill("octane2.1", 4096), Some(vec![2048, 2048]));
        // The PROM turns off a 256 MiB bank at 180 MHz.
        assert_eq!(fill("origin200.1", 256), Some(vec![128, 128]));
        let fast = "origin200.1.r12000-270mhz-4mb";
        assert_eq!(fill(fast, 256), Some(vec![256]));
        // Equal pairs, and exactly two banks in a Fuel.
        assert_eq!(fill("fuel.1", 512), Some(vec![256, 256]));
        assert_eq!(fill("fuel.1", 256), None);
        assert_eq!(fill("tezro.4", 4096), Some(vec![1024; 4]));
        assert_eq!(fill("origin3200.4-4", 1536), Some(vec![512, 512, 256, 256]));
    }

    #[test]
    fn every_machine_takes_the_memory_it_offers_and_its_default() {
        for build in machines().builds {
            let memory = &build.memory;
            assert!(memory.accepted.contains(&memory.default), "{}", build.id);
            for &mib in &memory.accepted {
                let banks = banks_for(&build, mib).unwrap();
                assert_eq!(banks.iter().sum::<u32>(), mib, "{}", build.id);
            }
        }
    }

    #[test]
    fn the_exceptions_name_only_what_iris_builds() {
        let machines = machines();
        for machine in &vocabulary::get().iris.machines {
            assert!(
                machines.machine(&machine.product).is_some(),
                "{}",
                machine.product
            );
        }
        for processor in &vocabulary::get().iris.processors {
            for product in &processor.products {
                let machine = machines.machine(product).unwrap();
                assert!(machine.processors.iter().any(|p| p.id == processor.id));
            }
        }
        let slots = machines.builds.iter().filter_map(|b| b.graphics.as_ref());
        let offered: BTreeSet<_> = slots
            .flat_map(|g| &g.slots[0].families)
            .flat_map(|f| {
                f.products
                    .iter()
                    .map(|p| (f.family.as_str(), p.product.as_str()))
            })
            .collect();
        assert!(vocabulary::get().iris.stand_ins.is_empty());
        for (family, product) in offered {
            assert!(vocabulary::get().graphics_name(family, product).is_some());
        }
    }

    /// A preset both engines could make would go to iris, whatever QEMU has.
    #[test]
    fn iris_takes_only_its_own_presets() {
        let presets = origami_machine::profiles::presets(&machines());
        let names: Vec<_> = presets.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["indy", "indigo2", "octane2-iris"]);
    }

    /// Where both engines keep a chip's contents, the file is the same.
    #[test]
    fn stores_lines_and_slots_have_qemus_names() {
        let reply = include_str!("../../../tests/fixtures/describe-mips64.json");
        let qemu = Description::read("qemu", serde_json::from_str(reply).unwrap()).unwrap();
        let mut compared = 0;
        for product in machines().machines {
            let first = |builds: Vec<Build>| builds.into_iter().find(|b| b.product == product.name);
            let ours = first(machines().builds).unwrap();
            let Some(theirs) = first(qemu.builds.clone()) else {
                continue;
            };
            compared += 1;
            let product = &product.name;
            for store in &ours.stores {
                let theirs = theirs.stores.iter().find(|s| s.name == store.name);
                let theirs = theirs.expect(&store.name);
                assert_eq!(
                    (theirs.size, theirs.file()),
                    (store.size, store.file()),
                    "{product}"
                );
                assert_eq!(theirs.listed_file(), store.listed_file(), "{product}");
            }
            for line in &ours.consoles {
                let theirs = theirs.consoles.iter().find(|l| l.chardev == line.chardev);
                let theirs = theirs.expect(product);
                assert_eq!(
                    (&theirs.kind, &theirs.at),
                    (&line.kind, &line.at),
                    "{product}"
                );
            }
            for (ours, theirs) in ours.scsi_buses.iter().zip(&theirs.scsi_buses) {
                assert_eq!(
                    (&ours.bus, ours.kind == "fc-loop"),
                    (&theirs.bus, theirs.kind == "fc-loop")
                );
            }
            let clock = theirs.stores.iter().any(|s| s.name == "nvram0-clock");
            assert_eq!(
                ours.stores.iter().any(|s| s.name == "nvram0"),
                clock,
                "{product}"
            );
            assert_eq!(ours.networks[0].kind, theirs.networks[0].kind);
            assert_eq!(ours.networks[0].interface, theirs.networks[0].interface);
            if let Some(graphics) = &ours.graphics {
                let slots = &theirs.graphics.as_ref().unwrap().slots;
                assert!(
                    slots.iter().any(|s| s.name == graphics.slots[0].name),
                    "{product}"
                );
            }
            // Where both have the size, it is of the same modules, as they come.
            if theirs.cpus_per_node == ours.cpus_per_node && !ours.modules.is_empty() {
                assert_eq!(
                    (&theirs.modules, &theirs.cables),
                    (&ours.modules, &ours.cables)
                );
            }
        }
        assert_eq!(compared, 11);
    }

    #[test]
    fn an_octane2_is_an_r10000_here_and_an_r12000_on_qemu() {
        let ours = build("octane2.1").unwrap();
        assert_eq!(ours.processor.id, "r10000-195mhz-1mb");
        // One made before iris offered a choice stored this id.
        let stored = build("octane2.1.r10000-195mhz").unwrap();
        assert_eq!(stored.processor, ours.processor);
        let as_qemu = build("octane2.1.r12000-360mhz-2mb").unwrap();
        let iris = Iris::built_in();
        assert_eq!(
            iris.model(&as_qemu).unwrap().cpu(&as_qemu).unwrap(),
            "r12000_360"
        );
    }

    #[test]
    fn a_new_o2_has_an_r10000_and_one_made_with_an_r5000_keeps_it() {
        let processor = |id: &str| build(id).unwrap().processor.id;
        assert_eq!(processor("o2.1"), "r10000-195mhz-1mb");
        assert_eq!(processor("o2.1.r5000-180mhz-0mb"), "r5000-180mhz-0mb");
    }

    #[test]
    fn a_new_tezro_is_said_to_have_the_display_it_gets() {
        let build = build("tezro.4").unwrap();
        assert_eq!(build.engine[ENGINE]["display"], true);
        let pipes = origami_machine::graphics::select(&build, &Default::default()).unwrap();
        assert_eq!(pipes[0].product, "v12");
    }

    #[test]
    fn a_machine_that_recorded_no_board_keeps_the_one_it_had() {
        let (iris, machines) = (Iris::built_in(), machines());
        for (model, board) in [
            ("indy", "newport"),
            ("indigo2", "newport"),
            ("octane2", "vpro"),
        ] {
            let old = format!(
                "format = 5\n[engine]\nid = \"iris\"\n[machine]\nmodel = \"{model}\"\n\
                 topology = \"{model}\"\nnodes = 1\ncpus_per_node = 1\n\
                 memory_per_node = \"128MiB\"\n"
            );
            let mut file = origami_machine::MachineFile::parse(&old).unwrap();
            assert_eq!(machines.check(&file), []);
            let build = machines.build(&file.machine).unwrap();
            let model = iris.model(&build).unwrap();
            let device = |pipes: &[Pipe]| model.graphics(pipes).unwrap()["type"].clone();
            assert_eq!(device(&file.pipe).as_str(), Some(board));
            // Without one, only a machine iris runs bare is built.
            file.pipe.clear();
            assert_eq!(machines.check(&file).is_empty(), model.runs_bare());
            assert_eq!(device(&file.pipe).as_str(), Some("none"));
        }
    }

    #[test]
    fn the_indy_and_indigo2_install_nothing_after_6_5_22() {
        use origami_machine::install::releases_for;
        for build in machines().builds {
            let names: Vec<_> = releases_for(&build).iter().map(|r| r.name).collect();
            match build.product.as_str() {
                "indy" | "indigo2" => assert_eq!(names, ["6.5.22", "6.2", "5.3"], "{}", build.id),
                "octane2" => assert_eq!(names, ["6.5.30", "6.5.22"]),
                _ => (),
            }
        }
    }

    #[test]
    fn a_plain_machine_has_a_plain_label_and_a_plain_id() {
        let label = |id: &str| {
            let build = build(id).unwrap();
            assert_eq!(build.id.to_string(), id);
            origami_machine::listing::build_label(&build)
        };
        assert_eq!(label("indy.1"), "Indy, 1 CPU");
        assert_eq!(label("indigo2.1"), "Indigo2, 1 CPU");
        assert_eq!(label("octane2.1"), "Octane2, 1 CPU");
        assert_eq!(
            label("indy.1.r5000-180mhz-0mb"),
            "Indy, 1 CPU, R5000 180 MHz"
        );
    }

    #[test]
    fn iriss_machines_keep_their_environment_in_the_first_nvram() {
        let machines = machines();
        let has = |build: &&Build| build.stores.iter().any(|store| store.name == "nvram0");
        let builds: Vec<_> = machines.builds.iter().filter(has).collect();
        assert!(!builds.is_empty());
        for build in builds {
            let store = origami_machine::nvram::environment(build).unwrap();
            assert_eq!(store.name, "nvram0", "{}", build.id);
        }
    }

    /// One listed for QEMU has its bricks and files by location, which iris has to follow.
    #[test]
    fn a_listed_machine_runs_where_its_bricks_make_one_of_iriss_own() {
        let machines = machines();
        let file = |modules: &str| {
            let text = format!(
                "format = 6\nproduct = \"origin3200\"\n\
                 memory_per_node = \"1024MiB\"\n{modules}"
            );
            origami_machine::MachineFile::parse(&text).unwrap().machine
        };
        let brick = |at: &str, kind: &str, nodes: &str| {
            format!("[[module]]\nat = \"{at}\"\ntype = \"{kind}\"\n{nodes}\n")
        };
        // A size iris always has is named by location too where it is listed.
        let one = brick("001c04", "c-brick", "nodes = [2]") + &brick("001i14", "i-brick", "");
        let build = machines.build(&file(&one)).unwrap();
        assert_eq!(build.stores[0].file(), "001i14-nvram0.raw");
        let cable = |a: &str, b: &str| format!("[[cable]]\nends = [\"{a}\", \"{b}\"]\n");
        let bricks = brick("002i20", "i-brick", "")
            + &brick("002c13", "c-brick", "nodes = [2]")
            + &brick("002c10", "c-brick", "nodes = [2]");
        let build = machines.build(&file(&bricks)).unwrap();
        assert_eq!(build.cpus_per_node, [2, 2]);
        assert_eq!(build.stores[0].file(), "002i20-nvram0.raw");
        assert_eq!(build.consoles[0].chardev.as_deref(), Some("002c13/l1"));
        // The console is on the C-brick the I-brick is cabled to.
        let cabled = cable("002c10/link", "002c13/link") + &cable("002i20/a", "002c10/xio");
        let build = machines.build(&file(&(bricks.clone() + &cabled))).unwrap();
        assert_eq!(build.consoles[0].chardev.as_deref(), Some("002c10/l1"));

        let error = |modules: &str| machines.build(&file(modules)).unwrap_err().to_string();
        let router = bricks.clone() + &brick("002r16", "r-brick", "");
        assert!(
            error(&router).contains("C-bricks and one each of i-brick"),
            "{}",
            error(&router)
        );
        let loose = bricks.clone() + &cable("002c10/link", "002c13/link");
        assert!(
            error(&loose).contains("standard cabling"),
            "{}",
            error(&loose)
        );
        let uneven = bricks.replacen("[2]", "[4]", 1);
        assert_eq!(
            machines.build(&file(&uneven)).unwrap().cpus_per_node,
            [4, 2]
        );
        let odd = bricks.replacen("[2]", "[3]", 1);
        assert!(
            error(&odd).contains("on a node board, not 3"),
            "{}",
            error(&odd)
        );
    }
}
