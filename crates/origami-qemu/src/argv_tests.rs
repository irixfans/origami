//! The command line of every configuration in the fixture, recorded.
//! `ORIGAMI_UPDATE_SNAPSHOT=1` rewrites the record.

use crate::init::init_arguments;
use crate::runtime::{self, Display};
use crate::test_machines;
use origami_machine::graphics::{self, Request};
use origami_machine::{mac, model, Build, Description, Drive, Identity};
use serde_json::json;
use std::fmt::Write;
use std::path::Path;

const RECORD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/argv.txt");

fn drive(bus: u32, target: u32, ide: bool) -> Drive {
    Drive {
        name: format!("disk{bus}"),
        kind: "disk".into(),
        bus,
        target,
        image: format!("drives/disk{bus}.raw"),
        read_only: false,
        overlay: false,
        vendor: (!ide).then(|| "SGI".into()),
        product: None,
        serial: Some("S1".into()),
        vendor_specific: None,
    }
}

/// The shift QEMU gives a machine that counts instructions by default. 11.1.90-19
/// describes the Indigo as counting too; later builds do not.
fn counted_shift(product: &str) -> Option<u32> {
    match product {
        "indigo" => Some(5),
        "o2" | "o2plus" => Some(3),
        _ => None,
    }
}

/// `build` as it is, or both with and without counting where QEMU has had it so.
fn forms(build: &Build) -> Vec<(String, Build)> {
    let Some(shift) = counted_shift(&build.product) else {
        return vec![(build.id.to_string(), build.clone())];
    };
    let clocks = [
        json!({"default-icount-shift": shift, "default-icount-sleep": true, "default-rtc": "vm",
            "icount-off": true, "icount-shifts": [shift], "rtc": ["vm"]}),
        json!({"default-rtc": "vm", "icount-off": true, "icount-shifts": [],
            "rtc": ["host", "vm"]}),
    ];
    let with = |(clock, form): (serde_json::Value, &str)| {
        let mut build = build.clone();
        build.clock = Some(serde_json::from_value(clock).unwrap());
        (format!("{} {form}", build.id), build)
    };
    let names = ["counting", "not counting"];
    clocks.into_iter().zip(names).map(with).collect()
}

/// Two launches of `build`: as created, and with a disk on every bus, the
/// last console line and one VNC server.
fn launches(machines: &Description, name: &str, build: &Build) -> String {
    let request = Request::default();
    let pipes = graphics::select(build, &request).unwrap();
    let mut machine = model::Machine::from_build(
        build,
        None,
        Some(Identity::new(&mac::from_emu_id(build, 2).unwrap(), Some(2))),
        pipes,
        Default::default(),
    );
    let dir = Path::new("/m");
    let mut out = format!("{name}\n");
    let mut write = |name: &str, args: &[String]| {
        // Windows joins paths with a backslash.
        writeln!(out, "  {name}: {}", args.join(" ").replace('\\', "/")).unwrap();
    };
    let init: Vec<String> = init_arguments(build, Path::new("/p"), None, Path::new("/m/state"))
        .unwrap()
        .into_iter()
        .map(|arg| arg.into_string().unwrap())
        .collect();
    write("init", &init);
    let plain = runtime::arguments(machines, dir, &machine.to_file(), build, Display::None);
    write("plain", &plain.unwrap());
    machine.drives = build
        .scsi_buses
        .iter()
        .enumerate()
        .map(|(bus, adapter)| drive(bus as u32, adapter.targets[0], adapter.is_ide()))
        .collect();
    machine.console = origami_machine::serial::console_choices(build)
        .pop()
        .map(|port| port.name);
    machine.engine.set_host_gpu(true);
    let file = machine.to_file();
    let full = runtime::arguments(machines, dir, &file, build, Display::Vnc { port: 5901 });
    write("full", &full.unwrap());
    out
}

#[test]
fn every_configuration_keeps_its_command_line() {
    let machines = test_machines();
    let mut all: Vec<String> = machines
        .builds
        .iter()
        .filter(|build| build.nodes <= 16)
        .flat_map(forms)
        .map(|(name, build)| launches(&machines, &name, &build))
        .collect();
    assert_eq!(all.len(), 78);
    all.sort();
    let text = all.concat();
    if std::env::var_os("ORIGAMI_UPDATE_SNAPSHOT").is_some() {
        std::fs::write(RECORD, &text).unwrap();
    }
    let recorded = std::fs::read_to_string(RECORD).unwrap();
    for (now, then) in text.lines().zip(recorded.lines()) {
        assert_eq!(now, then);
    }
    assert_eq!(text.lines().count(), recorded.lines().count());
}

/// QEMU takes the last of two values for an option, without a word.
#[test]
fn no_launch_gives_a_machine_option_twice() {
    let machines = test_machines();
    for (name, build) in machines.builds.iter().flat_map(forms) {
        let text = launches(&machines, &name, &build);
        let mut args = text.split_whitespace();
        for launch in ["plain", "full"] {
            args.find(|arg| *arg == "-M").expect(launch);
            let machine = args.next().unwrap();
            let mut seen = std::collections::HashSet::new();
            for option in machine.split(',').skip(1) {
                let key = option.split('=').next().unwrap();
                assert!(seen.insert(key), "{name} {launch}: {key} twice");
            }
        }
    }
}

#[test]
fn the_indigo_and_the_o2_count_as_the_description_says() {
    let machines = test_machines();
    let ids = [("indigo.1", 5), ("indigo.1.r3000a-33-0m", 5), ("o2.1", 3)];
    for (id, shift) in ids {
        let build = crate::test_build(&machines, id);
        let lines = forms(&build).into_iter().map(|(name, build)| {
            let launches = launches(&machines, &name, &build);
            launches.lines().nth(2).unwrap().to_owned()
        });
        let [counting, plain] = lines.collect::<Vec<_>>().try_into().unwrap();
        let count = format!(" -icount shift={shift},align=on,sleep=on -rtc clock=vm");
        assert!(counting.contains(&count), "{counting}");
        let uncounted = counting.replace(&count, "");
        assert_eq!(uncounted.replace("tcg,thread=single", "tcg"), plain);
    }
}
