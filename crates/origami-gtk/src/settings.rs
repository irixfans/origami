//! Settings for one machine, Preferences for the app, and the New Machine
//! sheet. Machine settings read the machine file; changing them on a stopped
//! machine goes through the core's change operations, which this app does not
//! have yet, so the panes show values and say so instead of faking an edit.
//! Pointer mode is ours and is editable.

use crate::alerts;
use crate::app::{self, App};
use crate::disks;
use crate::library;
use crate::machine::MachineUi;
use crate::prefs::PointerMode;
use crate::prefs_dialog::Prefs;
use crate::{input, window};
use adw::prelude::*;
use gtk::glib;
use origami_core::facade::NetworkSetting;
use origami_core::facade::{
    empty_state, engine_name, own_pointer_note, AlertKind, EmptyKind, Platform, UiString,
};
use origami_core::facade::{
    model_choice, CreateRequest, DiskChoice, EngineRow, ErrorKind, IdentityField, Listed,
    ModelChoice, ModelWanted, ModulePane, Named, OfferingSummary, OperationState, SystemDisk,
};
use origami_core::{Change, Line, NetworkMode};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// How many times a machine's settings dialog has been built, for the scenarios to wait on a rebuild.
static BUILDS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn builds() -> u32 {
    BUILDS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Edits and reloads of a settings dialog that have not finished, for the scenarios to wait out.
static UNFINISHED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn unfinished() -> bool {
    UNFINISHED.load(std::sync::atomic::Ordering::Relaxed) > 0
}

/// One edit or reload, counted until it is dropped.
struct Unfinished;

impl Unfinished {
    fn new() -> Self {
        UNFINISHED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Unfinished
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        UNFINISHED.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

fn value_row(title: &str, value: &str) -> adw::ActionRow {
    adw::ActionRow::builder()
        .title(title)
        .subtitle(value)
        .use_markup(false)
        .subtitle_selectable(true)
        .build()
}

fn group(title: &str, rows: Vec<adw::ActionRow>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title(title).build();
    for r in rows {
        g.add(&r);
    }
    g
}

/// What the settings dialog needs from the core, read off the UI thread.
struct Loaded {
    file: origami_machine::MachineFile,
    memory: Vec<u32>,
    memory_choices: Vec<origami_core::facade::MemoryChoice>,
    cpus: Vec<u32>,
    console_port: String,
    console_ports: Vec<origami_core::facade::ConsolePortSetting>,
    host_gpu: Option<bool>,
    disk_target: Option<origami_core::ScsiAddress>,
    cd_target: Option<origami_core::ScsiAddress>,
    has_network: bool,
    network: NetworkSetting,
    shares: Vec<origami_core::facade::ShareSetting>,
    shares_policy: origami_core::facade::SharesPolicy,
    /// Each drive's title and caption, as the core words them.
    rows: Vec<origami_core::facade::DriveRow>,
    /// None where they cannot be changed.
    modules: Result<Option<ModulePane>, String>,
    /// Where the PROM prints its startup messages.
    boot: Option<origami_core::facade::BootConsole>,
}

/// Through the machine's own engine, so an iris machine is read by iris.
fn load(machine: &origami_core::facade::Machine, dir: &std::path::Path) -> Result<Loaded, String> {
    let settings = machine.settings().map_err(|e| e.to_string())?;
    let file = origami_machine::read_machine(dir).map_err(|e| e.to_string())?;
    Ok(Loaded {
        memory: settings.memory_allowed_mib,
        memory_choices: settings.memory_choices,
        cpus: settings.cpus_per_node_allowed,
        console_port: settings.console_port,
        console_ports: settings.console_ports,
        host_gpu: settings.host_gpu,
        disk_target: settings.disk_target,
        cd_target: settings.cd_target,
        has_network: settings.has_network,
        network: settings.network,
        shares: settings.shares,
        shares_policy: settings.shares_policy,
        rows: machine.drive_rows().map_err(|e| e.to_string())?,
        modules: machine.module_pane().map_err(|e| e.to_string()),
        boot: machine.boot_console().ok(),
        file,
    })
}

pub fn present_machine(app: &Rc<App>, parent: &adw::ApplicationWindow, m: &Rc<MachineUi>) {
    present_with(app, parent, m, None);
}

/// A machine's settings edits, and what no dialog has shown of them yet.
#[derive(Default)]
pub struct Edits {
    /// Closed when the newest edit ends, which the next one waits for.
    last: Option<async_channel::Receiver<()>>,
    running: u32,
    reads: u32,
    unshown: Unshown,
}

#[derive(Default)]
struct Unshown {
    changed: bool,
    notes: Vec<Line>,
    errors: Vec<String>,
    module_notes: Vec<String>,
}

/// The dialog to replace, which read is to replace it, and whether it was closed since.
type Replaces = (Prefs, u32, Rc<Cell<bool>>);

/// Open the settings with whatever the last edits have left to show.
fn present_with(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    replaces: Option<Replaces>,
) {
    let (app, parent, m) = (app.clone(), parent.clone(), m.clone());
    let unfinished = Unfinished::new();
    glib::spawn_future_local(async move {
        let _unfinished = unfinished;
        let (machine, dir) = (m.machine.clone(), m.dir.clone());
        let running = m.state.get().is_up();
        let read = gtk::gio::spawn_blocking(move || {
            // The core reads the machine through the engine, which may start it.
            let engines = if running {
                Ok(vec![])
            } else {
                machine.engine_rows().map_err(|e| e.to_string())
            };
            (load(&machine, &dir), engines)
        })
        .await;
        let failed = || "the settings could not be read".to_string();
        let (mut loaded, engines) = read.unwrap_or_else(|_| (Err(failed()), Err(failed())));
        if let Some((old, read, closed)) = &replaces {
            // An edit still running, or a newer read, replaces it instead.
            let edits = m.edits.borrow();
            if edits.reads != *read
                || edits.running > 0
                || closed.get()
                || old.dialog.root().is_none()
            {
                return;
            }
        }
        let mut unshown = std::mem::take(&mut m.edits.borrow_mut().unshown);
        if replaces.is_none() {
            // Opened afresh: keep the advice, not a refusal from last time.
            unshown.errors.clear();
        }
        if let Ok(Loaded {
            modules: Ok(Some(pane)),
            ..
        }) = &mut loaded
        {
            pane.notes = unshown.module_notes;
        }
        let mut page = None;
        if let Some((old, ..)) = replaces {
            // Notes are about the Network page, which the dialog then opens on.
            page = unshown
                .notes
                .is_empty()
                .then(|| old.visible_page())
                .flatten();
            old.set_widget_name("settings.replaced");
            old.close();
        }
        let dialog = build_machine_dialog(&app, &parent, &m, loaded, engines, unshown.notes);
        if let Some(page) = page {
            dialog.show_titled(&page);
        }
        for error in unshown.errors {
            dialog.add_toast(crate::window::new_toast(&error));
        }
    });
}

/// Run an edit on a worker once those made before it have ended: the core refuses two at
/// once, and two of the same setting must end with the later one.
async fn in_turn<T: Send + 'static>(
    m: &MachineUi,
    edit: impl FnOnce() -> T + Send + 'static,
) -> std::thread::Result<T> {
    let (ended, next) = async_channel::bounded::<()>(1);
    let before = {
        let mut edits = m.edits.borrow_mut();
        edits.running += 1;
        edits.last.replace(next)
    };
    if let Some(before) = before {
        // Nothing is sent: this returns when the sender is dropped.
        let _ = before.recv().await;
    }
    let r = gtk::gio::spawn_blocking(edit).await;
    drop(ended);
    m.edits.borrow_mut().running -= 1;
    r
}

/// Apply one edit to the stopped machine on a worker thread, then show the
/// result: the dialog is rebuilt from the file so it never shows a guess.
fn apply(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    change: Change,
) {
    apply_with(
        app,
        parent,
        m,
        dialog,
        move |machine| machine.apply_change(&change),
        || true,
    );
}

/// A network edit: the core builds the change from the machine's file.
fn apply_network(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    (mode, device, share, subnet): (NetworkMode, String, Option<String>, Option<String>),
    refused: impl FnOnce() -> bool + 'static,
) {
    apply_with(
        app,
        parent,
        m,
        dialog,
        move |machine| machine.set_network(mode, &device, share.as_deref(), subnet.as_deref()),
        refused,
    );
}

fn apply_with(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    edit: impl FnOnce(
            &origami_core::facade::Machine,
        ) -> origami_core::facade::CoreResult<origami_core::Report>
        + Send
        + 'static,
    refused: impl FnOnce() -> bool + 'static,
) {
    let machine = m.machine.clone();
    let (app, parent, m, dialog) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
    let unfinished = Unfinished::new();
    glib::spawn_future_local(async move {
        let _unfinished = unfinished;
        let r = in_turn(&m, move || edit(&machine).map_err(|e| e.to_string())).await;
        match r.unwrap_or_else(|_| Err("the change could not be applied".into())) {
            Ok(report) => {
                for line in report.lines {
                    let notes = &mut m.edits.borrow_mut().unshown.notes;
                    if line.shown().is_some() && !notes.contains(&line) {
                        notes.push(line);
                    }
                }
                reopen(&app, &parent, &m, &dialog, Ok(()))
            }
            Err(e) => {
                // Controls keep the refused value until the window is read again.
                if refused() {
                    m.edits.borrow_mut().unshown.changed = true;
                }
                reopen(&app, &parent, &m, &dialog, Err(Some(e)))
            }
        }
    });
}

/// An edit ended: `Ok` changed the machine, `Err` may say why not. Once none is left running,
/// show the settings again from the file, on the page it was made on, if any of them calls for it.
fn reopen(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    outcome: Result<(), Option<String>>,
) {
    if outcome.is_ok() {
        window::set_entry(app, m, library::fresh(&app.core, &m.dir));
        // The core drops this one when the machine changes.
        if m.machine.view().start_error.is_none() {
            m.error
                .borrow_mut()
                .take_if(|error| error.kind == ErrorKind::NotMoved);
        }
        crate::window::rebuild_hero(m);
        crate::window::refresh(app);
    }
    let mut edits = m.edits.borrow_mut();
    match outcome {
        Ok(()) => edits.unshown.changed = true,
        Err(error) => edits.unshown.errors.extend(error),
    }
    if edits.running > 0 || dialog.dialog.root().is_none() {
        return;
    }
    if !edits.unshown.changed {
        for error in std::mem::take(&mut edits.unshown).errors {
            dialog.add_toast(crate::window::new_toast(&error));
        }
        return;
    }
    edits.reads += 1;
    let closed = Rc::new(Cell::new(false));
    let flag = closed.clone();
    dialog.dialog.connect_closed(move |_| flag.set(true));
    let replaces = Some((dialog.clone(), edits.reads, closed));
    drop(edits);
    present_with(app, parent, m, replaces);
}

/// While the machine runs, the line at the top of a page that says why its hardware is locked,
/// with the way out beside it.
fn add_locked(app: &Rc<App>, dialog: &Prefs, page: &adw::PreferencesPage, running: bool) {
    if !running {
        return;
    }
    let locked = adw::ActionRow::builder()
        .title(UiString::PowerOffToChangeHardwareSettings.text())
        .title_lines(0)
        .build();
    locked.set_widget_name("settings.locked");
    let power_off = gtk::Button::builder()
        .label(UiString::PowerOff.text())
        .valign(gtk::Align::Center)
        .build();
    power_off.set_widget_name("settings.power-off");
    let (app, dialog) = (app.clone(), dialog.clone());
    power_off.connect_clicked(move |_| {
        dialog.close();
        if let Some(w) = window::active(&app) {
            window::run(&app, &w, "machine.stop");
        }
    });
    locked.add_suffix(&power_off);
    let g = adw::PreferencesGroup::new();
    g.add(&locked);
    page.add(&g);
}

/// The GPU-accelerated graphics switch, with what it does under it; it takes effect at the next start.
fn host_gpu_group(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    on: bool,
    running: bool,
) -> adw::PreferencesGroup {
    let row = adw::SwitchRow::builder()
        .title(UiString::GpuAcceleratedGraphics.text())
        .subtitle(UiString::DrawsThisMachinesGraphicsOnYourGpu.text())
        .active(on)
        .sensitive(!running)
        .build();
    row.set_widget_name("settings.gpu");
    let (app, parent, m, d) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
    // Compared with what was last sent, not with the file: a change back is a change.
    let sent = Rc::new(Cell::new(on));
    row.connect_active_notify(move |r| {
        if r.is_active() != sent.replace(r.is_active()) {
            // A refused edit puts the switch back to what the file says.
            let (change, row, sent) = (Change::SetHostGpu(r.is_active()), r.clone(), sent.clone());
            let edit = move |machine: &origami_core::facade::Machine| machine.apply_change(&change);
            apply_with(&app, &parent, &m, &d, edit, move || {
                sent.set(on);
                row.set_active(on);
                true
            });
        }
    });
    let g = adw::PreferencesGroup::new();
    g.add(&row);
    g
}

/// The engines, with why each one that cannot run the machine cannot. Choosing one applies at once.
fn engine_group(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    options: &[EngineRow],
) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder()
        .title(UiString::Engine.text())
        .build();
    let radios: Vec<gtk::CheckButton> = options.iter().map(|_| gtk::CheckButton::new()).collect();
    for (option, radio) in options.iter().zip(&radios) {
        if radio != &radios[0] {
            radio.set_group(Some(&radios[0]));
        }
        radio.set_valign(gtk::Align::Center);
        radio.set_active(option.current);
        radio.set_sensitive(option.selectable);
        radio.set_widget_name(&format!("settings.engine.{}", option.id));
        let row = adw::ActionRow::builder()
            .title(&option.name)
            .subtitle(glib::markup_escape_text(&option.notes.join("\n")))
            .subtitle_lines(0)
            .activatable_widget(radio)
            .build();
        row.set_widget_name(&format!("settings.engine-row.{}", option.id));
        row.add_prefix(radio);
        if !option.stand_ins.is_empty() {
            row.add_suffix(&stand_ins_button(app, parent, m, dialog, option));
        }
        if !option.drives.is_empty() {
            row.add_suffix(&fold_button(app, parent, m, dialog, option));
        }
        g.add(&row);
    }
    let current = options.iter().position(|option| option.current);
    let sent = Rc::new(Cell::new(current));
    for (i, (option, radio)) in options.iter().zip(&radios).enumerate() {
        let (before, sent) = (current.map(|i| radios[i].clone()), sent.clone());
        let (app, parent, m, d) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
        let engine = option.id.clone();
        radio.connect_toggled(move |r| {
            if !r.is_active() || sent.replace(Some(i)) == Some(i) {
                return;
            }
            let (engine, r, before) = (engine.clone(), r.clone(), before.clone());
            let sent = sent.clone();
            let edit = move |machine: &origami_core::facade::Machine| {
                machine.set_engine(&engine).map(|()| Default::default())
            };
            apply_with(&app, &parent, &m, &d, edit, move || {
                sent.set(current);
                match &before {
                    Some(before) => before.set_active(true),
                    None => r.set_active(false),
                }
                true
            });
        });
    }
    g
}

fn titles(named: &[Named]) -> Vec<String> {
    named.iter().map(|named| named.title.clone()).collect()
}

fn ids(named: &[Named]) -> Vec<String> {
    named.iter().map(|named| named.id.clone()).collect()
}

/// Starts the machine with the engine's own parts once the person accepts them, for that run.
fn stand_ins_button(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    option: &EngineRow,
) -> gtk::Button {
    let button = gtk::Button::builder()
        .label(UiString::StartWithStandIns.text())
        .valign(gtk::Align::Center)
        .build();
    button.set_widget_name(&format!("settings.stand-ins.{}", option.id));
    let (app, parent, m, dialog) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
    let option = option.clone();
    button.connect_clicked(move |_| {
        let kind = AlertKind::StandIns {
            engine: option.name.clone(),
            parts: titles(&option.stand_ins),
            moves: !option.current,
        };
        let (a, m, dialog) = (app.clone(), m.clone(), dialog.clone());
        let (engine, parts) = (option.id.clone(), ids(&option.stand_ins));
        alerts::confirm(&app, &parent, kind, move || {
            dialog.close();
            crate::app::start_on(&a, &m, Some(&engine), &parts);
        });
    });
    button
}

/// Copies the drives with the guest's writes, and moves the machine if it is on another
/// engine, once the person agrees.
fn fold_button(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    option: &EngineRow,
) -> gtk::Button {
    let button = gtk::Button::builder()
        .label(&option.copy_label)
        .valign(gtk::Align::Center)
        .build();
    button.set_widget_name(&format!("settings.fold.{}", option.id));
    let (app, parent, m, dialog) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
    let option = option.clone();
    button.connect_clicked(move |_| {
        let kind = AlertKind::FoldDrives {
            engine: option.name.clone(),
            drives: titles(&option.drives),
            moves: !option.current,
        };
        let (a, p, m, dialog) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
        let option = option.clone();
        alerts::confirm(&app, &parent, kind, move || {
            fold_and_move(&a, &p, &m, &dialog, &option)
        });
    });
    button
}

/// Copy the drives of `to` and move to it, with the progress over the settings until it ends.
fn fold_and_move(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    settings: &Prefs,
    to: &EngineRow,
) {
    let op = match m.machine.fold_and_move(&to.id, &ids(&to.drives)) {
        Ok(op) => op,
        Err(e) => return settings.add_toast(crate::window::new_toast(&e.to_string())),
    };
    let (dialog, go, bar, line, stop, err) = edit_dialog(&to.copy_label, "", &[]);
    go.set_visible(false);
    dialog.set_can_close(false);
    stop.set_widget_name("settings.fold.cancel");
    dialog.present(Some(&settings.dialog));
    let (app, parent, m, settings) = (app.clone(), parent.clone(), m.clone(), settings.clone());
    let (over, cancel, shown) = (dialog.clone(), stop.clone(), bar.clone());
    disks::follow(op, &bar, &line, &stop, move |state| {
        // The machine's page says why it stayed, after this dialog is gone.
        *m.error.borrow_mut() = m.machine.view().start_error;
        let (app, parent, m, settings) = (app.clone(), parent.clone(), m.clone(), settings.clone());
        over.set_can_close(true);
        over.connect_closed(move |_| reopen(&app, &parent, &m, &settings, Ok(())));
        match state {
            OperationState::Failed(e) => {
                err.set_label(&e.to_string());
                err.set_visible(true);
                cancel.set_visible(false);
                shown.set_visible(false);
            }
            _ => {
                over.close();
            }
        }
    });
}

fn build_machine_dialog(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    loaded: Result<Loaded, String>,
    engines: Result<Vec<EngineRow>, String>,
    notes: Vec<Line>,
) -> Prefs {
    let dialog = Prefs::new(&format!("{} Settings", m.name));
    dialog.set_widget_name("settings.dialog");
    BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let running = m.state.get().is_up();

    let general = adw::PreferencesPage::builder()
        .title(UiString::General.text())
        .icon_name("preferences-system-symbolic")
        .build();
    add_locked(app, &dialog, &general, running);
    general.add(&group(
        "Machine",
        vec![
            value_row(UiString::Name.text(), &m.name),
            value_row("Location", &m.dir.display().to_string()),
            value_row(UiString::Model.text(), &m.entry.borrow().product_label),
        ],
    ));
    general.add(&match &engines {
        Ok(options) if !options.is_empty() => engine_group(app, parent, m, &dialog, options),
        Ok(_) => {
            let engine = engine_name(&m.machine.view().engine);
            group("", vec![value_row(UiString::Engine.text(), &engine)])
        }
        Err(e) => group("", vec![value_row(UiString::Engine.text(), e)]),
    });
    dialog.add(&general);

    match &loaded {
        Ok(l) => {
            let f = &l.file;
            let hw = adw::PreferencesPage::builder()
                .title(UiString::ProcessorAndMemory.text())
                .icon_name("system-run-symbolic")
                .build();
            add_locked(app, &dialog, &hw, running);
            let g = adw::PreferencesGroup::builder()
                .title(glib::markup_escape_text(
                    UiString::ProcessorAndMemory.text(),
                ))
                .build();
            if let Some(p) = &f.machine.processor {
                g.add(&value_row(UiString::Processor.text(), p));
            }
            let cpus = adw::ComboRow::builder()
                .title(UiString::ProcessorsPerNode.text())
                .sensitive(!running)
                .build();
            let labels: Vec<String> = l.cpus.iter().map(u32::to_string).collect();
            cpus.set_model(Some(&gtk::StringList::new(
                &labels.iter().map(String::as_str).collect::<Vec<_>>(),
            )));
            cpus.set_selected(
                l.cpus
                    .iter()
                    .position(|&c| c == f.machine.cpus_per_node())
                    .unwrap_or(0) as u32,
            );
            {
                let (app, parent, m, d, values) = (
                    app.clone(),
                    parent.clone(),
                    m.clone(),
                    dialog.clone(),
                    l.cpus.clone(),
                );
                cpus.connect_selected_notify(move |c| {
                    if let Some(&n) = values.get(c.selected() as usize) {
                        let change = Change::SetProcessor {
                            module: None,
                            cpus_per_node: Some(n),
                        };
                        apply(&app, &parent, &m, &d, change);
                    }
                });
            }
            g.add(&cpus);
            let mem = adw::ComboRow::builder()
                .title(UiString::MemoryPerNode.text())
                .sensitive(!running)
                .build();
            let labels: Vec<String> = l
                .memory
                .iter()
                .map(|v| origami_core::facade::memory_label(*v))
                .collect();
            mem.set_model(Some(&gtk::StringList::new(
                &labels.iter().map(String::as_str).collect::<Vec<_>>(),
            )));
            let current: u32 = f
                .machine
                .memory_per_node
                .trim_end_matches("MiB")
                .parse()
                .unwrap_or(0);
            mem.set_selected(l.memory.iter().position(|&v| v == current).unwrap_or(0) as u32);
            {
                let (app, parent, m, d, values) = (
                    app.clone(),
                    parent.clone(),
                    m.clone(),
                    dialog.clone(),
                    l.memory.clone(),
                );
                mem.connect_selected_notify(move |c| {
                    if let Some(&v) = values.get(c.selected() as usize) {
                        apply(&app, &parent, &m, &d, Change::SetMemory(v));
                    }
                });
            }
            g.add(&mem);
            let memory_choice = l.memory_choices.iter().find(|c| c.mib == current);
            if let Some(note) =
                memory_choice.and_then(|c| c.warning.as_deref().or(c.problem.as_deref()))
            {
                let row = adw::ActionRow::builder().title(note).title_lines(0).build();
                row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
                row.set_widget_name("settings.memory-warning");
                g.add(&row);
            }
            let nodes = f.machine.boards().count();
            if nodes > 1 {
                g.add(&value_row(UiString::Nodes.text(), &nodes.to_string()));
            }
            hw.add(&g);
            dialog.add(&hw);
            let modules_page = adw::PreferencesPage::builder()
                .title(UiString::Modules.text())
                .icon_name("view-grid-symbolic")
                .build();
            if let Err(e) = &l.modules {
                let row = value_row(UiString::Modules.text(), e);
                modules_page.add(&group("", vec![row]));
                dialog.add(&modules_page);
            }
            if let Ok(Some(modules)) = &l.modules {
                let page = modules_page;
                let app_of_page = app.clone();
                add_locked(app, &dialog, &page, running);
                let (app, parent, m, d) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
                let change = move |action, refused: Box<dyn FnOnce(Option<ModulePane>)>| {
                    let (machine, app, parent) = (m.machine.clone(), app.clone(), parent.clone());
                    let (m, d) = (m.clone(), d.clone());
                    let unfinished = Unfinished::new();
                    glib::spawn_future_local(async move {
                        let _unfinished = unfinished;
                        let changed = in_turn(&m, move || machine.change_modules(action)).await;
                        match changed {
                            Ok(Ok(Some(pane))) if pane.refused() => {
                                let rows = pane.modules.iter().map(|r| (r.refused, &r.detail));
                                let cables = pane.cables.iter().map(|r| (r.refused, &r.detail));
                                let row = rows.chain(cables).find(|(refused, _)| *refused);
                                let why = pane.problem.as_ref().or(row.map(|(_, d)| d)).cloned();
                                refused(Some(pane));
                                reopen(&app, &parent, &m, &d, Err(why))
                            }
                            Ok(Ok(pane)) => {
                                // The page's advice, for the window that replaces this one.
                                for note in pane.into_iter().flat_map(|pane| pane.notes) {
                                    let notes = &mut m.edits.borrow_mut().unshown.module_notes;
                                    if !notes.contains(&note) {
                                        notes.push(note);
                                    }
                                }
                                reopen(&app, &parent, &m, &d, Ok(()))
                            }
                            Ok(Err(e)) => {
                                refused(None);
                                reopen(&app, &parent, &m, &d, Err(Some(e.to_string())))
                            }
                            Err(_) => {
                                refused(None);
                                reopen(&app, &parent, &m, &d, Err(None))
                            }
                        }
                    });
                };
                let modules_page = Rc::new(crate::modules::Page {
                    page: page.clone(),
                    app: app_of_page,
                    dialog: dialog.dialog.clone(),
                    running,
                    change: Box::new(change),
                    groups: Default::default(),
                });
                modules_page.show(modules.clone());
                dialog.add(&page);
            }

            let gfx = adw::PreferencesPage::builder()
                .title(UiString::Graphics.text())
                .icon_name("video-display-symbolic")
                .build();
            if let Some(on) = l.host_gpu {
                add_locked(app, &dialog, &gfx, running);
                gfx.add(&host_gpu_group(app, parent, m, &dialog, on, running));
            }
            let rows: Vec<_> = if f.pipe.is_empty() {
                vec![value_row(UiString::Graphics.text(), "None")]
            } else {
                f.pipe
                    .iter()
                    .map(|p| value_row(&p.product, &p.family))
                    .collect()
            };
            gfx.add(&group(UiString::Graphics.text(), rows));
            dialog.add(&gfx);

            let drives = adw::PreferencesPage::builder()
                .title(UiString::Drives.text())
                .icon_name("drive-harddisk-symbolic")
                .build();
            add_locked(app, &dialog, &drives, running);
            let g = adw::PreferencesGroup::builder()
                .title(UiString::Drives.text())
                .build();
            for d in &l.rows {
                let cd = f
                    .drive
                    .iter()
                    .any(|x| x.name == d.name && x.kind == "cdrom");
                // A disc swapped while the machine runs is not in its file; the stage remembers it.
                let live = cd.then(|| m.media.borrow().get(&d.name).cloned()).flatten();
                let caption = match &live {
                    Some(Some(file)) => file.clone(),
                    Some(None) => String::new(),
                    None => d.caption.clone(),
                };
                let r = value_row(&d.title, &caption);
                r.set_widget_name(&format!("drive.row.{}", d.name));
                if cd {
                    cd_buttons(app, parent, m, &dialog, &r, &d.name, d.can_eject);
                }
                let b = gtk::Button::builder()
                    .icon_name("list-remove-symbolic")
                    .tooltip_text(UiString::Detach.text())
                    .valign(gtk::Align::Center)
                    .sensitive(!running)
                    .css_classes(["flat"])
                    .build();
                b.update_property(&[gtk::accessible::Property::Label(&format!(
                    "Detach {}",
                    d.title
                ))]);
                let (app, parent, m, dlg, name) = (
                    app.clone(),
                    parent.clone(),
                    m.clone(),
                    dialog.clone(),
                    d.name.clone(),
                );
                let title = d.title.clone();
                b.connect_clicked(move |_| {
                    let (a, p, m, d, name) = (
                        app.clone(),
                        parent.clone(),
                        m.clone(),
                        dlg.clone(),
                        name.clone(),
                    );
                    let kind = AlertKind::DetachDrive {
                        name: title.clone(),
                    };
                    alerts::confirm(&app, &parent, kind, move || {
                        apply(&a, &p, &m, &d, Change::DetachDrive(name))
                    });
                });
                r.add_suffix(&b);
                g.add(&r);
            }
            let mut adds = vec![(
                "drive.add-image",
                UiString::AddADiskImage.text(),
                l.disk_target.filter(|_| !running),
            )];
            if !f.drive.iter().any(|d| d.kind == "cdrom") {
                adds.push((
                    "drive.insert-cd",
                    UiString::InsertACdImage.text(),
                    l.cd_target.filter(|_| !running),
                ));
            }
            for (id, title, target) in adds {
                let row = adw::ActionRow::builder()
                    .title(title)
                    .activatable(target.is_some())
                    .sensitive(target.is_some())
                    .build();
                row.set_widget_name(id);
                row.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
                let (app, parent, m, dlg) =
                    (app.clone(), parent.clone(), m.clone(), dialog.clone());
                row.connect_activated(move |_| match (id, target) {
                    ("drive.add-image", Some(t)) => add_image(&app, &parent, &m, &dlg, t),
                    (_, Some(t)) => {
                        let (app, parent, m, dlg) =
                            (app.clone(), parent.clone(), m.clone(), dlg.clone());
                        disks::pick_path(&parent.clone(), "Choose a CD-ROM image", move |path| {
                            let kind = origami_core::DriveKind::Cdrom;
                            let request = origami_core::DriveRequest::new(path, kind, t);
                            apply(&app, &parent, &m, &dlg, Change::AttachDrive(request));
                        });
                    }
                    _ => {}
                });
                g.add(&row);
            }
            drives.add(&g);
            dialog.add(&drives);

            let net = adw::PreferencesPage::builder()
                .title(UiString::Network.text())
                .icon_name("network-wired-symbolic")
                .build();
            add_locked(app, &dialog, &net, running);
            if !notes.is_empty() {
                net.add(&notes_group(&notes, dialog.dialog.upcast_ref()));
            }
            network_groups(app, parent, m, &dialog, &net, l, running);
            let fg = adw::PreferencesGroup::builder()
                .title(UiString::PortForwards.text())
                .build();
            for p in &f.network.forward {
                let r = value_row(
                    &p.name,
                    &format!(
                        "{} host {} to guest {}",
                        p.protocol, p.host_port, p.guest_port
                    ),
                );
                let b = gtk::Button::builder()
                    .icon_name("list-remove-symbolic")
                    .tooltip_text(UiString::Remove.text())
                    .valign(gtk::Align::Center)
                    .sensitive(!running)
                    .css_classes(["flat"])
                    .build();
                b.update_property(&[gtk::accessible::Property::Label(&format!(
                    "Remove forward {}",
                    p.name
                ))]);
                let (app, parent, m, dlg, name) = (
                    app.clone(),
                    parent.clone(),
                    m.clone(),
                    dialog.clone(),
                    p.name.clone(),
                );
                b.set_widget_name(&format!("forward.remove.{}", p.name));
                b.connect_clicked(move |_| {
                    apply(&app, &parent, &m, &dlg, Change::RemoveForward(name.clone()))
                });
                r.add_suffix(&b);
                fg.add(&r);
            }
            let add = adw::ActionRow::builder()
                .title(UiString::AddAPortForward.text())
                .activatable(!running)
                .sensitive(!running)
                .build();
            add.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
            {
                let (app, parent, m, dlg) =
                    (app.clone(), parent.clone(), m.clone(), dialog.clone());
                add.connect_activated(move |_| add_forward(&app, &parent, &m, &dlg));
            }
            fg.add(&add);
            // Forwards do nothing with the network off.
            fg.set_visible(l.network.mode != origami_core::NetworkMode::None);
            net.add(&fg);
            let net = if l.has_network {
                net
            } else {
                no_network_page()
            };
            dialog.add(&net);
            if !notes.is_empty() {
                dialog.set_visible_page(&net);
            }
            let folders = adw::PreferencesPage::builder()
                .title(UiString::SharedFolders.text())
                .icon_name("folder-symbolic")
                .build();
            shares_group(
                app,
                parent,
                m,
                &dialog,
                &folders,
                &net,
                &l.shares,
                &l.shares_policy,
                running,
            );
            dialog.add(&folders);
            let startup = adw::PreferencesPage::builder()
                .title(UiString::StartupFirmware.text())
                .icon_name("system-shutdown-symbolic")
                .build();
            let g = adw::PreferencesGroup::builder()
                .title(glib::markup_escape_text(UiString::StartupFirmware.text()))
                .description(UiString::TheConsoleUsesThisLine.text())
                .build();
            let line = adw::ComboRow::builder()
                .title(UiString::ConsoleSerialLine.text())
                .use_subtitle(true)
                .sensitive(!running)
                .build();
            line.set_widget_name("settings.console");
            let labels: Vec<&str> = l.console_ports.iter().map(|p| p.label.as_str()).collect();
            line.set_model(Some(&gtk::StringList::new(&labels)));
            line.set_selected(
                l.console_ports
                    .iter()
                    .position(|p| p.name == l.console_port)
                    .unwrap_or(0) as u32,
            );
            {
                let (app, parent, m, d, ports) = (
                    app.clone(),
                    parent.clone(),
                    m.clone(),
                    dialog.clone(),
                    l.console_ports.clone(),
                );
                line.connect_selected_notify(move |c| {
                    if let Some(p) = ports.get(c.selected() as usize) {
                        let port = (!p.is_default).then(|| p.name.clone());
                        apply(&app, &parent, &m, &d, Change::SetConsole(port));
                    }
                });
            }
            if let Some(boot) = l.boot {
                let row = value_row(
                    UiString::StartupMessagesOn.text(),
                    origami_core::facade::startup_value(boot),
                );
                row.set_widget_name("settings.startup-messages");
                g.add(&row);
            }
            g.add(&line);
            startup.add(&g);
            dialog.add(&startup);
        }
        Err(e) => {
            let page = adw::PreferencesPage::builder()
                .title("Problem")
                .icon_name("dialog-warning-symbolic")
                .build();
            page.add(&group(
                "This machine could not be read",
                vec![value_row("Why", e)],
            ));
            dialog.add(&page);
        }
    }

    let input_page = adw::PreferencesPage::builder()
        .title(UiString::Input.text())
        .icon_name("input-mouse-symbolic")
        .build();
    let own_pointer = m.entry.borrow().own_pointer();
    let g = adw::PreferencesGroup::builder()
        .title(UiString::Pointer.text())
        .description(match own_pointer {
            true => own_pointer_note(Platform::Linux),
            false => {
                "How the mouse reaches the guest. This machine overrides the default in Preferences."
            }
        })
        .build();
    let combo = adw::ComboRow::builder()
        .title(UiString::Mode.text())
        .model(&gtk::StringList::new(&[
            "Follow my mouse",
            "Capture on click",
        ]))
        .sensitive(!own_pointer)
        .build();
    combo.set_selected(if m.pointer.get() == PointerMode::Follow {
        0
    } else {
        1
    });
    {
        let (app, m) = (app.clone(), m.clone());
        combo.connect_selected_notify(move |c| {
            let mode = if c.selected() == 0 {
                PointerMode::Follow
            } else {
                PointerMode::Capture
            };
            input::release_all(&app, &m);
            m.pointer.set(mode);
            app.prefs.borrow_mut().set_pointer_for(&m.dir, Some(mode));
            window::rebuild_hero(&m);
            window::refresh(&app);
        });
    }
    g.add(&combo);
    input_page.add(&g);
    dialog.add(&input_page);
    dialog.present(Some(parent));
    dialog
}

/// One row per downloaded disk, each with Remove; `rows` holds the rows shown now.
fn list_downloaded(
    app: &Rc<App>,
    group: &adw::PreferencesGroup,
    rows: Rc<RefCell<Vec<gtk::Widget>>>,
) {
    for row in rows.borrow_mut().drain(..) {
        group.remove(&row);
    }
    let found = app.core.cached_disks().unwrap_or_default();
    if found.is_empty() {
        let e = empty_state(EmptyKind::NoDownloadedDisks);
        let page = adw::StatusPage::builder()
            .title(e.title)
            .description(e.sentence)
            .css_classes(["compact"])
            .build();
        group.add(&page);
        rows.borrow_mut().push(page.upcast());
    }
    for disk in found {
        let row = adw::ActionRow::builder()
            .title(&disk.label)
            .use_markup(false)
            .subtitle(origami_core::facade::size_label(disk.bytes))
            .build();
        let remove = gtk::Button::builder()
            .label(UiString::Remove.text())
            .valign(gtk::Align::Center)
            .build();
        row.add_suffix(&remove);
        let (again, group_again, rows_again, key, label) = (
            app.clone(),
            group.clone(),
            rows.clone(),
            disk.key,
            disk.label,
        );
        remove.connect_clicked(move |_| {
            let (a, g, rows, key) = (
                again.clone(),
                group_again.clone(),
                rows_again.clone(),
                key.clone(),
            );
            let kind = AlertKind::RemoveDownload {
                name: label.clone(),
            };
            alerts::confirm(&again, &group_again, kind, move || {
                let _ = a.core.remove_cached_disk(&key);
                list_downloaded(&a, &g, rows);
            });
        });
        group.add(&row);
        rows.borrow_mut().push(row.upcast());
    }
}

/// Advice an edit returned, each line with a Copy button when it names a command.
fn notes_group(notes: &[Line], root: &gtk::Widget) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::new();
    g.set_widget_name("settings.notes");
    for n in notes {
        let row = adw::ActionRow::builder()
            .title(n.shown().unwrap_or_default())
            .use_markup(false)
            .title_lines(0)
            .build();
        if let Some(command) = n.copy_text() {
            let copy = gtk::Button::builder()
                .label(UiString::Copy.text())
                .valign(gtk::Align::Center)
                .build();
            let root = root.clone();
            copy.connect_clicked(move |_| root.clipboard().set_text(command));
            row.add_suffix(&copy);
        }
        g.add(&row);
    }
    g
}

/// A button that puts `text` on the clipboard.
fn copy_button(root: &Prefs, text: String) -> gtk::Button {
    let copy = gtk::Button::builder()
        .label(UiString::Copy.text())
        .valign(gtk::Align::Center)
        .build();
    let root = root.clone();
    copy.connect_clicked(move |_| root.clipboard().set_text(&text));
    copy
}

fn entry(title: &str, id: &str, text: &str, running: bool) -> adw::EntryRow {
    let row = adw::EntryRow::builder()
        .title(title)
        .sensitive(!running)
        .build();
    row.set_widget_name(id);
    row.set_text(text);
    row
}

/// Run `f` with the row when its text is committed: Return, or the field losing focus
/// with a change in it. The `apply` signal is kept for the self-test's `activate`.
fn on_commit(row: &adw::EntryRow, f: impl Fn(&adw::EntryRow) + 'static) {
    let f = Rc::new(f);
    let last = Rc::new(RefCell::new(row.text().to_string()));
    let commit = {
        let (f, last) = (f.clone(), last.clone());
        move |r: &adw::EntryRow| {
            if *last.borrow() != r.text().as_str() {
                *last.borrow_mut() = r.text().to_string();
                f(r);
            }
        }
    };
    row.connect_entry_activated(commit.clone());
    let focus = gtk::EventControllerFocus::new();
    let weak = row.downgrade();
    focus.connect_leave(move |_| {
        // Closing a replaced window takes the focus from a field still being typed in.
        let replaced = |w: &gtk::Widget| w.widget_name() == "settings.replaced";
        if let Some(r) = weak
            .upgrade()
            .filter(|r| !std::iter::successors(r.parent(), |w| w.parent()).any(|w| replaced(&w)))
        {
            commit(&r);
        }
    });
    row.add_controller(focus);
    row.connect_apply(move |r| f(r));
}

fn shares_empty_text(policy: &origami_core::facade::SharesPolicy) -> (String, String, bool) {
    let e = empty_state(EmptyKind::NoSharedFolders);
    if policy.can_add {
        (e.title.into(), e.sentence.into(), true)
    } else {
        (
            UiString::SharedFolders.text().into(),
            policy.note.clone(),
            false,
        )
    }
}

/// The shared folders, each with the commands that mount it in the guest, and the button that adds one.
#[allow(clippy::too_many_arguments)]
fn shares_group(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    page: &adw::PreferencesPage,
    network: &adw::PreferencesPage,
    shares: &[origami_core::facade::ShareSetting],
    policy: &origami_core::facade::SharesPolicy,
    running: bool,
) {
    let mut builder = adw::PreferencesGroup::builder().title(UiString::SharedFolders.text());
    if !shares.is_empty() || policy.can_add {
        builder = builder.description(&policy.note);
    }
    let g = builder.build();
    for sh in shares {
        let r = value_row(&sh.name, &sh.host_dir);
        let b = gtk::Button::builder()
            .icon_name("list-remove-symbolic")
            .tooltip_text(UiString::StopSharing.text())
            .valign(gtk::Align::Center)
            .sensitive(!running)
            .css_classes(["flat"])
            .build();
        b.update_property(&[gtk::accessible::Property::Label(&format!(
            "Stop sharing {}",
            sh.name
        ))]);
        let (app, parent, m, dlg, name) = (
            app.clone(),
            parent.clone(),
            m.clone(),
            dialog.clone(),
            sh.name.clone(),
        );
        b.connect_clicked(move |_| {
            apply(&app, &parent, &m, &dlg, Change::RemoveShare(name.clone()))
        });
        r.add_suffix(&b);
        g.add(&r);
        let mount = adw::ActionRow::builder()
            .use_markup(false)
            .title_lines(0)
            .build();
        mount.set_widget_name(&format!("share.mount.{}", sh.name));
        match &sh.mount_problem {
            Some(problem) => {
                mount.set_title(problem);
                if sh.needs_address {
                    let go = gtk::Button::builder()
                        .label(UiString::SetTheAddressInNetwork.text())
                        .valign(gtk::Align::Center)
                        .build();
                    let (dialog, network) = (dialog.clone(), network.clone());
                    go.connect_clicked(move |_| dialog.set_visible_page(&network));
                    mount.add_suffix(&go);
                }
            }
            None => {
                let lines = sh.mount_lines.join("\n");
                mount.set_title(&lines);
                mount.add_css_class("monospace");
                mount.add_suffix(&copy_button(dialog, lines));
            }
        }
        g.add(&mount);
    }
    let go = {
        let (app, parent, m, dlg) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
        move || share_folder(&app, &parent, &m, &dlg)
    };
    let can_add = !running && policy.can_add;
    if shares.is_empty() {
        let (title, sentence, _) = shares_empty_text(policy);
        let e = empty_state(EmptyKind::NoSharedFolders);
        let button = gtk::Button::builder()
            .label(e.button.unwrap_or_default())
            .halign(gtk::Align::Center)
            .sensitive(can_add)
            .css_classes(["suggested-action", "pill"])
            .build();
        button.set_widget_name("share.add-folder");
        button.connect_clicked(move |_| go());
        g.add(
            &adw::StatusPage::builder()
                .title(title)
                .description(sentence)
                .child(&button)
                .css_classes(["compact"])
                .build(),
        );
    } else {
        let add = adw::ActionRow::builder()
            .title(UiString::ShareAFolder.text())
            .activatable(can_add)
            .sensitive(can_add)
            .build();
        add.set_widget_name("share.add-folder");
        add.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
        add.connect_activated(move |_| go());
        g.add(&add);
    }
    page.add(&g);
}

/// The Network page of a machine with no network card: the sentence and nothing to set.
fn no_network_page() -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title(UiString::Network.text())
        .icon_name("network-wired-symbolic")
        .build();
    let g = adw::PreferencesGroup::new();
    let text = gtk::Label::builder()
        .label(UiString::MachineHasNoNetwork.text())
        .wrap(true)
        .build();
    text.set_widget_name("settings.network.none");
    g.add(&text);
    page.add(&g);
    page
}

/// Mode, the Bridged fields, the Ethernet address and the private subnet.
fn network_groups(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    page: &adw::PreferencesPage,
    l: &Loaded,
    running: bool,
) {
    let n = &l.network;
    let choices = origami_core::facade::network_modes_for(&l.file.machine.product);
    let setup = origami_core::facade::bridged_setup();
    let is_bridged = |mode: NetworkMode| matches!(mode, NetworkMode::Tap | NetworkMode::Vmnet);
    let current = choices.iter().position(|c| c.mode == n.mode);
    let host_mode = choices.iter().map(|c| c.mode).find(|m| is_bridged(*m));
    let g = adw::PreferencesGroup::builder()
        .title(UiString::Mode.text())
        .build();
    // One radio row per mode, each with its caption; choosing applies at once.
    let mut radios: Vec<(usize, gtk::CheckButton)> = Vec::new();
    let mut first: Option<gtk::CheckButton> = None;
    for (i, c) in choices.iter().enumerate() {
        let radio = gtk::CheckButton::builder()
            .valign(gtk::Align::Center)
            .build();
        radio.set_widget_name(&format!("settings.network.{}", c.mode.as_str()));
        match &first {
            Some(f) => radio.set_group(Some(f)),
            None => first = Some(radio.clone()),
        }
        // A mode this computer cannot run leaves nothing selected, so any choice is a change.
        radio.set_active(current == Some(i));
        let row = adw::ActionRow::builder()
            .title(&c.label)
            .subtitle(&c.detail)
            .activatable_widget(&radio)
            .sensitive(!running)
            .build();
        row.set_widget_name(&format!("settings.network-row.{}", c.mode.as_str()));
        row.add_prefix(&radio);
        g.add(&row);
        radios.push((i, radio));
    }
    if current.is_none() {
        g.set_description(Some(&format!("Currently {}", n.mode.as_str())));
    }
    page.add(&g);

    // Bridged shows its fields before anything is saved: the core needs the device with the mode.
    let host = adw::PreferencesGroup::builder()
        .title(UiString::Bridged.text())
        .visible(current.is_some_and(|i| is_bridged(choices[i].mode)))
        .build();
    let device = entry(&setup.field, "network.device", &n.device, running);
    let share = entry(
        UiString::AddressForSharedFolders.text(),
        "network.share-address",
        n.share_address.as_deref().unwrap_or_default(),
        running,
    );
    // An entry row has no caption of its own, so each note is a row under its field.
    let note = |text: &str| {
        adw::ActionRow::builder()
            .title(glib::markup_escape_text(text))
            .title_lines(0)
            .css_classes(["caption", "dim-label"])
            .build()
    };
    let help = adw::ExpanderRow::builder()
        .title(UiString::HowToSetThisUp.text())
        .build();
    help.add_row(
        &adw::ActionRow::builder()
            .title(&setup.steps)
            .title_lines(0)
            .build(),
    );
    if let Some(commands) = setup.commands.clone() {
        help.add_suffix(&copy_button(dialog, commands));
    }
    host.add(&device);
    host.add(&note(&setup.field_note));
    host.add(&share);
    host.add(&note(&format!(
        "{} For example {}.",
        setup.share_note.trim_end_matches('.'),
        setup.share_example
    )));
    host.add(&help);
    for w in &n.warnings {
        host.add(&adw::ActionRow::builder().title(w).title_lines(0).build());
    }
    page.add(&host);

    let sent = Rc::new(Cell::new(current));
    if let Some(host_mode) = host_mode {
        let bridged = choices.iter().position(|c| c.mode == host_mode);
        let send = {
            let (app, parent, m, d, device, share, sent) = (
                app.clone(),
                parent.clone(),
                m.clone(),
                dialog.clone(),
                device.clone(),
                share.clone(),
                sent.clone(),
            );
            move |_: &adw::EntryRow| {
                let (device, share) = (device.text().to_string(), share.text().to_string());
                let was = sent.replace(bridged);
                let sent = sent.clone();
                apply_network(
                    &app,
                    &parent,
                    &m,
                    &d,
                    (host_mode, device, Some(share), None),
                    // Not read again, which would drop the fields as typed.
                    move || {
                        if sent.get() == bridged {
                            sent.set(was);
                        }
                        false
                    },
                );
            }
        };
        on_commit(&device, send.clone());
        on_commit(&share, send);
    }
    for (i, radio) in &radios {
        let (i, sent) = (*i, sent.clone());
        let (app, parent, m, d, host) = (
            app.clone(),
            parent.clone(),
            m.clone(),
            dialog.clone(),
            host.clone(),
        );
        let choice = choices[i].clone();
        radio.connect_toggled(move |r| {
            if !r.is_active() {
                return;
            }
            // Choosing the mode the machine has leaves the fields as the file shows them.
            host.set_visible(is_bridged(choice.mode));
            if !is_bridged(choice.mode) && sent.replace(Some(i)) != Some(i) {
                apply_network(
                    &app,
                    &parent,
                    &m,
                    &d,
                    (choice.mode, String::new(), None, None),
                    || true,
                );
            }
        });
    }

    let id = adw::PreferencesGroup::new();
    let address = value_row(
        UiString::EthernetAddress.text(),
        &format!("{}\n{}", n.mac.as_deref().unwrap_or("None"), n.mac_note),
    );
    address.set_widget_name("network.mac");
    if let Some(mac) = n.mac.clone() {
        address.add_suffix(&copy_button(dialog, mac));
    }
    id.add(&address);
    page.add(&id);

    if let Some(mode) = current
        .map(|i| choices[i].mode)
        .filter(|m| matches!(m, NetworkMode::User | NetworkMode::Private))
    {
        let adv = adw::ExpanderRow::builder()
            .title(UiString::Advanced.text())
            .build();
        let subnet = entry(
            "Private subnet (a /24)",
            "network.subnet",
            &n.subnet,
            running,
        );
        let (app, parent, m, d) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
        on_commit(&subnet, move |row| {
            let subnet = Some(row.text().to_string());
            let change = (mode, String::new(), None, subnet);
            apply_network(&app, &parent, &m, &d, change, || true);
        });
        adv.add_row(&subnet);
        let ag = adw::PreferencesGroup::new();
        ag.add(&adv);
        page.add(&ag);
    }
}

/// Change and Eject for a CD-ROM row. They work while the machine runs, too.
fn cd_buttons(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    row: &adw::ActionRow,
    drive: &str,
    has_disc: bool,
) {
    for (icon, tip, change) in [
        ("media-optical-symbolic", UiString::ChangeCd.text(), true),
        ("media-eject-symbolic", UiString::Eject.text(), false),
    ] {
        if !change && !has_disc {
            continue;
        }
        let b = gtk::Button::builder()
            .icon_name(icon)
            .tooltip_text(tip)
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        b.set_widget_name(&format!(
            "drive.cd.{}",
            if change { "change" } else { "eject" }
        ));
        b.update_property(&[gtk::accessible::Property::Label(&format!("{tip} {drive}"))]);
        let (app, parent, m, dlg, drive) = (
            app.clone(),
            parent.clone(),
            m.clone(),
            dialog.clone(),
            drive.to_string(),
        );
        b.connect_clicked(move |_| {
            let (app, parent, m, dlg, drive) = (
                app.clone(),
                parent.clone(),
                m.clone(),
                dlg.clone(),
                drive.clone(),
            );
            if change {
                disks::pick_path(&parent.clone(), "Choose a CD-ROM image", move |path| {
                    media(&app, &parent, &m, &dlg, &drive, Some(path))
                });
            } else {
                media(&app, &parent, &m, &dlg, &drive, None);
            }
        });
        row.add_suffix(&b);
    }
}

fn media(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    dialog: &Prefs,
    drive: &str,
    image: Option<std::path::PathBuf>,
) {
    let (machine, name) = (m.machine.clone(), drive.to_string());
    let (app, parent, m, dialog) = (app.clone(), parent.clone(), m.clone(), dialog.clone());
    let (drive, shown) = (
        drive.to_string(),
        image
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned()),
    );
    let unfinished = Unfinished::new();
    glib::spawn_future_local(async move {
        let _unfinished = unfinished;
        let r = in_turn(&m, move || {
            machine
                .change_media(&name, image.as_deref())
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .await;
        match r.unwrap_or_else(|_| Err("the CD could not be changed".into())) {
            Ok(()) => {
                // A running machine's swap is not in its file: remember it for the Drives list.
                if m.state.get().is_up() {
                    m.media.borrow_mut().insert(drive, shown.clone());
                }
                if shown.is_none() {
                    window::toast_for(&app, &origami_core::facade::ToastKind::DiscEjected, || {});
                }
                // Eject in the menu follows what the drive now holds.
                window::refresh(&app);
                reopen(&app, &parent, &m, &dialog, Ok(()))
            }
            Err(e) => {
                eprintln!("origami-gtk: CD change refused: {e}");
                reopen(&app, &parent, &m, &dialog, Err(Some(e)))
            }
        }
    });
}

/// A small dialog with `content`, a header button and the progress of a long edit.
pub(crate) fn edit_dialog(
    title: &str,
    action: &str,
    content: &[&adw::PreferencesGroup],
) -> (
    adw::Dialog,
    gtk::Button,
    gtk::ProgressBar,
    gtk::Label,
    gtk::Button,
    gtk::Label,
) {
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(460)
        .build();
    let page = adw::PreferencesPage::new();
    for g in content {
        page.add(*g);
    }
    let progress = adw::PreferencesGroup::new();
    let bar = gtk::ProgressBar::builder().visible(false).build();
    let line = gtk::Label::builder().visible(false).build();
    let stop = gtk::Button::builder()
        .label(UiString::Cancel.text())
        .halign(gtk::Align::End)
        .visible(false)
        .build();
    let err = gtk::Label::builder()
        .wrap(true)
        .css_classes(["error"])
        .visible(false)
        .xalign(0.0)
        .build();
    for w in [
        bar.upcast_ref::<gtk::Widget>(),
        line.upcast_ref(),
        stop.upcast_ref(),
        err.upcast_ref(),
    ] {
        progress.add(w);
    }
    page.add(&progress);
    let go = gtk::Button::builder()
        .label(action)
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&go);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    dialog.set_child(Some(&view));
    (dialog, go, bar, line, stop, err)
}

/// Add a disk image to the machine, copied into its folder or used in place.
fn add_image(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    settings: &Prefs,
    target: origami_core::ScsiAddress,
) {
    let go_ok = Rc::new(std::cell::RefCell::new(None::<gtk::Button>));
    let form = {
        let go_ok = go_ok.clone();
        disks::ImageForm::new(app, Some(m.machine.key().to_string()), move |ok| {
            if let Some(go) = go_ok.borrow().as_ref() {
                go.set_sensitive(ok);
            }
        })
    };
    let (dialog, go, bar, line, stop, err) =
        edit_dialog("Add a disk image", "Add disk", &[&form.group]);
    go.set_widget_name("disk.add");
    *go_ok.borrow_mut() = Some(go.clone());
    let summary = m.entry.borrow().summary.clone();
    form.set_place(&summary.map_or_else(String::new, |m| m.product), target);
    form.choose(parent);
    let present_on = settings.clone();
    let (app, parent, m, settings) = (app.clone(), parent.clone(), m.clone(), settings.clone());
    go.connect_clicked({
        let (dialog, go) = (dialog.clone(), go.clone());
        move |_| {
            let Some((file, copy, overlay)) = form.request() else {
                return;
            };
            go.set_sensitive(false);
            let request = origami_core::DriveRequest {
                overlay,
                windows: form.windows(),
                ..origami_core::DriveRequest::new(file, origami_core::DriveKind::Disk, target)
            };
            match m.machine.import_drive(request, copy) {
                Ok(op) => {
                    let (app, parent, m, settings, dialog, err, go) = (
                        app.clone(),
                        parent.clone(),
                        m.clone(),
                        settings.clone(),
                        dialog.clone(),
                        err.clone(),
                        go.clone(),
                    );
                    disks::follow(op, &bar, &line, &stop, move |state| match state {
                        OperationState::Failed(e) => {
                            err.set_label(&e.to_string());
                            err.set_visible(true);
                            go.set_sensitive(true);
                        }
                        _ => {
                            dialog.close();
                            reopen(&app, &parent, &m, &settings, Ok(()));
                        }
                    });
                }
                Err(e) => {
                    err.set_label(&e.to_string());
                    err.set_visible(true);
                    go.set_sensitive(true);
                }
            }
        }
    });
    dialog.present(Some(&present_on.dialog));
}

fn add_forward(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    settings: &Prefs,
) {
    let dialog = adw::Dialog::builder()
        .title("Add a port forward")
        .content_width(420)
        .build();
    let page = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::new();
    let name = adw::EntryRow::builder()
        .title(UiString::Name.text())
        .build();
    let proto = adw::ComboRow::builder()
        .title(UiString::Protocol.text())
        .model(&gtk::StringList::new(&["tcp", "udp"]))
        .build();
    let host = adw::SpinRow::with_range(1.0, 65535.0, 1.0);
    host.set_title(UiString::HostPort.text());
    host.set_value(2222.0);
    let guest = adw::SpinRow::with_range(1.0, 65535.0, 1.0);
    guest.set_title(UiString::GuestPort.text());
    guest.set_value(22.0);
    for w in [
        name.upcast_ref::<gtk::Widget>(),
        proto.upcast_ref(),
        host.upcast_ref(),
        guest.upcast_ref(),
    ] {
        g.add(w);
    }
    page.add(&g);
    let add = gtk::Button::builder()
        .label(UiString::Add.text())
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    {
        let add = add.clone();
        name.connect_changed(move |e| add.set_sensitive(!e.text().trim().is_empty()));
    }
    let header = adw::HeaderBar::new();
    header.pack_end(&add);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    dialog.set_child(Some(&view));
    {
        let (app, parent, m, settings, dialog) = (
            app.clone(),
            parent.clone(),
            m.clone(),
            settings.clone(),
            dialog.clone(),
        );
        add.connect_clicked(move |_| {
            let forward = origami_machine::PortForward {
                name: name.text().trim().to_string(),
                protocol: if proto.selected() == 0 {
                    "tcp".into()
                } else {
                    "udp".into()
                },
                host_port: host.value() as u16,
                guest_port: guest.value() as u16,
            };
            dialog.close();
            apply(&app, &parent, &m, &settings, Change::AddForward(forward));
        });
    }
    dialog.present(Some(&settings.dialog));
}

fn share_folder(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    settings: &Prefs,
) {
    let (app, parent2, m, settings) = (app.clone(), parent.clone(), m.clone(), settings.clone());
    disks::pick_folder(parent, "Share a folder", move |path| {
        name_share(&app, &parent2, &m, &settings, path)
    });
}

/// Ask what the guest will call a folder, checking the name as it is typed.
fn name_share(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    m: &Rc<MachineUi>,
    settings: &Prefs,
    dir: std::path::PathBuf,
) {
    let name = adw::EntryRow::builder()
        .title(UiString::NameInIrix.text())
        .build();
    name.set_widget_name("share.name");
    name.set_text(&origami_core::facade::suggest_share_name(
        &dir.display().to_string(),
    ));
    let folder = value_row(UiString::Folder.text(), &dir.display().to_string());
    let group = adw::PreferencesGroup::new();
    group.add(&name);
    group.add(&folder);
    let (dialog, go, _bar, _line, _stop, err) = edit_dialog("Share a folder", "Add", &[&group]);
    go.set_widget_name("share.add");
    let check = {
        let (name, go, err) = (name.clone(), go.clone(), err.clone());
        move || {
            let problem = origami_core::facade::check_share_name(&name.text()).err();
            err.set_label(&problem.as_ref().map(|e| e.to_string()).unwrap_or_default());
            err.set_visible(problem.is_some());
            go.set_sensitive(problem.is_none());
        }
    };
    check();
    name.connect_changed(move |_| check());
    let (app, window, m, settings) = (app.clone(), parent.clone(), m.clone(), settings.clone());
    go.connect_clicked({
        let dialog = dialog.clone();
        move |_| {
            dialog.close();
            let change = Change::AddShare {
                name: name.text().to_string(),
                host_dir: dir.clone(),
            };
            apply(&app, &window, &m, &settings, change);
        }
    });
    dialog.present(Some(parent));
}

pub fn preferences(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    let dialog = Prefs::new(UiString::Preferences.text());
    let general = adw::PreferencesPage::builder()
        .title(UiString::General.text())
        .icon_name("preferences-system-symbolic")
        .build();
    let folder = value_row(
        "Machines are kept in",
        &app.core.root().display().to_string(),
    );
    let choose = gtk::Button::builder()
        .label(UiString::Choose.text())
        .valign(gtk::Align::Center)
        .build();
    folder.add_suffix(&choose);
    {
        let (app, parent, folder) = (app.clone(), parent.clone(), folder.clone());
        choose.connect_clicked(move |_| {
            let (app, folder) = (app.clone(), folder.clone());
            gtk::FileDialog::builder()
                .title(UiString::ChooseTheFolderThatHoldsYourMachines.text())
                .build()
                .select_folder(Some(&parent), gtk::gio::Cancellable::NONE, move |r| {
                    if let Some(path) = r.ok().and_then(|f| f.path()) {
                        folder.set_subtitle(&path.display().to_string());
                        crate::app::set_library(&app, path);
                    }
                });
        });
    }
    general.add(&group("Library", vec![folder]));
    dialog.add(&general);

    let input_page = adw::PreferencesPage::builder()
        .title(UiString::Input.text())
        .icon_name("input-mouse-symbolic")
        .build();
    let g = adw::PreferencesGroup::builder()
        .title(UiString::Pointer.text())
        .description("The default for machines that have no setting of their own.")
        .build();
    let combo = adw::ComboRow::builder()
        .title("Default mode")
        .model(&gtk::StringList::new(&[
            "Follow my mouse",
            "Capture on click",
        ]))
        .build();
    combo.set_selected(if app.prefs.borrow().pointer == PointerMode::Follow {
        0
    } else {
        1
    });
    {
        let app = app.clone();
        combo.connect_selected_notify(move |c| {
            let mut p = app.prefs.borrow_mut();
            p.pointer = if c.selected() == 0 {
                PointerMode::Follow
            } else {
                PointerMode::Capture
            };
            p.save();
            drop(p);
            crate::window::default_pointer_changed(&app);
        });
    }
    g.add(&combo);
    input_page.add(&g);
    input_page.add(&group(
        "Release",
        vec![value_row("Release captured input", "Ctrl+Alt")],
    ));
    dialog.add(&input_page);

    let storage = adw::PreferencesPage::builder()
        .title(UiString::Storage.text())
        .icon_name("drive-harddisk-symbolic")
        .build();
    let downloaded = adw::PreferencesGroup::builder()
        .title(UiString::DownloadedDisks.text())
        .build();
    downloaded.set_widget_name("prefs.downloaded");
    storage.add(&downloaded);
    dialog.add(&storage);
    list_downloaded(app, &downloaded, Rc::new(RefCell::new(Vec::new())));
    dialog.present(Some(parent));
}

pub fn new_machine(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    open_new_machine(app, parent, None);
}

/// New machine with this disk image already chosen, for one dropped on the library.
pub fn new_machine_from(app: &Rc<App>, parent: &adw::ApplicationWindow, image: std::path::PathBuf) {
    open_new_machine(app, parent, Some(image));
}

fn open_new_machine(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    image: Option<std::path::PathBuf>,
) {
    let (app, parent) = (app.clone(), parent.clone());
    glib::spawn_future_local(async move {
        // The first catalogue call may start the engine's program.
        let core = app.core.clone();
        let offerings =
            gtk::gio::spawn_blocking(move || core.catalogue().map_err(|e| e.to_string()))
                .await
                .unwrap_or_else(|_| Err("the catalogue could not be read".into()));
        match offerings {
            Ok(o) => new_machine_dialog(&app, &parent, o, image),
            Err(e) => {
                let d = adw::AlertDialog::new(Some("Cannot list the machines"), Some(&e));
                d.add_response("ok", UiString::Ok.text());
                d.present(Some(&parent));
            }
        }
    });
}

/// A row of the machine list: one model, with what each of its configurations is searched by.
struct ModelRow {
    product: String,
    label: String,
    family: String,
    terms: Vec<String>,
}

impl ModelRow {
    /// One configuration has to hold every word.
    fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        self.terms
            .iter()
            .any(|terms| query.split_whitespace().all(|part| terms.contains(part)))
    }
}

/// The models, in the list's order.
fn model_rows(offerings: &[OfferingSummary]) -> Vec<ModelRow> {
    let mut rows: Vec<ModelRow> = Vec::new();
    for o in offerings {
        let terms = format!("{} {} {}", o.product_label, o.label, o.search_terms).to_lowercase();
        match rows.iter_mut().find(|row| row.product == o.product) {
            Some(row) => row.terms.push(terms),
            None => rows.push(ModelRow {
                product: o.product.clone(),
                label: o.product_label.clone(),
                family: o.family.clone(),
                terms: vec![terms],
            }),
        }
    }
    rows.sort_by(|a, b| (&a.family, &a.label).cmp(&(&b.family, &b.label)));
    rows
}

/// The Model menu's words. A label two engines share also says which.
fn model_labels(configurations: &[OfferingSummary]) -> Vec<String> {
    let labels = configurations.iter().map(|o| {
        let shared = (configurations.iter()).filter(|other| other.label == o.label);
        if shared.count() > 1 {
            format!("{}, {}", o.label, engine_name(&o.engine))
        } else {
            o.label.clone()
        }
    });
    labels.collect()
}

/// One of the line's three values: a menu, or plain text where there is only one.
#[derive(Clone)]
struct ChoiceRow {
    menu: adw::ComboRow,
    only: adw::ActionRow,
    value: gtk::Label,
}

impl ChoiceRow {
    fn new(line: &adw::ExpanderRow, id: &str, title: &str) -> Self {
        let menu = adw::ComboRow::builder().title(title).build();
        menu.set_widget_name(&format!("new.choice.{id}"));
        menu.set_list_factory(Some(&menu_items(&menu, Vec::new())));
        let only = adw::ActionRow::builder()
            .title(title)
            .focusable(false)
            .build();
        only.set_widget_name(&format!("new.choice.{id}.only"));
        let value = gtk::Label::new(None);
        only.add_suffix(&value);
        line.add_row(&menu);
        line.add_row(&only);
        Self { menu, only, value }
    }

    fn show(&self, items: &[String], selected: usize) {
        let list = self.menu.model().and_downcast::<gtk::StringList>();
        let same = list.is_some_and(|list| {
            list.n_items() as usize == items.len()
                && (items.iter().enumerate())
                    .all(|(i, item)| list.string(i as u32).as_deref() == Some(item))
        });
        // A menu that keeps its choices keeps its model, so focus stays put.
        if !same {
            let items: Vec<&str> = items.iter().map(String::as_str).collect();
            self.menu.set_model(Some(&gtk::StringList::new(&items)));
        }
        self.menu.set_selected(selected as u32);
        self.menu.set_visible(items.len() > 1);
        self.only.set_visible(items.len() == 1);
        self.value.set_label(&items[selected]);
    }
}

/// A menu's entries in full, where AdwComboRow's own cut them short. One with a
/// problem, given by position, is greyed with its reason.
fn menu_items(menu: &adw::ComboRow, problems: Vec<Option<String>>) -> gtk::ListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let menu = menu.downgrade();
    factory.connect_bind(move |_, item| {
        let (Some(menu), Some(item)) = (menu.upgrade(), item.downcast_ref::<gtk::ListItem>())
        else {
            return;
        };
        let text = item.item().and_downcast::<gtk::StringObject>();
        let problem = problems
            .get(item.position() as usize)
            .and_then(Option::as_ref);
        let label = |text: &str| {
            gtk::Label::builder()
                .label(text)
                .xalign(0.0)
                .wrap(true)
                .max_width_chars(40)
                .build()
        };
        let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let text = text.map(|t| t.string().to_string()).unwrap_or_default();
        words.append(&label(&text));
        if let Some(problem) = problem {
            let reason = label(problem);
            reason.add_css_class("caption");
            words.append(&reason);
        }
        words.set_hexpand(true);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.append(&words);
        // By text, not position: a search moves entries without binding them again.
        let check = gtk::Image::from_icon_name("object-select-symbolic");
        menu.bind_property("selected-item", &check, "opacity")
            .transform_to(move |_, chosen: Option<glib::Object>| {
                let chosen = chosen.and_downcast::<gtk::StringObject>();
                let ours = chosen.is_some_and(|c| c.string() == text);
                Some(f64::from(u8::from(ours)))
            })
            .sync_create()
            .build();
        line.append(&check);
        line.set_sensitive(problem.is_none());
        item.set_activatable(problem.is_none());
        item.set_selectable(problem.is_none());
        item.set_child(Some(&line));
    });
    factory.upcast()
}

/// The line under the chosen model, which opens to its processor, CPUs and engine.
#[derive(Clone)]
struct ModelLine {
    row: adw::ExpanderRow,
    processor: ChoiceRow,
    cpus: ChoiceRow,
    engine: ChoiceRow,
    /// What the three menus hold now.
    shown: Rc<RefCell<Option<ModelChoice>>>,
    /// Set while the app sets the menus itself, so that is not read as a choice.
    writing: Rc<std::cell::Cell<bool>>,
}

impl ModelLine {
    fn new() -> Self {
        let row = adw::ExpanderRow::builder().visible(false).build();
        row.set_widget_name("new.choice");
        let processor = ChoiceRow::new(&row, "processor", UiString::Processor.text());
        // Its name and cache size are too long to sit beside the title.
        processor.menu.set_use_subtitle(true);
        Self {
            processor,
            cpus: ChoiceRow::new(&row, "cpus", UiString::Cpus.text()),
            engine: ChoiceRow::new(&row, "engine", UiString::Engine.text()),
            row,
            shown: Rc::default(),
            writing: Rc::default(),
        }
    }

    fn show(&self, choice: ModelChoice, chosen: &OfferingSummary) {
        self.writing.set(true);
        let at = |items: &[String], item: &str| items.iter().position(|i| i == item).unwrap_or(0);
        let processors = &choice.processors;
        self.processor
            .show(processors, at(processors, &chosen.processor));
        let counts: Vec<String> = choice.cpus.iter().map(|c| c.cpus.to_string()).collect();
        self.cpus
            .show(&counts, at(&counts, &chosen.cpus.to_string()));
        let problems: Vec<_> = choice.cpus.iter().map(|c| c.problem.clone()).collect();
        let items = menu_items(&self.cpus.menu, problems);
        self.cpus.menu.set_list_factory(Some(&items));
        let engines: Vec<String> = choice.engines.iter().map(|e| engine_name(e)).collect();
        let engine = at(&choice.engines, &chosen.engine);
        self.engine.show(&engines, engine);
        self.row.set_title(&choice.line);
        self.row.set_visible(true);
        // The header inside the expander is what takes focus; it reads the commas.
        let mut header = Vec::new();
        crate::automation::descendants(
            self.row.upcast_ref(),
            &|w| w.is::<adw::ActionRow>(),
            &mut header,
        );
        if let Some(header) = header.first() {
            header.reset_relation(gtk::AccessibleRelation::LabelledBy);
            header.update_property(&[gtk::accessible::Property::Label(&choice.spoken)]);
        }
        *self.shown.borrow_mut() = Some(choice);
        self.writing.set(false);
    }

    /// The three menu values, as the choice to ask the core for. The configuration in
    /// use goes too, so its node boards are kept where the new values still allow them.
    fn wanted(&self, current: &str) -> Option<ModelWanted> {
        let shown = self.shown.borrow();
        let shown = shown.as_ref()?;
        let at = |row: &ChoiceRow| row.menu.selected() as usize;
        Some(ModelWanted {
            processor: shown.processors.get(at(&self.processor)).cloned(),
            cpus: shown.cpus.get(at(&self.cpus)).map(|c| c.cpus),
            engine: shown.engines.get(at(&self.engine)).cloned(),
            id: Some(current.into()),
        })
    }
}

fn machine_search(
    dialog: &adw::Dialog,
    browser: &adw::ExpanderRow,
    offerings: &[OfferingSummary],
    choose: impl Fn(&str) + 'static,
) {
    let search = gtk::SearchEntry::builder()
        .placeholder_text(UiString::SearchMachineCatalogue.text())
        .margin_start(12)
        .margin_end(12)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    search.set_widget_name("new.search");
    browser.add_row(&search);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .min_content_height(160)
        .max_content_height(320)
        .propagate_natural_height(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build();
    browser.add_row(&scroller);
    let rows = Rc::new(model_rows(offerings));
    for model in rows.iter() {
        let row = adw::ActionRow::builder()
            .title(&model.label)
            .activatable(true)
            .build();
        row.set_widget_name(&format!("new.offering.{}", model.product));
        list.append(&row);
    }
    let (models, query) = (rows.clone(), search.clone());
    list.set_filter_func(move |row| {
        models
            .get(row.index() as usize)
            .is_some_and(|model| model.matches(&query.text()))
    });
    let families = rows.clone();
    list.set_header_func(move |row, before| {
        let family = &families[row.index() as usize].family;
        let previous = before.map(|row| &families[row.index() as usize].family);
        let label = (previous != Some(family)).then(|| {
            gtk::Label::builder()
                .label(family)
                .xalign(0.0)
                .margin_start(12)
                .margin_top(6)
                .css_classes(["heading"])
                .build()
        });
        row.set_header(label.as_ref());
    });
    let select = {
        let (rows, browser) = (rows.clone(), browser.downgrade());
        Rc::new(move |row: &gtk::ListBoxRow| {
            if let Some(model) = rows.get(row.index() as usize) {
                choose(&model.product);
                if let Some(browser) = browser.upgrade() {
                    browser.set_expanded(false);
                }
            }
        })
    };
    {
        let select = select.clone();
        list.connect_row_activated(move |_, row| select(row));
    }
    {
        let list = list.clone();
        search.connect_search_changed(move |_| list.invalidate_filter());
    }
    search.connect_activate(move |_| {
        let mut row = list.row_at_index(0);
        while let Some(item) = row {
            if item.is_child_visible() {
                select(&item);
                break;
            }
            row = list.row_at_index(item.index() + 1);
        }
    });
    let keys = gtk::EventControllerKey::new();
    {
        let (dialog, browser) = (dialog.downgrade(), browser.downgrade());
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(browser) = browser.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let ctrl = gtk::gdk::ModifierType::CONTROL_MASK;
            let focus = dialog.upgrade().and_then(|window| window.focus());
            if mods.contains(ctrl) && key == gtk::gdk::Key::f {
                browser.set_expanded(true);
                search.grab_focus();
                return glib::Propagation::Stop;
            }
            if !browser.is_expanded()
                && !mods.intersects(ctrl | gtk::gdk::ModifierType::ALT_MASK)
                && !focus.is_some_and(|widget| widget.is::<gtk::Editable>())
            {
                if let Some(c) = key.to_unicode().filter(|c| c.is_alphanumeric()) {
                    browser.set_expanded(true);
                    search.set_text(&c.to_string());
                    search.grab_focus();
                    search.set_position(-1);
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
    }
    dialog.add_controller(keys);
}

fn new_machine_dialog(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    offerings: Vec<origami_core::facade::OfferingSummary>,
    image: Option<std::path::PathBuf>,
) {
    let dialog = adw::Dialog::builder()
        .title(UiString::NewMachine.text())
        .content_width(460)
        .content_height(680)
        .build();
    dialog.set_widget_name("new.dialog");
    let page = adw::PreferencesPage::new();
    let catalogue = offerings.clone();
    let machine_chosen = Rc::new(std::cell::Cell::new(false));
    let g = adw::PreferencesGroup::builder()
        .title(UiString::Machine.text())
        .build();
    g.set_widget_name("new.machine");
    // The chosen model's configurations, as the Model menu lists them.
    let shown_offerings = Rc::new(RefCell::new(Vec::<OfferingSummary>::new()));
    let combo = adw::ComboRow::builder()
        .title(UiString::Model.text())
        .enable_search(true)
        .selected(gtk::INVALID_LIST_POSITION)
        .build();
    combo.set_widget_name("new.model");
    // Its entries differ near their ends, so the chosen one goes under the title.
    combo.set_use_subtitle(true);
    combo.set_list_factory(Some(&menu_items(&combo, Vec::new())));
    combo.set_expression(Some(&gtk::PropertyExpression::new(
        gtk::StringObject::static_type(),
        None::<&gtk::Expression>,
        "string",
    )));
    combo.set_search_match_mode(gtk::StringFilterMatchMode::Substring);
    let offerings = shown_offerings;
    let name = adw::EntryRow::builder()
        .title(UiString::Name.text())
        .activates_default(true)
        .build();
    name.set_widget_name("new.name");
    let all_machines = adw::ExpanderRow::builder()
        .title(UiString::ChooseAMachine.text())
        .build();
    all_machines.set_widget_name("new.all-machines");
    g.add(&all_machines);
    let line = ModelLine::new();
    g.add(&line.row);
    // Which configurations have a ready-made disk; the core's starting choice asks.
    let with_disk = Rc::new(RefCell::new(Vec::<String>::new()));
    {
        let (core, with_disk) = (app.core.clone(), with_disk.clone());
        glib::spawn_future_local(async move {
            let found = gtk::gio::spawn_blocking(move || core.ready_catalogue()).await;
            if let Ok(Ok(found)) = found {
                *with_disk.borrow_mut() = found
                    .iter()
                    .filter(|o| !o.disks.is_empty())
                    .map(|o| format!("{}:{}", o.engine, o.offering))
                    .collect();
            }
        });
    }
    let suggested_name = {
        let (core, name) = (app.core.clone(), name.clone());
        let last = RefCell::new(String::new());
        Rc::new(move |product: &str| {
            if name.text().is_empty() || name.text().as_str() == last.borrow().as_str() {
                let candidate = core.suggested_machine_name(product);
                name.set_text(&candidate);
                *last.borrow_mut() = candidate;
            }
        })
    };
    let screen_note = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .margin_top(8)
        .margin_start(12)
        .margin_end(12)
        .css_classes(["dim-label"])
        .visible(false)
        .build();
    screen_note.set_widget_name("new.screen-note");
    {
        let (offerings, screen_note) = (offerings.clone(), screen_note.clone());
        combo.connect_selected_notify(move |combo| {
            let offerings = offerings.borrow();
            let note = offerings
                .get(combo.selected() as usize)
                .and_then(|o| o.screen_note.as_deref());
            screen_note.set_text(note.unwrap_or(""));
            screen_note.set_visible(note.is_some());
        });
    }
    // Only for a model whose PROM nobody can download.
    let prom_row = adw::ActionRow::builder()
        .title(UiString::BootProm.text())
        .use_markup(false)
        .activatable(true)
        .visible(false)
        .build();
    prom_row.set_widget_name("new.prom");
    let prom = Rc::new(RefCell::new(None::<std::path::PathBuf>));
    g.add(&prom_row);
    g.add(&screen_note);
    page.add(&g);

    // The disk: one radio row per way to get one, in the core's order and words.
    let disk_group = adw::PreferencesGroup::builder()
        .title(UiString::Disk.text())
        .build();
    disk_group.set_widget_name("new.disk-group");
    disk_group.set_visible(false);
    let disk_details = adw::ExpanderRow::builder()
        .title(UiString::ChangeSystemDisk.text())
        .use_markup(false)
        .build();
    disk_details.set_widget_name("new.disk-details");
    disk_group.add(&disk_details);
    let disk_space = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .margin_top(8)
        .margin_start(12)
        .margin_end(12)
        .visible(false)
        .build();
    disk_space.set_widget_name("new.disk-space");
    disk_group.add(&disk_space);
    let login_hint = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .visible(false)
        .build();
    login_hint.set_widget_name("new.disk-login-hint");
    disk_group.add(&login_hint);
    let retry = adw::ActionRow::builder()
        .title(UiString::RetryMachineCatalogue.text())
        .subtitle(UiString::ConnectToRefreshReadyMadeDisks.text())
        .activatable(true)
        .visible(false)
        .build();
    retry.set_widget_name("new.disk-retry");
    disk_group.add(&retry);
    let labels = origami_core::facade::disk_labels();
    let choice = Rc::new(std::cell::Cell::new(DiskChoice::NoDisk));
    let mut radios: Vec<(DiskChoice, adw::ActionRow, gtk::CheckButton)> = Vec::new();
    let mut first: Option<gtk::CheckButton> = None;
    let mut options = origami_core::facade::disk_options(true);
    let empty = origami_core::facade::disk_options_for(false, false)
        .into_iter()
        .find(|option| option.choice == DiskChoice::Empty)
        .expect("the non-IRIX disk options include Empty");
    options.insert(2, empty);
    for o in options {
        let id = match o.choice {
            DiskChoice::Ready => "ready",
            DiskChoice::Install => "install",
            DiskChoice::Empty => "empty",
            DiskChoice::Image => "image",
            DiskChoice::NoDisk => "none",
        };
        let radio = gtk::CheckButton::builder()
            .valign(gtk::Align::Center)
            .build();
        radio.set_widget_name(&format!("new.disk.{id}"));
        match &first {
            Some(f) => radio.set_group(Some(f)),
            None => first = Some(radio.clone()),
        }
        let row = adw::ActionRow::builder()
            .title(&o.title)
            .subtitle(&o.caption)
            .activatable_widget(&radio)
            .build();
        row.set_widget_name(&format!("new.disk-row.{id}"));
        row.add_prefix(&radio);
        disk_details.add_row(&row);
        radios.push((o.choice, row, radio));
    }
    let row_of = |c: DiskChoice| {
        radios
            .iter()
            .find(|r| r.0 == c)
            .map(|r| r.1.clone())
            .unwrap()
    };
    let ready_row = row_of(DiskChoice::Ready);
    let install_row = row_of(DiskChoice::Install);
    let empty_row = row_of(DiskChoice::Empty);
    ready_row.set_visible(false);
    empty_row.set_visible(false);
    install_row.set_visible(false);
    let size = adw::SpinRow::with_range(1.0, 2048.0, 1.0);
    size.set_title(UiString::DiskSize.text());
    size.add_suffix(
        &gtk::Label::builder()
            .label(UiString::Gb.text())
            .css_classes(["dim-label"])
            .build(),
    );
    size.set_value(f64::from(labels.default_gb));
    size.set_widget_name("new.size");
    size.set_visible(false);
    let choose = adw::ActionRow::builder()
        .title(UiString::ChooseAnImage.text())
        .activatable(true)
        .visible(false)
        .build();
    choose.set_widget_name("new.image");
    let release = adw::ComboRow::builder()
        .title(&labels.release)
        .use_subtitle(true)
        .visible(false)
        .build();
    release.set_widget_name("new.release");
    for w in [
        release.upcast_ref::<gtk::Widget>(),
        size.upcast_ref(),
        choose.upcast_ref(),
    ] {
        disk_details.add_row(w);
    }
    let name_group = adw::PreferencesGroup::new();
    name_group.add(&name);
    page.add(&name_group);
    page.add(&disk_group);
    let ready_chosen = Rc::new(std::cell::Cell::new(false));
    let ready_disks = Rc::new(RefCell::new(Vec::<origami_core::facade::ReadyDisk>::new()));
    let disk_words = Rc::new(RefCell::new(Vec::<origami_core::facade::DiskOption>::new()));
    let creating = Rc::new(std::cell::Cell::new(false));
    let image_ok = Rc::new(std::cell::Cell::new(false));
    let identity = IdentityForm::new();
    identity.group.set_visible(false);
    identity.advanced.add_row(&combo);
    let create = gtk::Button::builder()
        .label(UiString::Create.text())
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    create.set_widget_name("new.create");
    let ready = {
        let (create, name, choice, image_ok, id_ok, prom_row, prom, ready_chosen, creating) = (
            create.clone(),
            name.clone(),
            choice.clone(),
            image_ok.clone(),
            identity.ok.clone(),
            prom_row.clone(),
            prom.clone(),
            ready_chosen.clone(),
            creating.clone(),
        );
        let (machine_chosen, disk_group, identity_group) = (
            machine_chosen.clone(),
            disk_group.clone(),
            identity.group.clone(),
        );
        Rc::new(move || {
            let chosen = machine_chosen.get();
            disk_group.set_visible(chosen);
            identity_group.set_visible(chosen);
            let named = !name.text().trim().is_empty();
            let has_prom = !prom_row.get_visible() || prom.borrow().is_some();
            create.set_sensitive(
                chosen
                    && named
                    && !creating.get()
                    && has_prom
                    && id_ok.get()
                    && (choice.get() != DiskChoice::Ready || ready_chosen.get())
                    && (choice.get() != DiskChoice::Image || image_ok.get()),
            );
        })
    };
    {
        // A PROM fits one model, so another choice asks again.
        let (offerings, model, prom_row, prom, ready) = (
            offerings.clone(),
            combo.clone(),
            prom_row.clone(),
            prom.clone(),
            ready.clone(),
        );
        let ask = Rc::new(move || {
            let supplied = offerings
                .borrow()
                .get(model.selected() as usize)
                .is_some_and(|o| o.firmware == origami_core::facade::FirmwareSource::UserSupplied);
            prom_row.set_visible(supplied);
            prom_row.set_subtitle(UiString::ChooseFile.text());
            *prom.borrow_mut() = None;
            ready();
        });
        ask();
        combo.connect_selected_notify(move |_| ask());
    }
    // The preview follows the configuration and what is typed in Advanced.
    let refresh = {
        let (app, identity, offerings, combo, ready) = (
            app.clone(),
            identity.clone(),
            offerings.clone(),
            combo.clone(),
            ready.clone(),
        );
        Rc::new(move || {
            let offering = offerings
                .borrow()
                .get(combo.selected() as usize)
                .map(|o| (o.id.clone(), o.engine.clone()));
            if let Some((offering, engine)) = offering {
                identity.refresh(&app, offering, Some(engine), ready.clone());
            }
        })
    };
    identity.watch(refresh.clone());
    {
        let refresh = refresh.clone();
        combo.connect_selected_notify(move |_| refresh());
    }
    refresh();
    let form = {
        let (image_ok, ready) = (image_ok.clone(), ready.clone());
        disks::ImageForm::new(app, None, move |ok| {
            image_ok.set(ok);
            ready();
        })
    };
    form.group.set_visible(false);
    // Which rows the chosen way shows; the rows' own radios set it.
    let disk_summary = {
        let (choice, release, ready_disks, details) = (
            choice.clone(),
            release.clone(),
            ready_disks.clone(),
            disk_details.clone(),
        );
        let (disk_space, login_hint, ready_chosen) =
            (disk_space.clone(), login_hint.clone(), ready_chosen.clone());
        let disk_words = disk_words.clone();
        Rc::new(move || {
            let chosen = choice.get();
            let words = disk_words.borrow();
            let title = words
                .iter()
                .find(|option| option.choice == chosen)
                .map_or(UiString::Disk.text(), |option| option.title.as_str());
            let disks = ready_disks.borrow();
            let disk = (chosen == DiskChoice::Ready)
                .then(|| disks.get(release.selected() as usize))
                .flatten();
            details.set_title(title);
            details.set_subtitle(disk.map_or("", |d| d.label.as_str()));
            let ready = disk.filter(|_| ready_chosen.get());
            let requirement = ready.map_or("", |disk| disk.space_required.as_str());
            disk_space.set_text(requirement);
            disk_space.set_visible(!requirement.is_empty());
            let hint = ready.and_then(|disk| disk.login_hint.as_deref());
            login_hint.set_text(hint.unwrap_or(""));
            login_hint.set_visible(hint.is_some());
        })
    };
    {
        let update = disk_summary.clone();
        release.connect_selected_notify(move |_| update());
    }
    let sync = {
        let (
            choice,
            release,
            size,
            choose,
            form,
            ready,
            disk_summary,
            ready_chosen,
            machine_chosen,
        ) = (
            choice.clone(),
            release.clone(),
            size.clone(),
            choose.clone(),
            form.clone(),
            ready.clone(),
            disk_summary.clone(),
            ready_chosen.clone(),
            machine_chosen.clone(),
        );
        Rc::new(move || {
            let c = choice.get();
            release.set_visible(c == DiskChoice::Ready && ready_chosen.get());
            size.set_visible(matches!(c, DiskChoice::Install | DiskChoice::Empty));
            choose.set_visible(c == DiskChoice::Image);
            form.group
                .set_visible(machine_chosen.get() && c == DiskChoice::Image);
            disk_summary();
            ready();
        })
    };
    // Ask the core for a model's configuration and set the Model menu to it.
    let configure = {
        let (catalogue, offerings, combo, line, with_disk) = (
            catalogue.clone(),
            offerings.clone(),
            combo.clone(),
            line.clone(),
            with_disk.clone(),
        );
        Rc::new(move |product: &str, wanted: ModelWanted| {
            let listed: Vec<Listed> = catalogue.iter().map(Listed::from).collect();
            let Some(choice) = model_choice(&listed, product, &wanted, &with_disk.borrow()) else {
                return;
            };
            let at = choice
                .configurations
                .iter()
                .position(|&i| i == choice.offering);
            let at = at.unwrap_or(0) as u32;
            let same = (offerings.borrow().first()).is_some_and(|o| o.product == product);
            if same {
                combo.set_selected(at);
                return;
            }
            let list: Vec<OfferingSummary> = (choice.configurations.iter())
                .map(|&i| catalogue[i].clone())
                .collect();
            let labels = model_labels(&list);
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let chosen = catalogue[choice.offering].clone();
            line.writing.set(true);
            *offerings.borrow_mut() = list;
            combo.set_model(Some(&gtk::StringList::new(&labels)));
            combo.set_selected(at);
            line.row.set_expanded(false);
            line.show(choice, &chosen);
        })
    };
    // The line follows the configuration, whether the Model menu or the line chose it.
    {
        let (catalogue, offerings, line) = (catalogue.clone(), offerings.clone(), line.clone());
        combo.connect_selected_notify(move |combo| {
            if line.writing.get() {
                return;
            }
            let Some(o) = offerings.borrow().get(combo.selected() as usize).cloned() else {
                return;
            };
            let wanted = ModelWanted {
                processor: Some(o.processor.clone()),
                cpus: Some(o.cpus),
                engine: Some(o.engine.clone()),
                id: Some(o.id.clone()),
            };
            let listed: Vec<Listed> = catalogue.iter().map(Listed::from).collect();
            if let Some(choice) = model_choice(&listed, &o.product, &wanted, &[]) {
                let spoken = choice.spoken.clone();
                line.show(choice, &o);
                line.row
                    .upcast_ref::<gtk::Widget>()
                    .announce(&spoken, gtk::AccessibleAnnouncementPriority::Medium);
            }
        });
    }
    for menu in [&line.processor, &line.cpus, &line.engine] {
        let (offerings, combo, line, configure) = (
            offerings.clone(),
            combo.clone(),
            line.clone(),
            configure.clone(),
        );
        menu.menu.connect_selected_notify(move |_| {
            if line.writing.get() {
                return;
            }
            let current = (offerings.borrow().get(combo.selected() as usize))
                .map(|o| (o.product.clone(), o.id.clone()));
            let Some((product, id)) = current else {
                return;
            };
            if let Some(wanted) = line.wanted(&id) {
                configure(&product, wanted);
            }
        });
    }
    let select_model = {
        let (combo, offerings, suggested_name) =
            (combo.clone(), offerings.clone(), suggested_name.clone());
        let (chosen, choice, form, ready) = (
            machine_chosen.clone(),
            choice.clone(),
            form.clone(),
            ready.clone(),
        );
        Rc::new(move |product: &str| {
            // Picking the chosen machine again keeps its boot PROM and disk.
            if chosen.get()
                && (offerings.borrow().get(combo.selected() as usize))
                    .is_some_and(|o| o.product == product)
            {
                suggested_name(product);
                return;
            }
            chosen.set(true);
            configure(product, ModelWanted::default());
            suggested_name(product);
            form.group.set_visible(choice.get() == DiskChoice::Image);
            ready();
        })
    };
    machine_search(&dialog, &all_machines, &catalogue, move |product| {
        select_model(product);
    });
    let show_model = {
        let offerings = offerings.clone();
        Rc::new(move |row: &adw::ExpanderRow, combo: &adw::ComboRow| {
            let offerings = offerings.borrow();
            let title = if row.is_expanded() {
                UiString::AllMachines.text()
            } else {
                offerings
                    .get(combo.selected() as usize)
                    .map_or(UiString::ChooseAMachine.text(), |offering| {
                        &offering.product_label
                    })
            };
            row.set_title(title);
        })
    };
    show_model(&all_machines, &combo);
    {
        let (show_model, row) = (show_model.clone(), all_machines.downgrade());
        combo.connect_selected_notify(move |combo| {
            if let Some(row) = row.upgrade() {
                show_model(&row, combo);
            }
        });
    }
    {
        let combo = combo.clone();
        all_machines.connect_expanded_notify(move |row| show_model(row, &combo));
    }
    // Whether the person has picked a way, so a ready-made disk arriving late does not override it.
    let touched = Rc::new(std::cell::Cell::new(false));
    let auto = Rc::new(std::cell::Cell::new(false));
    for (c, _, radio) in &radios {
        let (choice, sync, c, touched, auto) = (
            choice.clone(),
            sync.clone(),
            *c,
            touched.clone(),
            auto.clone(),
        );
        radio.connect_toggled(move |r| {
            if r.is_active() {
                choice.set(c);
                if !auto.get() {
                    touched.set(true);
                }
                sync();
            }
        });
    }
    // The first way offered is the default.
    let set_default = {
        let (radios, auto) = (radios.clone(), auto.clone());
        Rc::new(move || {
            let at = radios
                .iter()
                .find(|(_, row, _)| row.get_visible() && row.is_sensitive())
                .map(|(_, _, r)| r.clone());
            auto.set(true);
            if let Some(r) = at {
                r.set_active(true);
            }
            auto.set(false);
        })
    };
    let apply_disk_options = {
        let (radios, disk_words, form) = (radios.clone(), disk_words.clone(), form.clone());
        let touched = touched.clone();
        Rc::new(
            move |offering: &origami_core::facade::OfferingSummary, ready_available: bool| {
                let options = origami_core::facade::disk_options_for_machine(
                    ready_available,
                    &offering.product,
                    offering.runs_irix,
                    origami_core::facade::Platform::Linux,
                );
                for (choice, row, _) in &radios {
                    if let Some(option) = options.iter().find(|option| option.choice == *choice) {
                        row.set_title(&option.title);
                        row.set_subtitle(&option.caption);
                        row.set_visible(*choice != DiskChoice::Ready || ready_available);
                    } else {
                        row.set_visible(false);
                    }
                }
                *disk_words.borrow_mut() = options;
                // Between Windows and IRIX the disk choice starts afresh.
                if form.set_product(&offering.product) {
                    touched.set(false);
                }
            },
        )
    };
    {
        let (form, parent) = (form.clone(), parent.clone());
        choose.connect_activated(move |_| form.choose(&parent));
    }
    // The disks that fit the chosen model, asked of the server off the UI thread.
    let asked = Rc::new(std::cell::Cell::new(0u32));
    let refresh_disks = {
        let (app, offerings, ready_disks, asked) = (
            app.clone(),
            offerings.clone(),
            ready_disks.clone(),
            asked.clone(),
        );
        let (release, radios, choice, touched, ready_chosen, ready) = (
            release.clone(),
            radios.clone(),
            choice.clone(),
            touched.clone(),
            ready_chosen.clone(),
            ready.clone(),
        );
        let (disk_details, set_default, disk_summary) = (
            disk_details.clone(),
            set_default.clone(),
            disk_summary.clone(),
        );
        let (prom, retry) = (prom.clone(), retry.clone());
        let (disk_space, login_hint) = (disk_space.clone(), login_hint.clone());
        let apply_disk_options = apply_disk_options.clone();
        Rc::new(move |combo: &adw::ComboRow| {
            let Some(offering) = offerings.borrow().get(combo.selected() as usize).cloned() else {
                return;
            };
            apply_disk_options(&offering, true);
            if !touched.get()
                || radios
                    .iter()
                    .any(|(c, row, _)| *c == choice.get() && !row.get_visible())
            {
                set_default();
            }
            asked.set(asked.get() + 1);
            let (turn, core) = (asked.get(), app.core.clone());
            let prom = prom.borrow().clone();
            ready_chosen.set(false);
            disk_space.set_visible(false);
            login_hint.set_visible(false);
            ready();
            let (asked, ready_disks, release, radios, choice, touched, ready_chosen, ready) = (
                asked.clone(),
                ready_disks.clone(),
                release.clone(),
                radios.clone(),
                choice.clone(),
                touched.clone(),
                ready_chosen.clone(),
                ready.clone(),
            );
            let (disk_details, set_default, disk_summary) = (
                disk_details.clone(),
                set_default.clone(),
                disk_summary.clone(),
            );
            let apply_disk_options = apply_disk_options.clone();
            let retry = retry.clone();
            let lookup_offering = offering.clone();
            glib::spawn_future_local(async move {
                let result = gtk::gio::spawn_blocking(move || {
                    core.chooser_disks(
                        &lookup_offering.id,
                        &lookup_offering.engine,
                        prom.as_deref(),
                    )
                })
                .await;
                if turn != asked.get() {
                    return;
                }
                let (found, failed) = match result {
                    Ok(Ok(refresh)) => (refresh.entries, !refresh.fetched),
                    _ => (Vec::new(), true),
                };
                retry.set_visible(failed);
                apply_disk_options(&offering, failed || !found.is_empty());
                let selected = ready_disks
                    .borrow()
                    .get(release.selected() as usize)
                    .and_then(|previous| found.iter().position(|disk| disk.name == previous.name))
                    .unwrap_or(0);
                ready_chosen.set(!found.is_empty());
                let labels = gtk::StringList::new(
                    &found.iter().map(|d| d.label.as_str()).collect::<Vec<_>>(),
                );
                *ready_disks.borrow_mut() = found;
                release.set_model(Some(&labels));
                release.set_selected(selected as u32);
                if !failed && !ready_chosen.get() {
                    disk_details.set_expanded(true);
                }
                let gone = radios
                    .iter()
                    .any(|(c, row, _)| *c == choice.get() && !row.get_visible());
                if gone || !touched.get() {
                    set_default();
                }
                release.set_visible(choice.get() == DiskChoice::Ready && ready_chosen.get());
                disk_summary();
                ready();
            });
        })
    };
    refresh_disks(&combo);
    {
        let refresh = refresh_disks.clone();
        combo.connect_selected_notify(move |combo| refresh(combo));
    }
    {
        let (combo, refresh) = (combo.clone(), refresh_disks.clone());
        retry.connect_activated(move |_| refresh(&combo));
    }
    {
        let (parent, prom, combo, refresh) = (
            parent.clone(),
            prom.clone(),
            combo.clone(),
            refresh_disks.clone(),
        );
        prom_row.connect_activated(move |row| {
            let (row, prom, combo, refresh) =
                (row.clone(), prom.clone(), combo.clone(), refresh.clone());
            disks::pick_path(&parent, UiString::ChooseTheBootProm.text(), move |file| {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                row.set_subtitle(&name);
                *prom.borrow_mut() = Some(file);
                refresh(&combo);
            });
        });
    }
    let err = gtk::Label::builder()
        .wrap(true)
        .css_classes(["error"])
        .visible(false)
        .xalign(0.0)
        .build();
    name_group.add(&err);
    // The chosen image stays beside the choice that shows it, above Advanced.
    page.add(&form.group);
    page.add(&identity.group);
    let progress = adw::PreferencesGroup::new();
    let bar = gtk::ProgressBar::builder().visible(false).build();
    let line = gtk::Label::builder().visible(false).build();
    let stop = gtk::Button::builder()
        .label(UiString::Cancel.text())
        .halign(gtk::Align::End)
        .visible(false)
        .build();
    bar.set_widget_name("new.progress");
    stop.set_widget_name("new.stop");
    for w in [
        bar.upcast_ref::<gtk::Widget>(),
        line.upcast_ref(),
        stop.upcast_ref(),
    ] {
        progress.add(w);
    }
    page.add(&progress);
    {
        let (ready, name) = (ready.clone(), name.clone());
        name.connect_changed(move |n| {
            n.remove_css_class("error");
            ready();
        });
    }
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    let cancel = gtk::Button::builder()
        .label(UiString::Cancel.text())
        .build();
    cancel.set_widget_name("new.cancel");
    {
        let dialog = dialog.clone();
        cancel.connect_clicked(move |_| {
            dialog.close();
        });
    }
    header.pack_start(&cancel);
    header.pack_end(&create);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    dialog.set_child(Some(&view));
    dialog.set_default_widget(Some(&create));
    dialog.set_focus(Some(&all_machines));
    {
        let (app, dialog, combo, name, err) = (
            app.clone(),
            dialog.clone(),
            combo.clone(),
            name.clone(),
            err.clone(),
        );
        let (choice, size, form, identity) =
            (choice.clone(), size.clone(), form.clone(), identity.clone());
        let (release, ready_disks) = (release.clone(), ready_disks.clone());
        let (bar, line, stop) = (bar.clone(), line.clone(), stop.clone());
        let parent = parent.clone();
        let controls = [
            g.clone(),
            disk_group.clone(),
            name_group.clone(),
            identity.group.clone(),
            form.group.clone(),
        ];
        let ready = ready.clone();
        create.connect_clicked(move |b| {
            if creating.get() {
                return;
            }
            let Some(o) = offerings.borrow().get(combo.selected() as usize).cloned() else {
                return;
            };
            // The list loads in the background: a pick that no longer exists is refused, not made a bare machine.
            if choice.get() == DiskChoice::Ready
                && ready_disks
                    .borrow()
                    .get(release.selected() as usize)
                    .is_none()
            {
                err.set_label("Pick a ready-made disk again.");
                err.set_visible(true);
                return;
            }
            let request =
                CreateRequest {
                    emu_id: Some(identity.id.text().to_string()),
                    mac: identity.mac(),
                    name: name.text().trim().to_string(),
                    offering: o.id.clone(),
                    engine: Some(o.engine.clone()),
                    system_disk: match choice.get() {
                        DiskChoice::Install | DiskChoice::Empty => Some(SystemDisk::Empty {
                            gb: size.value() as u32,
                        }),
                        DiskChoice::Image => {
                            form.request()
                                .map(|(file, copy, overlay)| SystemDisk::Image {
                                    file,
                                    copy,
                                    overlay,
                                })
                        }
                        DiskChoice::Ready => ready_disks
                            .borrow()
                            .get(release.selected() as usize)
                            .map(|d| SystemDisk::Ready {
                                name: d.name.clone(),
                            }),
                        DiskChoice::NoDisk => None,
                    },
                    windows: (choice.get() == DiskChoice::Image)
                        .then(|| form.windows())
                        .flatten(),
                    boot_prom: prom.borrow().clone(),
                    ..Default::default()
                };
            creating.set(true);
            b.set_sensitive(false);
            controls.iter().for_each(|group| group.set_sensitive(false));
            let resume = {
                let (controls, creating, ready) =
                    (controls.clone(), creating.clone(), ready.clone());
                Rc::new(move || {
                    creating.set(false);
                    controls.iter().for_each(|group| group.set_sensitive(true));
                    ready();
                })
            };
            let (app, dialog, err, b, name) = (
                app.clone(),
                dialog.clone(),
                err.clone(),
                b.clone(),
                name.clone(),
            );
            let (install, parent) = (choice.get() == DiskChoice::Install, parent.clone());
            let fail = {
                let (err, b, name, resume) = (err.clone(), b.clone(), name.clone(), resume.clone());
                let download = choice.get() == DiskChoice::Ready;
                move |e: &origami_core::facade::CoreError| {
                    // A taken name belongs on the Name row; anything else under the group.
                    if e.message.starts_with("A machine named") {
                        name.add_css_class("error");
                    }
                    err.set_label(&e.message);
                    err.set_visible(true);
                    if download && !e.message.starts_with("A machine named") {
                        b.set_label(UiString::RetryMachineCatalogue.text());
                    }
                    resume();
                }
            };
            match app.core.create_machine(request) {
                Ok(op) => {
                    let finished = op.clone();
                    disks::follow(op, &bar, &line, &stop, move |state| match state {
                        OperationState::Succeeded => {
                            app::rescan(&app);
                            dialog.close();
                            let opened = finished.result_machine();
                            if let Some(entry) = opened.and_then(|k| app::find_entry(&app, &k)) {
                                let m = app::open(&app, &entry);
                                if let Some(m) = m.filter(|_| install) {
                                    crate::install::open(&app, &parent, &m);
                                }
                            }
                        }
                        // A cancelled copy leaves the machine without a disk; a cancelled download made nothing.
                        OperationState::Cancelled if finished.result_machine().is_some() => {
                            app::rescan(&app);
                            dialog.close();
                        }
                        OperationState::Cancelled => resume(),
                        OperationState::Failed(e) => fail(&e),
                        OperationState::Running => {}
                    });
                }
                Err(e) => fail(&e),
            }
        });
    }
    // A dropped image is answered through the picker's queue, then used as if chosen.
    if let Some(path) = image {
        if let Some((_, _, radio)) = radios.iter().find(|r| r.0 == DiskChoice::Image) {
            disks::queue_pick(path);
            disk_details.set_expanded(true);
            radio.set_active(true);
            form.choose(parent);
        }
    }
    dialog.present(Some(parent));
}

/// New Machine's Advanced rows: the machine ID and the Ethernet address it makes.
#[derive(Clone)]
struct IdentityForm {
    group: adw::PreferencesGroup,
    advanced: adw::ExpanderRow,
    id: adw::EntryRow,
    id_note: gtk::Label,
    shown: adw::ActionRow,
    /// From the machine ID, or Custom.
    address: adw::ComboRow,
    mac: adw::EntryRow,
    mac_note: gtk::Label,
    /// Whether the ID and address can be used, so Create may be offered.
    ok: Rc<std::cell::Cell<bool>>,
    /// Set while the form writes a row itself, so that is not read as typing.
    writing: Rc<std::cell::Cell<bool>>,
    /// The latest question put to the core; older answers are dropped.
    round: Rc<std::cell::Cell<u32>>,
}

impl IdentityForm {
    fn new() -> Self {
        let advanced = adw::ExpanderRow::builder()
            .title(UiString::Advanced.text())
            .build();
        advanced.set_widget_name("new.advanced");
        let id = adw::EntryRow::builder()
            .title(UiString::MachineId.text())
            .activates_default(true)
            .build();
        id.set_widget_name("new.id");
        let note = || {
            gtk::Label::builder()
                .wrap(true)
                .xalign(0.0)
                .margin_start(12)
                .margin_end(12)
                .margin_bottom(6)
                .css_classes(["caption", "dim-label"])
                .build()
        };
        let id_note = note();
        id_note.set_widget_name("new.id-note");
        let shown = adw::ActionRow::builder()
            .title(UiString::Address.text())
            .subtitle_selectable(true)
            .build();
        shown.set_widget_name("new.mac");
        let address = adw::ComboRow::builder()
            .title(UiString::EthernetAddress.text())
            .model(&gtk::StringList::new(&[
                UiString::FromTheMachineId.text(),
                UiString::Custom.text(),
            ]))
            .build();
        address.set_widget_name("new.mac-custom");
        let mac = adw::EntryRow::builder()
            .title("Address (08:00:69:__:__:__)")
            .activates_default(true)
            .visible(false)
            .build();
        mac.set_widget_name("new.mac-entry");
        let mac_note = note();
        mac_note.set_widget_name("new.mac-note");
        mac_note.set_visible(false);
        for row in [
            id.upcast_ref::<gtk::Widget>(),
            id_note.upcast_ref(),
            address.upcast_ref(),
            shown.upcast_ref(),
            mac.upcast_ref(),
            mac_note.upcast_ref(),
        ] {
            advanced.add_row(row);
        }
        let group = adw::PreferencesGroup::new();
        group.add(&advanced);
        let this = Self {
            group,
            advanced,
            id,
            id_note,
            shown,
            address,
            mac,
            mac_note,
            ok: Rc::new(std::cell::Cell::new(true)),
            writing: Rc::new(std::cell::Cell::new(false)),
            round: Rc::new(std::cell::Cell::new(0)),
        };
        this.address.connect_selected_notify({
            let mac = this.mac.clone();
            move |c| mac.set_visible(c.selected() == 1)
        });
        this
    }

    fn custom(&self) -> bool {
        self.address.selected() == 1
    }

    fn watch(&self, refresh: Rc<dyn Fn()>) {
        let (writing, r) = (self.writing.clone(), refresh.clone());
        self.id.connect_changed(move |_| {
            if !writing.get() {
                r()
            }
        });
        let (writing, r) = (self.writing.clone(), refresh.clone());
        self.mac.connect_changed(move |_| {
            if !writing.get() {
                r()
            }
        });
        self.address.connect_selected_notify(move |_| refresh());
    }

    fn mac(&self) -> Option<String> {
        let typed = self.mac.text().trim().to_string();
        (self.custom() && !typed.is_empty()).then_some(typed)
    }

    fn refresh(
        &self,
        app: &Rc<App>,
        offering: String,
        engine: Option<String>,
        ready: Rc<dyn Fn()>,
    ) {
        let (core, id, mac) = (app.core.clone(), self.id.text().to_string(), self.mac());
        let round = self.round.get() + 1;
        self.round.set(round);
        self.ok.set(false);
        ready();
        let this = self.clone();
        glib::spawn_future_local(async move {
            let asked = id.clone();
            let preview = gtk::gio::spawn_blocking(move || {
                core.preview_new_identity(&offering, engine.as_deref(), &id, mac.as_deref())
                    .map_err(|e| e.message)
            })
            .await;
            // A later change has asked again; its answer is the one to show.
            if this.round.get() != round {
                return;
            }
            let (shown, problem, field, next) = match preview {
                Ok(Ok(p)) => {
                    // The next free ID fills an empty field, never one the person has started typing.
                    if asked.trim().is_empty() && this.id.text().trim().is_empty() {
                        this.writing.set(true);
                        this.id.set_text(&p.emu_id.to_string());
                        this.writing.set(false);
                    }
                    if !p.from_id {
                        this.address.set_selected(1);
                    }
                    if this.round.get() != round {
                        return;
                    }
                    this.address.set_sensitive(p.from_id);
                    let shown = if p.mac.is_empty() {
                        "Set by the machine".into()
                    } else {
                        p.mac
                    };
                    (shown, p.problem, p.problem_field, Some(p.emu_id))
                }
                Ok(Err(e)) => (String::new(), Some(e), None, None),
                Err(_) => (
                    String::new(),
                    Some("The address could not be checked.".into()),
                    None,
                    None,
                ),
            };
            this.shown.set_subtitle(&shown);
            let on_id = problem.is_some() && field != Some(IdentityField::Address);
            let on_address = problem.is_some() && field == Some(IdentityField::Address);
            let set = |row: &adw::EntryRow, note: &gtk::Label, text: String, bad: bool| {
                row.remove_css_class("error");
                note.remove_css_class("error");
                note.remove_css_class("dim-label");
                if bad {
                    row.add_css_class("error");
                }
                note.add_css_class(if bad { "error" } else { "dim-label" });
                note.set_label(&text);
                note.set_visible(!text.is_empty());
            };
            let message = problem.clone().unwrap_or_default();
            let caption = next
                .map(origami_core::facade::machine_id_caption)
                .unwrap_or_default();
            set(
                &this.id,
                &this.id_note,
                if on_id { message.clone() } else { caption },
                on_id,
            );
            set(
                &this.mac,
                &this.mac_note,
                if on_address { message } else { String::new() },
                on_address,
            );
            this.ok.set(problem.is_none());
            ready();
        });
    }
}

#[cfg(test)]
mod engine_tests {
    use super::*;

    fn offering(id: &str, engine: &str) -> OfferingSummary {
        OfferingSummary {
            id: id.into(),
            label: id.into(),
            engine: engine.into(),
            product: String::new(),
            product_label: String::new(),
            family: String::new(),
            search_terms: String::new(),
            processor: String::new(),
            has_display: false,
            runs_irix: true,
            screen_note: None,
            nodes: 1,
            cpus: 1,
            memory_default_mib: 0,
            memory_accepted_mib: Vec::new(),
            firmware: origami_core::facade::FirmwareSource::Bundled,
            memory_choices: Vec::new(),
        }
    }

    fn configuration(product: &str, engine: &str, label: &str, terms: &str) -> OfferingSummary {
        OfferingSummary {
            label: label.into(),
            product: product.into(),
            product_label: product.to_uppercase(),
            search_terms: terms.into(),
            ..offering(label, engine)
        }
    }

    #[test]
    fn each_model_is_one_row_found_by_any_of_its_configurations() {
        let rows = model_rows(&[
            configuration("o2", "qemu", "O2 R5000", "r5000"),
            configuration("indy", "iris", "Indy", "r4400"),
            configuration("o2", "iris", "O2 R10000", "r10000"),
        ]);
        let found = |query| {
            (rows.iter())
                .filter(|row| row.matches(query))
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(found(""), ["INDY", "O2"]);
        assert_eq!(found("R10000"), ["O2"]);
        assert_eq!(found("o2 r5000"), ["O2"]);
        // Words from two different configurations are no match.
        assert!(found("r5000 r10000").is_empty());
    }

    #[test]
    fn the_model_menu_names_the_engine_where_two_share_a_label() {
        let labels = model_labels(&[
            configuration("o2", "qemu", "O2", ""),
            configuration("o2", "iris", "O2", ""),
            configuration("o2", "qemu", "O2 R12000", ""),
        ]);
        let both = [
            format!("O2, {}", engine_name("qemu")),
            format!("O2, {}", engine_name("iris")),
        ];
        assert_eq!(labels, [&both[0], &both[1], "O2 R12000"]);
    }

    #[test]
    fn windows_shares_policy_disables_adding_and_surfaces_core_note() {
        let policy = origami_core::facade::SharesPolicy {
            can_add: false,
            note: "Windows can't use Origami's shared folders yet. To bring files in, attach a CD image.".into(),
        };
        let (title, sentence, can_add) = shares_empty_text(&policy);
        assert_eq!(title, UiString::SharedFolders.text());
        assert_eq!(sentence, policy.note);
        assert!(!can_add);
    }
}
