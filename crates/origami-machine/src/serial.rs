//! The serial lines a machine's console can use.

use crate::describe::SerialLine;
use crate::{Build, Result};

/// The file in `logs` of the serial line `line`. A line of a module is named
/// `001i11/ioc3_a`, and a file name takes no slash.
pub fn log_name(line: &str) -> String {
    format!("serial-{}.log", line.replace('/', "-"))
}

/// The default console, which is not always on the first module.
pub(crate) fn default_line(build: &Build) -> Option<&SerialLine> {
    let consoles = build
        .consoles
        .iter()
        .filter(|line| line.kind == "console" && line.chardev.is_some() && line.serial.is_some());
    consoles.min_by_key(|line| line.node)
}

/// The serial lines a console can use, as (`-serial` index, name, whether it
/// is the primary console); of nodes but the first and the console's, only the
/// consoles of other partitions are offered.
fn console_ports(build: &Build) -> impl Iterator<Item = (usize, &str, bool)> {
    let console = default_line(build).map_or(0, |line| line.node);
    build
        .consoles
        .iter()
        .filter(move |line| match line.kind.as_str() {
            "console" => line.node == console,
            "second-port" | "tablet" => [0, console].contains(&line.node),
            "system-controller" => starts_a_partition(build, line),
            _ => false,
        })
        .filter_map(|line| {
            let name = line.chardev.as_deref()?;
            Some((line.serial? as usize, name, line.kind == "console"))
        })
}

/// Whether `line` is of the first module of a partition the default console is not in.
fn starts_a_partition(build: &Build, line: &SerialLine) -> bool {
    let partition = |at: &Option<String>| {
        let module = build.modules.iter().find(|m| Some(&m.at) == at.as_ref())?;
        module.partition
    };
    let Some(own) = partition(&line.at) else {
        return false;
    };
    let first = build.modules.iter().find(|m| m.partition == Some(own));
    first.map(|m| &m.at) == line.at.as_ref()
        && default_line(build).and_then(|line| partition(&line.at)) != Some(own)
}

/// A serial line a console can use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsolePort {
    pub name: String,
    /// Whether it is the machine's default console.
    pub primary: bool,
    /// The `-serial` index the line takes.
    pub index: usize,
    /// As [`SerialLine::start_input`].
    pub start_input: Vec<u8>,
}

/// The lines a console choice can name, in `-serial` order.
pub fn console_choices(build: &Build) -> Vec<ConsolePort> {
    console_ports(build)
        .map(|(index, name, primary)| ConsolePort {
            name: name.into(),
            primary,
            index,
            start_input: (build.consoles.iter())
                .find(|line| line.serial == Some(index as u32))
                .map_or_else(Vec::new, |line| line.start_input.clone()),
        })
        .collect()
}

/// The machine's default console: the machine list's line of kind console.
pub fn default_console(build: &Build) -> Result<&str> {
    console_ports(build)
        .find(|(_, _, primary)| *primary)
        .map(|(_, name, _)| name)
        .ok_or_else(|| format!("{} lists no console", build.product).into())
}

/// The `-serial` index of a console port, by default the machine list's.
pub fn console_line(build: &Build, port: Option<&str>) -> Result<usize> {
    let port = match port {
        Some(port) => port,
        None => default_console(build)?,
    };
    console_ports(build)
        .find(|(_, name, _)| *name == port)
        .map(|(index, _, _)| index)
        .ok_or_else(|| {
            let names: Vec<_> = console_ports(build).map(|(_, name, _)| name).collect();
            format!(
                "{} has no {port} console; choose {}. `origami config set --console default` \
                 replaces a saved one",
                build.product,
                names.join(" or ")
            )
            .into()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::origin300_module_1_last;
    use crate::{preset, test_machines};

    #[test]
    fn serial_lines_add_the_ports_the_console_list_leaves_out() {
        let machines = test_machines();
        let origin300 = preset(&machines, "origin300-2").unwrap();
        assert_eq!(
            console_ports(&origin300).collect::<Vec<_>>(),
            [(0, "l1", true), (1, "ioc3_a", false), (2, "ioc3_b", false)]
        );
    }

    #[test]
    fn console_line_follows_the_machine_list_and_choice() {
        let machines = test_machines();
        // Fuel's machine list entry gives l1 (its console), then IOC3 ports A and B.
        let fuel = &preset(&machines, "fuel-1").unwrap();
        assert_eq!(default_console(fuel).unwrap(), "l1");
        assert_eq!(
            console_ports(fuel).collect::<Vec<_>>(),
            [(0, "l1", true), (1, "ioc3_a", false), (2, "ioc3_b", false)]
        );
        assert_eq!(console_line(fuel, Some("ioc3_a")).unwrap(), 1);

        // Another node's ports are not offered.
        let mut origin2000 = preset(&machines, "origin2000-8").unwrap().clone();
        origin2000.consoles.push(SerialLine {
            kind: "second-port".into(),
            node: 1,
            chardev: Some("node1_ioc3_a".into()),
            serial: Some(4),
            start_input: vec![],
            at: None,
        });
        assert_eq!(
            console_ports(&origin2000).collect::<Vec<_>>(),
            [(0, "ioc3_a", true), (1, "ioc3_b", false)]
        );
        let error = console_line(&origin2000, Some("elsc"))
            .unwrap_err()
            .to_string();
        let fix = "ioc3_a or ioc3_b. `origami config set --console default` replaces";
        assert!(error.contains(fix), "{error}");
    }

    #[test]
    fn a_console_on_a_later_module_is_the_default() {
        let build = &origin300_module_1_last();
        assert_eq!(default_console(build).unwrap(), "1/l1");
        assert_eq!(console_line(build, None).unwrap(), 5);
        let ports: Vec<_> = console_ports(build).collect();
        let expected = [
            (1, "2/ioc3_a", false),
            (2, "2/ioc3_b", false),
            (5, "1/l1", true),
            (6, "1/ioc3_a", false),
            (7, "1/ioc3_b", false),
        ];
        assert_eq!(ports, expected);
    }

    #[test]
    fn a_partitions_own_console_is_offered() {
        let mut build = preset(&test_machines(), "fuel-1").unwrap();
        let module = |at: &str, partition| crate::Module {
            at: at.into(),
            kind: "c-brick".into(),
            nodes: vec![4],
            partition,
        };
        for line in &mut build.consoles {
            line.at = Some("001c04".into());
        }
        for (node, at) in [(1, "001c07"), (2, "001c10")] {
            build.consoles.push(SerialLine {
                kind: "system-controller".into(),
                node,
                chardev: Some(format!("{at}/l1")),
                serial: Some(4 + node),
                start_input: vec![4],
                at: Some(at.into()),
            });
        }
        let names = |build: &Build| -> Vec<_> {
            let choices = console_choices(build).into_iter();
            choices
                .map(|port| (port.index, port.name))
                .skip(3)
                .collect()
        };
        build.modules = ["001c04", "001c07", "001c10"]
            .map(|at| module(at, None))
            .into();
        assert_eq!(names(&build), []);
        for (index, partition) in [1, 2, 2].into_iter().enumerate() {
            build.modules[index].partition = Some(partition);
        }
        assert_eq!(names(&build), [(5, "001c07/l1".into())]);
        assert_eq!(console_choices(&build)[3].start_input, [4]);
        assert_eq!(default_console(&build).unwrap(), "l1");
    }
}
