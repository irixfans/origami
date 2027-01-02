//! A machine as an iris configuration.

use crate::describe::{Iris, Model};
use origami_machine::addressing::Addresses;
use origami_machine::describe::Problem;
use origami_machine::dir::MachineDir;
use origami_machine::modules::board_name;
use origami_machine::stores::state_path;
use origami_machine::{Build, Drive, MachineFile, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use toml::Table;

/// Refuse what iris cannot run, in the model's words.
pub fn check(build: &Build, file: &MachineFile) -> Result<()> {
    check_mode(build, file, false)
}

pub fn check_private(build: &Build, file: &MachineFile) -> Result<()> {
    check_mode(build, file, true)
}

const NO_ENDPOINT: &str = "private network needs endpoint";

fn no_network(mode: &str) -> origami_machine::Error {
    format!("iris machines take user or private networking only, not {mode}").into()
}

/// What a separate iris refuses of the network. Shares bring a private network of their own.
pub(crate) fn check_network(file: &MachineFile) -> Result<()> {
    match file.network.mode.as_str() {
        "none" | "user" => Ok(()),
        "private" if file.network.endpoint.is_some() || !file.share.is_empty() => Ok(()),
        "private" => Err(NO_ENDPOINT.into()),
        mode => Err(no_network(mode)),
    }
}

pub(crate) fn check_private_console(model: &Model<'_>) -> Result<()> {
    if model.names.l1 {
        return Err("Iris can't run this machine on Android yet".into());
    }
    Ok(())
}

fn check_mode(build: &Build, file: &MachineFile, private: bool) -> Result<()> {
    // Iris has not been run with no disc in a CD drive.
    if let Some(drive) = file.drive.iter().find(|d| d.image.is_empty()) {
        return Err(origami_machine::missing_image(drive).into());
    }
    let iris = Iris::built_in();
    let model = iris.model(build)?;
    if private {
        if file.engine.has_developer_options() {
            return Err("private runner does not allow developer options".into());
        }
        check_private_console(&model)?;
    }
    if private
        && (!matches!(file.network.mode.as_str(), "none" | "user" | "private")
            || (file.network.mode == "private" && file.network.endpoint.is_some()))
    {
        return Err(
            "private Iris runners require offline, user, or hosted private networking".into(),
        );
    }
    if !private && !matches!(file.network.mode.as_str(), "user" | "private") {
        return Err(no_network(&file.network.mode));
    }
    if !private && file.network.mode == "private" && file.network.endpoint.is_none() {
        return Err(NO_ENDPOINT.into());
    }
    if !file.share.is_empty() && !matches!(file.network.mode.as_str(), "user" | "private") {
        return Err("iris shares require user or hosted private networking".into());
    }
    check_drives(&model, file)?;
    let console = model.names.console();
    if file
        .machine
        .console
        .as_deref()
        // A machine that lists its modules names the line's module too.
        .is_some_and(|c| c.rsplit('/').next() != Some(console))
    {
        return Err(format!("the PROM console of an iris {} is {console}", build.product).into());
    }
    Ok(())
}

pub(crate) fn check_drives(model: &Model<'_>, file: &MachineFile) -> Result<()> {
    for drive in &file.drive {
        if drive.kind == "tape" {
            return Err(format!("iris machines have no tape drive ({})", drive.name).into());
        }
        model.drive_slot(drive)?;
    }
    Ok(())
}

/// iris's number for a drive: the second bus's targets start at 16.
pub(crate) fn drive_id(drive: &Drive) -> u32 {
    drive.bus * 16 + drive.target
}

/// The PROM console a new machine is seeded with: the graphics head, since every
/// iris configuration has one, unless its first-boot settings name the serial line.
pub fn prom_console(file: &MachineFile) -> u8 {
    match file.firstboot.as_ref().and_then(|f| f.nvram.get("console")) {
        Some(c) if c == "d" => b'd',
        _ => b'g',
    }
}

/// What one run gives its machine of the host.
pub(crate) struct Run<'a> {
    /// The directory whose `state` has the stores.
    pub state: &'a Path,
    pub prom: Option<PathBuf>,
    /// The host's end of `serial1` and `serial2`, as `tcp:PORT` or `unix:PATH`.
    pub lines: [Option<String>; 2],
    pub l1_port: Option<u16>,
    pub monitor_port: u16,
    /// Without one, a machine that can runs without its graphics board.
    pub display: bool,
    pub no_audio: bool,
    /// The guest's stream of a share switch, `unix:PATH` or `tcp:HOST:PORT`.
    pub guest: Option<&'a str>,
    pub drives: Vec<(&'a Drive, Image)>,
}

/// The image iris opens for a drive.
pub(crate) struct Image {
    pub path: PathBuf,
    pub overlay: bool,
    /// The CHD that takes the writes, where iris does not choose it.
    pub diff: Option<PathBuf>,
}

/// An iris configuration, and the part of our machine each device in it is.
pub(crate) struct Rendered {
    pub text: String,
    devices: Vec<String>,
    modules: Vec<origami_machine::modules::Module>,
}

/// A problem as iris reports it.
#[derive(Deserialize)]
struct Reported {
    code: String,
    key: String,
    message: String,
}

/// `modules[2].at` as `modules`, 2 and `at`.
fn split_key(key: &str) -> (&str, Option<usize>, &str) {
    let (head, rest) = key.split_once('.').unwrap_or((key, ""));
    match head.split_once('[') {
        Some((name, index)) => (name, index.trim_end_matches(']').parse().ok(), rest),
        None => (head, None, rest),
    }
}

impl Rendered {
    /// What iris found wrong with it, by the machine's own parts.
    pub fn problems(&self, reported: serde_json::Value) -> Result<Vec<Problem>> {
        let reported: Vec<Reported> = serde_json::from_value(reported)?;
        let problems = reported.into_iter();
        Ok(problems
            .map(|p| Problem::new(&p.code, &self.part(&p.key), p.message))
            .collect())
    }

    /// An error that says what iris found wrong, if anything.
    pub fn refuse(&self, reported: serde_json::Value) -> Result<()> {
        let problems = self.problems(reported)?.into_iter();
        let problems: Vec<_> = problems
            .map(|p| match p.part.as_str() {
                "system" => p.message,
                part => format!("{part}: {}", p.message),
            })
            .collect();
        match problems.is_empty() {
            true => Ok(()),
            false => Err(format!("iris cannot run this machine: {}", problems.join("; ")).into()),
        }
    }

    /// The part of the machine that `key` of the configuration is about.
    fn part(&self, key: &str) -> String {
        let part = match split_key(key) {
            ("devices", Some(index), _) => self.devices.get(index).cloned(),
            ("modules", Some(index), rest) => match split_key(rest) {
                ("nodes", Some(node), rest) => {
                    let before = self.modules.iter().take(index).map(|m| m.nodes.len());
                    let name = board_name(&self.modules, before.sum::<usize>() + node);
                    let memory = split_key(rest).0 == "banks";
                    Some(format!(
                        "{}/{name}",
                        if memory { "memory" } else { "processor" }
                    ))
                }
                _ => self.modules.get(index).map(|module| module.at.clone()),
            },
            ("banks", ..) => Some("memory".into()),
            ("machine", _, "cpu" | "cpus" | "nodes") => Some("processor".into()),
            _ => None,
        };
        part.unwrap_or_else(|| "system".into())
    }
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

fn table<const N: usize>(entries: [(&str, toml::Value); N]) -> Table {
    entries
        .map(|(key, value)| (key.to_owned(), value))
        .into_iter()
        .collect()
}

/// The iris configuration of `file`, which `build` describes, in `dir`.
pub(crate) fn render(
    iris: &Iris,
    build: &Build,
    file: &MachineFile,
    dir: &MachineDir,
    run: Run<'_>,
) -> Result<Rendered> {
    let model = iris.model(build)?;
    let banks = model.banks(build, origami_machine::memory_mib(&file.machine)?)?;
    let prom = run.prom.as_deref().map_or("(embedded)".into(), text);
    let mut config = table([
        ("prom", prom.into()),
        (
            "banks",
            banks.into_iter().map(i64::from).collect::<Vec<_>>().into(),
        ),
        ("headless", (!run.display).into()),
        ("no_audio", run.no_audio.into()),
        ("monitor_port", i64::from(run.monitor_port).into()),
        ("nat_subnet", Addresses::of(file)?.cidr().into()),
    ]);
    let mut machine = table([
        ("profile", model.profile().into()),
        ("cpu", model.cpu(build)?.into()),
    ]);
    for (key, store) in model.files(build) {
        // iris saves an Indigo2's clock chip, which QEMU's machine has no file for.
        let spare = || run.state.join("state/iris-nvram.raw");
        let path = store.map_or_else(spare, |store| state_path(run.state, store));
        // Only an O2 names its flash here. Such an iris has it in `nvram`, and the
        // clock chip beside it, where `Clocks` puts it.
        let key = match key {
            "machine.flash" if iris.assumed => "nvram",
            "machine.rtc" if iris.assumed => continue,
            key => key,
        };
        match key.strip_prefix("machine.") {
            Some(key) => machine.insert(key.into(), text(&path).into()),
            None => config.insert(key.into(), text(&path).into()),
        };
    }
    if let Some(port) = run.l1_port {
        machine.insert("l1_port".into(), i64::from(port).into());
    }
    if model.lists_modules() && !iris.assumed {
        let modules = build.modules.iter().map(|module| {
            let nodes = module
                .nodes
                .iter()
                .map(|cpus| toml::Value::from(table([("cpus", i64::from(*cpus).into())])));
            let mut entry = table([
                ("at", module.at.clone().into()),
                ("type", module.kind.clone().into()),
            ]);
            if !module.nodes.is_empty() {
                entry.insert("nodes".into(), nodes.collect::<Vec<_>>().into());
            }
            entry
        });
        config.insert("modules".into(), modules.collect::<Vec<_>>().into());
        let cables = build.cables.iter();
        let cables = cables.map(|cable| table([("ends", cable.ends.to_vec().into())]));
        config.insert("cables".into(), cables.collect::<Vec<_>>().into());
    } else {
        machine.insert("cpus".into(), i64::from(build.cpus_per_node[0]).into());
        if model.lists_modules() {
            machine.insert("nodes".into(), i64::from(build.nodes).into());
        }
    }
    config.insert("machine".into(), machine.into());
    if file.network.mode == "user" && run.guest.is_none() && !file.network.forward.is_empty() {
        let rules = file.network.forward.iter().map(|rule| {
            table([
                ("proto", rule.protocol.clone().into()),
                ("host_port", i64::from(rule.host_port).into()),
                ("guest_port", i64::from(rule.guest_port).into()),
                ("bind", "localhost".into()),
            ])
        });
        config.insert("port_forward".into(), rules.collect::<Vec<_>>().into());
    }

    let mut devices = vec![];
    for (slot, line) in ["serial1", "serial2"].into_iter().zip(run.lines) {
        let entry = match line {
            Some(line) => table([
                ("type", "serial".into()),
                ("at", slot.into()),
                ("backend", vec![line].into()),
            ]),
            None => table([("type", "none".into()), ("at", slot.into())]),
        };
        devices.push(("system".into(), entry));
    }
    // A private network is the install server's, which iris joins as a client.
    let network = &file.network;
    let backend = match (network.mode.as_str(), &network.endpoint, run.guest) {
        ("none", ..) => None,
        (_, _, Some(guest)) => Some(format!("stream:{guest}")),
        ("private", Some(tcp), _) if tcp.starts_with("tcp:") => Some(format!("stream:{tcp}")),
        ("private", Some(socket), _) => Some(format!("stream:unix:{}", text(&dir.resolve(socket)))),
        ("user", ..) => Some("nat".into()),
        ("private", ..) => return Err(NO_ENDPOINT.into()),
        (mode, ..) => return Err(no_network(mode)),
    };
    let mac = file.identity.as_ref().map(|identity| identity.mac.as_str());
    let entry = match backend {
        Some(backend) => table([
            ("type", "net".into()),
            ("at", "ethernet".into()),
            ("backend", backend.into()),
            ("mac", mac.unwrap_or(crate::nvram::DEFAULT_MAC).into()),
        ]),
        None => table([("type", "none".into()), ("at", "ethernet".into())]),
    };
    devices.push(("system".into(), entry));
    let pipes = match run.display || !model.runs_bare() {
        true => &file.pipe[..],
        false => &[],
    };
    let mut raster = file
        .engine
        .developer()?
        .and_then(|options| options.iris_raster)
        .map(|backend| match backend {
            origami_machine::model::DeveloperIrisRaster::Wgpu => "wgpu",
        });
    if let (Some(graphics), Some(entry)) = (&build.graphics, model.graphics(pipes)) {
        devices.push((format!("graphics/{}", graphics.slots[0].name), entry));
        // The raster runs on the CPU threads by default.
        raster.get_or_insert("cpu");
    }
    if let Some(raster) = raster {
        config.insert("graphics".into(), table([("raster", raster.into())]).into());
    }
    for (drive, image) in run.drives {
        let kind = if drive.kind == "cdrom" {
            "cdrom"
        } else {
            "hdd"
        };
        let mut entry = table([
            ("type", kind.into()),
            ("at", model.drive_slot(drive)?.into()),
            ("path", text(&image.path).into()),
        ]);
        if image.overlay {
            entry.insert("overlay".into(), true.into());
        }
        if let Some(diff) = image.diff {
            entry.insert("chd_diff_path".into(), text(&diff).into());
        }
        devices.push((format!("drive/{}", drive.name), entry));
    }
    let (parts, devices): (_, Vec<_>) = devices.into_iter().unzip();
    config.insert("devices".into(), devices.into());
    Ok(Rendered {
        text: toml::to_string(&config)?,
        devices: parts,
        modules: build.modules.clone(),
    })
}

/// What the linked iris is given of the host.
#[cfg(any(test, feature = "runner"))]
#[derive(Default)]
pub(crate) struct Host<'a> {
    /// Whether the runner keeps to private sockets.
    pub private: bool,
    /// As [`Run::guest`].
    pub guest: Option<&'a str>,
    pub no_audio: bool,
    /// The CHD that takes the writes of each drive, by [`drive_id`].
    pub diffs: &'a [(u32, PathBuf)],
}

/// The configuration of a run in the linked iris.
#[cfg(any(test, feature = "runner"))]
pub(crate) fn for_runner(
    build: &Build,
    file: &MachineFile,
    dir: &MachineDir,
    host: &Host<'_>,
) -> Result<Rendered> {
    check_mode(build, file, host.private)?;
    let iris = Iris::built_in();
    let drives = file.drive.iter().map(|drive| {
        let diff = host.diffs.iter().find(|(id, _)| *id == drive_id(drive));
        let diff = diff.filter(|_| drive.overlay).map(|(_, path)| path.clone());
        if drive.overlay && host.private && diff.is_none() {
            return Err("private CHD diff path is missing".into());
        }
        let image = Image {
            path: dir.resolve(&drive.image),
            overlay: drive.overlay,
            diff,
        };
        Ok((drive, image))
    });
    let prom = dir.path().join("state/iris-prom.bin");
    let run = Run {
        state: dir.path(),
        prom: prom.is_file().then_some(prom),
        // The runner is the host end of every line, and moves the monitor.
        lines: [None, None],
        l1_port: None,
        monitor_port: 0,
        display: true,
        no_audio: host.no_audio,
        guest: host.guest,
        drives: drives.collect::<Result<_>>()?,
    };
    render(&iris, build, file, dir, run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use origami_machine::model::Machine;

    fn indy() -> (Build, MachineFile) {
        built("indy")
    }

    fn built(product: &str) -> (Build, MachineFile) {
        let machines = crate::describe::description(&Iris::built_in());
        let build = machines.builds.iter().find(|b| b.product == product);
        let build = build.unwrap().clone();
        let mut machine = Machine::from_build(&build, None, None, vec![], Default::default());
        machine.engine.id = crate::ENGINE.into();
        (build, machine.to_file())
    }

    fn text(build: &Build, file: &MachineFile, host: &Host<'_>) -> Result<String> {
        for_runner(build, file, &MachineDir::new("/m"), host).map(|r| r.text)
    }

    /// What the runner of a private app gives iris.
    fn private<'a>() -> Host<'a> {
        Host {
            private: true,
            ..Default::default()
        }
    }

    fn drive(name: &str, kind: &str, target: u32) -> Drive {
        Drive {
            name: name.into(),
            kind: kind.into(),
            bus: 0,
            target,
            image: format!("/{name}.chd"),
            read_only: false,
            overlay: kind == "disk",
            vendor: None,
            product: None,
            serial: None,
            vendor_specific: None,
        }
    }

    /// Every kind of machine as iris is given it, to look over a change by.
    #[test]
    fn generated_configurations_are_unchanged() {
        let machines = crate::describe::description(&Iris::built_in());
        let mut all = String::new();
        for id in [
            "indy.1",
            "indigo2.1",
            "o2.1",
            "octane2.1",
            "origin200.2",
            "onyx2-deskside.1-1",
            "tezro.4",
            "onyx3000.4-4",
        ] {
            let build = machines.configuration(&id.parse().unwrap()).unwrap();
            let pipes = origami_machine::graphics::select(&build, &Default::default());
            let machine =
                Machine::from_build(&build, None, None, pipes.unwrap(), Default::default());
            let mut file = machine.to_file();
            file.identity = None;
            file.drive.push(drive("disk1", "disk", 1));
            if id == "octane2.1" {
                file.drive.push(drive("cdrom1", "cdrom", 4));
            }
            let host = Host::default();
            all += &format!("## {id}\n{}\n", text(&build, &file, &host).unwrap());
        }
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/iris-toml.txt"
        );
        if std::env::var_os("ORIGAMI_UPDATE_SNAPSHOT").is_some() {
            std::fs::write(path, &all).unwrap();
        }
        let expected = std::fs::read_to_string(path).unwrap();
        for (now, then) in all.lines().zip(expected.lines()) {
            assert_eq!(now, then);
        }
        assert_eq!(all.len(), expected.len());
    }

    #[test]
    fn developer_iris_raster_is_rendered() {
        let (build, mut file) = built("onyx2-deskside");
        let options = origami_machine::model::DeveloperOptions {
            iris_raster: Some(origami_machine::model::DeveloperIrisRaster::Wgpu),
            ..Default::default()
        };
        file.engine
            .private
            .insert("developer".into(), toml::Value::try_from(options).unwrap());
        let config: toml::Table =
            toml::from_str(&text(&build, &file, &Host::default()).unwrap()).unwrap();
        assert_eq!(config["graphics"]["raster"].as_str(), Some("wgpu"));
        assert!(check_private(&build, &file)
            .unwrap_err()
            .to_string()
            .contains("does not allow developer options"));
    }

    #[test]
    fn a_problem_names_the_part_of_the_machine_the_key_is_for() {
        let brick = |at: &str, nodes: &[u32]| origami_machine::modules::Module {
            at: at.into(),
            kind: "c-brick".into(),
            nodes: nodes.to_vec(),
            partition: None,
        };
        let rendered = Rendered {
            text: String::new(),
            devices: vec!["system".into(), "graphics/io4".into(), "drive/disk1".into()],
            modules: vec![brick("001c04", &[4]), brick("001c07", &[2])],
        };
        for (key, part) in [
            ("machine.cpu", "processor"),
            ("machine.l1_port", "system"),
            ("banks[2]", "memory"),
            ("devices[1].model", "graphics/io4"),
            ("devices[2].path", "drive/disk1"),
            ("devices", "system"),
            ("modules[1].at", "001c07"),
            ("modules[1].nodes[0].cpus", "processor/001c07"),
            ("modules[0].nodes[0].banks[1]", "memory/001c04"),
            ("cables[0]", "system"),
            ("", "system"),
        ] {
            assert_eq!(rendered.part(key), part, "{key}");
        }
    }

    #[test]
    fn a_staged_prom_is_used_by_the_runner() {
        let (build, file) = indy();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("state")).unwrap();
        let prom = dir.path().join("state/iris-prom.bin");
        std::fs::write(&prom, b"prom").unwrap();
        let dir = MachineDir::new(dir.path());
        let rendered = for_runner(&build, &file, &dir, &Host::default()).unwrap();
        let config: Table = rendered.text.parse().unwrap();
        assert_eq!(config["prom"].as_str(), prom.to_str());
    }

    #[test]
    fn a_private_machine_has_its_own_diff() {
        let (build, mut file) = indy();
        file.network.mode = "none".into();
        file.drive.push(drive("disk1", "disk", 1));
        assert!(text(&build, &file, &private()).is_err(), "no diff");
        let diffs = [(1, "/private/diff.chd".into())];
        let host = Host {
            diffs: &diffs,
            ..private()
        };
        let config: Table = text(&build, &file, &host).unwrap().parse().unwrap();
        let expected: Table = "devices = [\
            { type = \"none\", at = \"serial1\" },\
            { type = \"none\", at = \"serial2\" },\
            { type = \"none\", at = \"ethernet\" },\
            { type = \"none\", at = \"graphics\" },\
            { type = \"hdd\", at = \"hpc3/c0/t1\", path = \"/disk1.chd\", overlay = true, \
              chd_diff_path = \"/private/diff.chd\" }]"
            .parse()
            .unwrap();
        assert_eq!(config["devices"], expected["devices"]);
    }

    #[test]
    fn a_diff_goes_to_the_drive_on_its_own_bus() {
        let (build, mut file) = built("octane");
        file.network.mode = "none".into();
        file.drive.push(Drive {
            bus: 1,
            ..drive("disk1", "disk", 1)
        });
        let diffs = [(1, "/other.chd".into()), (17, "/private/diff.chd".into())];
        let host = Host {
            diffs: &diffs,
            ..private()
        };
        let text = text(&build, &file, &host).unwrap();
        assert!(text.contains("\"/private/diff.chd\""), "{text}");
    }

    #[test]
    fn shares_keep_user_mode_and_join_the_switch() {
        let (build, mut file) = indy();
        file.share.push(origami_machine::Share {
            name: "shared".into(),
            path: "/private/shared".into(),
        });
        assert!(check_private(&build, &file).is_ok());
        assert!(check(&build, &file).is_ok());
        let host = Host {
            guest: Some("unix:/private/switch/guest"),
            ..private()
        };
        for mode in ["user", "private"] {
            file.network.mode = mode.into();
            let text = text(&build, &file, &host).unwrap();
            let stream = "backend = \"stream:unix:/private/switch/guest\"";
            assert!(text.contains(stream), "{text}");
        }
        for mode in ["tap", "none"] {
            file.network.mode = mode.into();
            assert!(check_private(&build, &file).is_err(), "{mode}");
        }
    }

    #[test]
    fn private_indy_allows_only_saved_offline_or_user_network() {
        let (build, mut file) = indy();
        assert!(text(&build, &file, &private())
            .unwrap()
            .contains("backend = \"nat\""));
        file.network.mode = "tap".into();
        assert!(check_private(&build, &file).is_err());
        file.network.mode = "private".into();
        assert!(check_private(&build, &file).is_ok());
        file.network.endpoint = Some("tcp:127.0.0.1:1234".into());
        assert!(check_private(&build, &file).is_err());
    }

    #[test]
    fn private_iris_user_nat_renders_only_loopback_forwards() {
        let (build, mut file) = indy();
        for protocol in ["tcp", "udp"] {
            file.network.forward.push(origami_machine::PortForward {
                name: protocol.into(),
                protocol: protocol.into(),
                host_port: 2222,
                guest_port: 22,
            });
        }
        let read = |file: &MachineFile, host: &Host<'_>| {
            toml::from_str::<toml::Table>(&text(&build, file, host).unwrap()).unwrap()
        };
        let config = read(&file, &private());
        let rules = config["port_forward"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        for (rule, protocol) in rules.iter().zip(["tcp", "udp"]) {
            assert_eq!(rule["proto"].as_str(), Some(protocol));
            assert_eq!(rule["bind"].as_str(), Some("localhost"));
        }
        let switch = Host {
            guest: Some("unix:/private/guest"),
            ..private()
        };
        assert!(!read(&file, &switch).contains_key("port_forward"));
        file.network.mode = "none".into();
        assert!(!read(&file, &private()).contains_key("port_forward"));
    }

    #[test]
    fn the_console_is_graphics_unless_first_boot_says_serial() {
        let (_, mut file) = indy();
        assert_eq!(prom_console(&file), b'g');
        let mut firstboot = origami_machine::model::FirstBoot::default();
        firstboot.nvram.insert("console".into(), "d".into());
        file.firstboot = Some(firstboot);
        assert_eq!(prom_console(&file), b'd');
    }

    #[test]
    fn a_private_network_is_a_stream_to_the_install_server() {
        let (build, mut file) = indy();
        let toml = |file: &MachineFile| text(&build, file, &Host::default());
        let refused = |file: &MachineFile| toml(file).unwrap_err().to_string();
        file.network.mode = "tap".into();
        assert!(refused(&file).contains("user or private networking"));
        file.network.mode = "private".into();
        assert!(refused(&file).contains("needs endpoint"));
        file.network.endpoint = Some("tcp:127.0.0.1:4000".into());
        assert!(toml(&file)
            .unwrap()
            .contains("\"stream:tcp:127.0.0.1:4000\""));
        // Windows reaches the install server over TCP; only Unix hosts serve a socket.
        #[cfg(unix)]
        {
            file.network.endpoint = Some("install.sock".into());
            assert!(toml(&file)
                .unwrap()
                .contains("\"stream:unix:/m/install.sock\""));
        }
    }

    #[test]
    fn an_empty_cd_drive_is_still_refused() {
        let (build, mut file) = indy();
        file.drive = vec![drive("cdrom", "cdrom", 4)];
        file.drive[0].read_only = true;
        check(&build, &file).unwrap();
        file.drive[0].image.clear();
        let refused = check(&build, &file).unwrap_err().to_string();
        assert!(refused.starts_with("no image on this host"), "{refused}");
    }
}
