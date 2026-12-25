//! What `origami` says of the engines, with the commands that help.

use origami_core::{EngineOption, Refused, Report};
use origami_machine::{shell_quote, Error};
use serde_json::{json, Value};

/// What `origami info` says of them.
pub fn report(options: &[EngineOption], machine: Option<&str>) -> Report {
    let mut report = Report::default();
    for option in options {
        report.detail(option.verdict());
        let differences = option.differences.iter().map(|d| d.message.clone());
        for line in differences.chain(hints(option, machine)) {
            report.detail(format!("  {line}"));
        }
    }
    report
}

/// A refusal to run `machine`, as the command line names it, with the commands that get past it.
pub fn with_hints(machine: Option<&str>, error: Error) -> Error {
    let Some(refused) = error.downcast_ref::<Refused>() else {
        return error;
    };
    let hints: Vec<_> = refused
        .options
        .iter()
        .flat_map(|o| hints(o, machine))
        .collect();
    match hints.is_empty() {
        true => error,
        false => format!("{refused}\n{}", hints.join("\n")).into(),
    }
}

fn hints(option: &EngineOption, machine: Option<&str>) -> Vec<String> {
    let stand_ins = option.stand_ins_needed().into_iter();
    let folds = option.drives_to_fold().into_iter();
    let fits = option.shared_processors.iter();
    let named = machine.map(|name| format!("-m {} ", shell_quote(name)));
    let named = named.unwrap_or_default();
    stand_ins
        .map(|part| format!("`origami run --stand-in {part}` takes the engine's own"))
        .chain(folds.map(|drive| {
            format!("`origami drive fold {drive}` puts it in a new image that both read")
        }))
        .chain(fits.map(|id| format!("`origami config set {named}--processor {id}` fits it")))
        .collect()
}

pub fn json(option: &EngineOption) -> Value {
    let problems = option.problems.iter();
    let differences = option.differences.iter();
    json!({
        "engine": option.engine,
        "current": option.remembered,
        "problems": problems
            .map(|p| json!({"code": p.code, "part": p.part, "message": p.message}))
            .collect::<Vec<_>>(),
        "differences": differences
            .map(|d| json!({"part": d.part, "message": d.message}))
            .collect::<Vec<_>>(),
    })
}
