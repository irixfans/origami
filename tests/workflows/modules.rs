//! IRIX on a machine that is given a second module after it was installed, by
//! the calls that the apps' Modules page makes.

use std::path::Path;
use std::sync::Arc;

use origami_core::facade::{
    Config, Core, CreateRequest, ModuleAction, ModuleEntry, OperationState, SystemDisk,
};
use origami_qemu::{RunnerEngine, Runtime};

use crate::support::{Sandbox, VmGuard, WorkflowConfig};

pub fn irix_sees_a_second_module(
    cfg: &WorkflowConfig,
    disk: Option<&Path>,
    offering: &str,
) -> Result<(), String> {
    let disk = disk.ok_or("no disk is set for this machine")?;
    // Short, as sockets live under it.
    let sb = Sandbox::new(cfg, &offering[..8])?;
    let runtime = Runtime::locate().map_err(|e| e.to_string())?;
    let engine = RunnerEngine::new(runtime, sb.cli.clone());
    let core = Core::new(Config::new(&sb.root), vec![Arc::new(engine)], None)
        .map_err(|e| format!("{e:?}"))?;
    let create = core
        .create_machine(CreateRequest {
            name: "m".into(),
            offering: offering.into(),
            system_disk: Some(SystemDisk::Image {
                file: disk.into(),
                copy: true,
                overlay: false,
            }),
            ..Default::default()
        })
        .map_err(|e| format!("{e:?}"))?;
    let made = create.wait(None);
    if made != OperationState::Succeeded {
        return Err(format!("{offering} was not made: {made:?}"));
    }
    let key = create.result_machine().ok_or("no machine was made")?;
    let before = processors(&sb, &key)?;

    let machine = core.open_machine(&key).map_err(|e| format!("{e:?}"))?;
    let page = machine.module_pane().map_err(|e| format!("{e:?}"))?;
    let page = page.ok_or("this QEMU cannot change a machine's modules")?;
    let [first] = &page.modules[..] else {
        return Err(format!("expected one module: {:?}", page.modules));
    };
    let second = ModuleEntry {
        from: None,
        kind: first.kind.clone(),
        at: "2".into(),
        counts: first.counts.clone(),
    };
    let page = machine
        .change_modules(ModuleAction::Save(second))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("the Modules page went away")?;
    if page.refused() || page.modules.len() != 2 {
        return Err(format!("the second module was refused: {page:?}"));
    }

    let after = processors(&sb, &key)?;
    println!("{offering}: {before} processors, {after} with a second module");
    if after != 2 * before {
        return Err(format!("IRIX saw {before} processors, then {after}"));
    }
    std::fs::remove_dir_all(&key).map_err(|e| e.to_string())
}

/// Boot IRIX, count the processors that `hinv` names, and halt it.
fn processors(sb: &Sandbox, machine: &str) -> Result<usize, String> {
    sb.ok(["run", "-d", "--display", "none", "-m", machine])?;
    let mut guard = VmGuard::new(sb, machine.into(), Path::new(machine).join("state"));
    let boot = ["guest", "boot", "--to", "shell", "--timeout-ms", "1800000"];
    sb.ok([&boot[..], &["-m", machine]].concat())?;
    let said = sb.json(["guest", "exec", "-m", machine, "hinv -c processor"])?;
    let hinv = said["stdout"].as_str().unwrap_or("");
    println!("{hinv}");
    // "4 500 MHZ IP35 Processors" when all are alike, else a line for each.
    let count = regex::Regex::new(r"(?m)^\s*(?:(\d+) \d+ MHZ IP\d+ Processors?|Processor \d+:)")
        .unwrap()
        .captures_iter(hinv)
        .map(|line| line.get(1).map_or(1, |n| n.as_str().parse().unwrap()))
        .sum();
    if count == 0 {
        return Err(format!("hinv named no processor: {said}"));
    }
    sb.ok(["stop", "--halt", "-m", machine])?;
    guard.disarm();
    Ok(count)
}
