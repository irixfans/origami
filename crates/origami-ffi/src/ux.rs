//! The redesign's words and cards over the facade: thin mirrors of its types and
//! calls. The core owns every word.

use crate::control::*;
use crate::flow::OrigamiInstallFlow;
use origami_core::facade as f;

mirror!(OrigamiTone, f::Tone, None, Success, Caution, Critical);
mirror!(OrigamiSurface, f::Surface, Screen, Console);
mirror!(
    OrigamiShownState,
    f::ShownState,
    Stopped,
    Starting,
    Running,
    Paused,
    Saving,
    LeftRunning,
    Installing,
    NoPicture,
    Exited,
    NeedsUpgrade,
    CantOpen
);
mirror!(
    OrigamiActionKind,
    f::ActionKind,
    OpenConsole,
    PowerOff,
    ForceQuit,
    Reconnect,
    Resume,
    Upgrade,
    ShowInFolder,
    TryAgain,
    OpenSettings,
    ChooseFirmware,
    ChooseDisk
);
mirror!(OrigamiButtonRole, f::ButtonRole, Safe, Destructive, Cancel);
mirror!(
    OrigamiEmptyKind,
    f::EmptyKind,
    NoMachines,
    NoneSelected,
    NoSharedFolders,
    NoDownloadedDisks
);
mirror!(
    OrigamiDiskChoice,
    f::DiskChoice,
    Ready,
    Install,
    Empty,
    Image,
    NoDisk
);
mirror!(OrigamiDropKind, f::DropKind, CdImage, DiskImage, Other);

impl From<OrigamiPlatform> for f::Platform {
    fn from(p: OrigamiPlatform) -> Self {
        match p {
            OrigamiPlatform::Macos => Self::Macos,
            OrigamiPlatform::Windows => Self::Windows,
            OrigamiPlatform::Linux => Self::Linux,
            OrigamiPlatform::Android => Self::Android,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiStateLabel {
    pub word: String,
    pub tone: OrigamiTone,
}

#[uniffi::export]
pub fn origami_state_label(state: OrigamiShownState) -> OrigamiStateLabel {
    let l = f::state_label(state.into());
    OrigamiStateLabel {
        word: l.word.into(),
        tone: l.tone.into(),
    }
}

fn summary_in(m: OrigamiMachineSummary) -> f::MachineSummary {
    f::MachineSummary {
        key: m.key,
        name: m.name,
        product: m.product,
        product_label: m.product_label,
        cards: vec![],
        has_display: m.has_display,
        runs_irix: m.runs_irix,
        nodes: m.nodes,
        memory_per_node_mib: m.memory_per_node_mib,
        state: m.state.into(),
        problem: m.problem,
        needs_upgrade: m.needs_upgrade,
        upgrade_warning: m.upgrade_warning,
        system_disk: m.system_disk,
        start_problem: None,
        network_mode: None,
        capture_first: m.capture_first,
        own_pointer: m.own_pointer,
    }
}

/// Everything a library row shows: its state, the word and tone for it, the
/// second line and the tooltip. `installing` is whether its install guide runs.
#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiRow {
    pub state: OrigamiShownState,
    pub word: String,
    pub tone: OrigamiTone,
    pub line: OrigamiLibraryLine,
    pub description: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiLibraryLine {
    pub text: String,
    pub tone: OrigamiTone,
}

impl From<f::LibraryLine> for OrigamiLibraryLine {
    fn from(l: f::LibraryLine) -> Self {
        Self {
            text: l.text,
            tone: l.tone.into(),
        }
    }
}

#[uniffi::export]
pub fn origami_row(summary: OrigamiMachineSummary, installing: bool) -> OrigamiRow {
    let r = f::row(&summary_in(summary), installing);
    OrigamiRow {
        state: r.state.into(),
        word: r.label.word.into(),
        tone: r.label.tone.into(),
        line: r.line.into(),
        description: r.description,
    }
}

/// A row's tooltip from its parts, for an open machine whose state comes from its view.
#[uniffi::export]
pub fn origami_row_description_for(
    state: OrigamiShownState,
    name: String,
    model: String,
    os: Option<String>,
) -> String {
    f::row_description_for(state.into(), &name, &model, os.as_deref())
}

/// The second line for a row in `state`, such as No picture for a machine the
/// app has opened, which the summary alone cannot tell.
#[uniffi::export]
pub fn origami_library_line_for(state: OrigamiShownState, model: String) -> OrigamiLibraryLine {
    f::library_line_for(state.into(), &model).into()
}

/// What the Machine ID field says under it.
#[uniffi::export]
pub fn origami_machine_id_caption(next: u32) -> String {
    f::machine_id_caption(next)
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiCardAction {
    pub kind: OrigamiActionKind,
    pub label: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiCard {
    pub title: String,
    pub body: String,
    pub actions: Vec<OrigamiCardAction>,
    /// The error's detail, for Show details and Copy.
    pub details: Option<String>,
}

/// The card for a state, or for the error that kept the machine from starting.
/// `saving_disk` is the machine view's.
#[uniffi::export(default(saving_disk = false))]
pub fn origami_machine_card(
    state: OrigamiShownState,
    error: Option<OrigamiErrorInfo>,
    name: String,
    platform: OrigamiPlatform,
    saving_disk: bool,
) -> Option<OrigamiCard> {
    let error = error.map(|e| {
        let mut error = f::CoreError::new(e.kind.into(), e.message).with_fix(e.fix.into());
        error.detail = e.detail;
        error
    });
    let platform = platform.into();
    f::machine_card(state.into(), error.as_ref(), &name, platform, saving_disk).map(|c| {
        OrigamiCard {
            title: c.title,
            body: c.body,
            actions: c
                .actions
                .into_iter()
                .map(|a| OrigamiCardAction {
                    kind: a.kind.into(),
                    label: a.label,
                })
                .collect(),
            details: c.details,
        }
    })
}

#[cfg(target_os = "android")]
#[uniffi::export]
pub fn origami_summary_card(
    summary: OrigamiMachineSummary,
    platform: OrigamiPlatform,
) -> Option<OrigamiCard> {
    let state = summary_in(summary.clone()).shown(false);
    let mut card = origami_machine_card(state.into(), None, summary.name, platform, false)?;
    if state == f::ShownState::CantOpen {
        card.details = summary.problem;
    }
    Some(card)
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiStatusBar {
    pub picture: Option<String>,
    pub pointer: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiAlertButton {
    pub label: String,
    pub role: OrigamiButtonRole,
}

/// Buttons are in the order to show them.
#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiAlert {
    pub title: String,
    pub body: String,
    pub buttons: Vec<OrigamiAlertButton>,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum OrigamiAlertKind {
    QuitRunning {
        names: Vec<String>,
    },
    PowerOff {
        name: String,
    },
    Reset {
        name: String,
    },
    ForceQuit {
        name: String,
    },
    PowerOffFailed {
        names: Vec<String>,
    },
    ShutDownSlow {
        name: String,
    },
    CloseWindow {
        name: String,
    },
    Remove {
        name: String,
        disk_left: Vec<String>,
    },
    DetachDrive {
        name: String,
    },
    RemoveDownload {
        name: String,
    },
    StandIns {
        engine: String,
        parts: Vec<String>,
        moves: bool,
    },
    FoldDrives {
        engine: String,
        drives: Vec<String>,
        moves: bool,
    },
    QuitCopying {
        names: Vec<String>,
    },
    RemoveModule {
        title: String,
        processors: u32,
        cables: u32,
        remembers: bool,
    },
    LowMemory {
        name: String,
        needed: String,
        available: String,
    },
}

impl From<f::AlertKind> for OrigamiAlertKind {
    fn from(kind: f::AlertKind) -> Self {
        match kind {
            f::AlertKind::QuitRunning { names } => Self::QuitRunning { names },
            f::AlertKind::PowerOff { name } => Self::PowerOff { name },
            f::AlertKind::Reset { name } => Self::Reset { name },
            f::AlertKind::ForceQuit { name } => Self::ForceQuit { name },
            f::AlertKind::PowerOffFailed { names } => Self::PowerOffFailed { names },
            f::AlertKind::ShutDownSlow { name } => Self::ShutDownSlow { name },
            f::AlertKind::CloseWindow { name } => Self::CloseWindow { name },
            f::AlertKind::Remove { name, disk_left } => Self::Remove { name, disk_left },
            f::AlertKind::DetachDrive { name } => Self::DetachDrive { name },
            f::AlertKind::RemoveDownload { name } => Self::RemoveDownload { name },
            f::AlertKind::StandIns {
                engine,
                parts,
                moves,
            } => Self::StandIns {
                engine,
                parts,
                moves,
            },
            f::AlertKind::FoldDrives {
                engine,
                drives,
                moves,
            } => Self::FoldDrives {
                engine,
                drives,
                moves,
            },
            f::AlertKind::QuitCopying { names } => Self::QuitCopying { names },
            f::AlertKind::RemoveModule {
                title,
                processors,
                cables,
                remembers,
            } => Self::RemoveModule {
                title,
                processors,
                cables,
                remembers,
            },
            f::AlertKind::LowMemory {
                name,
                needed,
                available,
            } => Self::LowMemory {
                name,
                needed,
                available,
            },
        }
    }
}

#[uniffi::export]
pub fn origami_alert(kind: OrigamiAlertKind, platform: OrigamiPlatform) -> OrigamiAlert {
    use OrigamiAlertKind as K;
    let kind = match kind {
        K::QuitRunning { names } => f::AlertKind::QuitRunning { names },
        K::PowerOff { name } => f::AlertKind::PowerOff { name },
        K::Reset { name } => f::AlertKind::Reset { name },
        K::ForceQuit { name } => f::AlertKind::ForceQuit { name },
        K::PowerOffFailed { names } => f::AlertKind::PowerOffFailed { names },
        K::ShutDownSlow { name } => f::AlertKind::ShutDownSlow { name },
        K::CloseWindow { name } => f::AlertKind::CloseWindow { name },
        K::Remove { name, disk_left } => f::AlertKind::Remove { name, disk_left },
        K::DetachDrive { name } => f::AlertKind::DetachDrive { name },
        K::RemoveDownload { name } => f::AlertKind::RemoveDownload { name },
        K::StandIns {
            engine,
            parts,
            moves,
        } => f::AlertKind::StandIns {
            engine,
            parts,
            moves,
        },
        K::FoldDrives {
            engine,
            drives,
            moves,
        } => f::AlertKind::FoldDrives {
            engine,
            drives,
            moves,
        },
        K::QuitCopying { names } => f::AlertKind::QuitCopying { names },
        K::RemoveModule {
            title,
            processors,
            cables,
            remembers,
        } => f::AlertKind::RemoveModule {
            title,
            processors,
            cables,
            remembers,
        },
        K::LowMemory {
            name,
            needed,
            available,
        } => f::AlertKind::LowMemory {
            name,
            needed,
            available,
        },
    };
    let a = f::alert(&kind, platform.into());
    OrigamiAlert {
        title: a.title,
        body: a.body,
        buttons: a
            .buttons
            .into_iter()
            .map(|b| OrigamiAlertButton {
                label: b.label,
                role: b.role.into(),
            })
            .collect(),
    }
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum OrigamiToastKind {
    Upgraded { name: String },
    Removed { name: String },
    ScreenshotSaved,
    DiscEjected,
    PictureSize { name: String },
    ScreenReady,
    StoppedUnexpectedly { name: String },
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiToast {
    pub text: String,
    pub action: Option<String>,
}

#[uniffi::export]
pub fn origami_toast(kind: OrigamiToastKind, platform: OrigamiPlatform) -> OrigamiToast {
    let kind = match kind {
        OrigamiToastKind::Upgraded { name } => f::ToastKind::Upgraded { name },
        OrigamiToastKind::Removed { name } => f::ToastKind::Removed { name },
        OrigamiToastKind::ScreenshotSaved => f::ToastKind::ScreenshotSaved,
        OrigamiToastKind::DiscEjected => f::ToastKind::DiscEjected,
        OrigamiToastKind::PictureSize { name } => f::ToastKind::PictureSize { name },
        OrigamiToastKind::ScreenReady => f::ToastKind::ScreenReady,
        OrigamiToastKind::StoppedUnexpectedly { name } => {
            f::ToastKind::StoppedUnexpectedly { name }
        }
    };
    let t = f::toast(&kind, platform.into());
    OrigamiToast {
        text: t.text,
        action: t.action,
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiEmptyState {
    pub title: String,
    pub sentence: String,
    pub button: Option<String>,
}

#[uniffi::export]
pub fn origami_empty_state(kind: OrigamiEmptyKind) -> OrigamiEmptyState {
    let e = f::empty_state(kind.into());
    OrigamiEmptyState {
        title: e.title.into(),
        sentence: e.sentence.into(),
        button: e.button.map(Into::into),
    }
}

/// `Finder`, `Explorer` or `Files`.
#[uniffi::export]
pub fn origami_file_manager(platform: OrigamiPlatform) -> String {
    f::file_manager(platform.into()).into()
}

/// `Show in Finder`, `Show in Explorer` or `Show in Files`.
#[uniffi::export]
pub fn origami_show_in_label(platform: OrigamiPlatform) -> String {
    f::show_in_label(platform.into())
}

/// Why a machine keeps the person's own pointer.
#[uniffi::export]
pub fn origami_own_pointer_note(platform: OrigamiPlatform) -> String {
    f::own_pointer_note(platform.into()).into()
}

/// The hint over the picture while the mouse is captured, with the platform's release keys.
#[uniffi::export]
pub fn origami_capture_hint(platform: OrigamiPlatform) -> String {
    f::capture_hint(platform.into())
}

/// The line shown while a machine powers off or is force quit.
#[uniffi::export]
pub fn origami_power_off_progress(name: String, force: bool) -> String {
    f::power_off_progress(&name, force)
}

/// `Trash` or `Recycle Bin`.
#[uniffi::export]
pub fn origami_trash_name(platform: OrigamiPlatform) -> String {
    f::trash_name(platform.into()).into()
}

/// A command's tooltip, ending with its shortcut on `platform`; none for an unknown id.
#[uniffi::export]
pub fn origami_command_tooltip(id: String, platform: OrigamiPlatform) -> Option<String> {
    let platform = platform.into();
    f::commands_for(platform)
        .into_iter()
        .find(|c| c.id == id)
        .map(|c| c.tooltip(platform))
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiShortcutItem {
    pub label: String,
    pub keys: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiShortcutGroup {
    pub title: String,
    pub items: Vec<OrigamiShortcutItem>,
}

/// The keyboard shortcuts window: the release keys first.
#[uniffi::export]
pub fn origami_shortcut_groups(platform: OrigamiPlatform) -> Vec<OrigamiShortcutGroup> {
    f::shortcut_groups(platform.into())
        .into_iter()
        .map(|g| OrigamiShortcutGroup {
            title: g.title,
            items: g
                .items
                .into_iter()
                .map(|i| OrigamiShortcutItem {
                    label: i.label,
                    keys: i.keys,
                })
                .collect(),
        })
        .collect()
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiDiskOption {
    pub choice: OrigamiDiskChoice,
    pub title: String,
    pub caption: String,
}

#[uniffi::export]
pub fn origami_new_machine_network_notice(
    platform: OrigamiPlatform,
    product: String,
) -> Option<String> {
    f::new_machine_network_notice(platform.into(), &product).map(str::to_owned)
}

/// The New machine disk choices in listing order; the first is the default.
#[uniffi::export]
pub fn origami_disk_options(ready_available: bool) -> Vec<OrigamiDiskOption> {
    origami_disk_options_for(ready_available, true)
}

/// The New machine disk choices for an IRIX or non-IRIX machine, in listing order.
#[uniffi::export]
pub fn origami_disk_options_for(ready_available: bool, runs_irix: bool) -> Vec<OrigamiDiskOption> {
    disk_options_to_ffi(f::disk_options_for(ready_available, runs_irix))
}

#[uniffi::export]
pub fn origami_is_managed_altix(product: String) -> bool {
    f::is_managed_altix(&product)
}

#[uniffi::export]
pub fn origami_disk_options_for_machine(
    ready_available: bool,
    product: String,
    runs_irix: bool,
    platform: OrigamiPlatform,
) -> Vec<OrigamiDiskOption> {
    disk_options_to_ffi(f::disk_options_for_machine(
        ready_available,
        &product,
        runs_irix,
        platform.into(),
    ))
}

fn disk_options_to_ffi(options: Vec<f::DiskOption>) -> Vec<OrigamiDiskOption> {
    options
        .into_iter()
        .map(|o| OrigamiDiskOption {
            choice: o.choice.into(),
            title: o.title,
            caption: o.caption,
        })
        .collect()
}

#[uniffi::export]
pub fn origami_classify_drop(path: String) -> OrigamiDropKind {
    f::classify_drop(std::path::Path::new(&path)).into()
}

/// What dropping that kind of file does, as a caption; none for `Other`.
#[uniffi::export]
pub fn origami_drop_caption(kind: OrigamiDropKind) -> Option<String> {
    f::drop_caption(kind.into()).map(Into::into)
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiDriveRow {
    /// The drive's name in the machine file, for `DetachDrive`.
    pub name: String,
    pub title: String,
    pub caption: String,
    /// A CD drive that Eject is offered for.
    pub can_eject: bool,
}

/// `Screen` or `Console`, after "Startup messages on".
#[uniffi::export]
pub fn origami_startup_value(console: crate::control::OrigamiBootConsole) -> String {
    f::startup_value(match console {
        OrigamiBootConsole::Serial => f::BootConsole::Serial,
        OrigamiBootConsole::Screen => f::BootConsole::Screen,
    })
    .into()
}

/// The footer while the install files are served, from `OrigamiInstallPlan::summary`.
#[uniffi::export]
pub fn origami_install_footer(plan: OrigamiInstallPlan) -> String {
    f::install_footer(&plan.summary)
}

/// The line under a guide step that waits for `prompt`.
#[uniffi::export]
pub fn origami_waiting_for(prompt: String) -> String {
    f::waiting_for(&prompt)
}

/// The guide's header, such as `Install IRIX, step 3 of 22`.
#[uniffi::export]
pub fn origami_guide_header(step: u32, total: u32) -> String {
    f::guide_header(step as usize, total as usize)
}

mirror!(OrigamiStepState, f::StepState, Done, Current, Later);

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiStepTitle {
    pub step: crate::OrigamiInstallStep,
    pub title: String,
    /// From 1, counting only the steps this machine has.
    pub number: u32,
    pub state: OrigamiStepState,
}

#[uniffi::export]
impl OrigamiInstallFlow {
    /// Why Continue is off on this step, or none when it is on.
    pub fn continue_reason(&self, machine_up: bool) -> Option<String> {
        self.0
            .lock()
            .unwrap()
            .continue_reason(machine_up)
            .map(Into::into)
    }

    /// What the Check step says while it runs or after it passes.
    pub fn check_status(&self) -> Option<String> {
        self.0.lock().unwrap().check_status().map(Into::into)
    }

    /// The numbered step list, with the current page marked.
    pub fn step_titles(&self) -> Vec<OrigamiStepTitle> {
        f::step_titles(&self.0.lock().unwrap())
            .into_iter()
            .map(|t| OrigamiStepTitle {
                step: t.step.into(),
                title: t.title.into(),
                number: t.number,
                state: t.state.into(),
            })
            .collect()
    }
}

/// What the dialog that asks for a machine's new name shows.
#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiNameDialog {
    pub title: String,
    pub confirm: String,
    /// What the name field starts with.
    pub name: String,
    pub note: Option<String>,
}

impl From<f::NameDialog> for OrigamiNameDialog {
    fn from(d: f::NameDialog) -> Self {
        Self {
            title: d.title,
            confirm: d.confirm,
            name: d.name,
            note: d.note,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiRemoved {
    /// The library entry that was moved: what a toast names.
    pub name: String,
    /// Disk images the machine used in place, outside its folder.
    pub disk_left: Vec<String>,
}

#[uniffi::export]
impl OrigamiCore {
    /// The OS and release on a disk image, or none when it is not recognised.
    /// Off the UI thread.
    pub fn disk_os(&self, path: String) -> Result<Option<String>, CoreError> {
        Ok(self.core.disk_os(std::path::Path::new(&path))?)
    }

    /// The size the guest sees for a disk image: the virtual size of a qcow2 or CHD.
    pub fn disk_size(&self, path: String) -> Result<u64, CoreError> {
        Ok(self.core.disk_size(std::path::Path::new(&path))?)
    }

    /// Upgrade with firmware files the person chose, instead of a download.
    /// May take a while: off the UI thread.
    pub fn upgrade_machine_with(
        &self,
        key: String,
        prom: Option<String>,
        io_prom: Option<String>,
    ) -> Result<Vec<OrigamiReportLine>, CoreError> {
        let report = self.core.upgrade_machine_with(
            &key,
            prom.as_deref().map(std::path::Path::new),
            io_prom.as_deref().map(std::path::Path::new),
        )?;
        Ok(crate::control::report_lines(report))
    }

    /// The Rename dialog for a stopped machine. `Busy` while it runs.
    pub fn rename_dialog(&self, key: String) -> Result<OrigamiNameDialog, CoreError> {
        Ok(self.core.rename_dialog(&key)?.into())
    }

    /// The Clone dialog for a stopped machine. `Busy` while it runs.
    pub fn clone_dialog(&self, key: String) -> Result<OrigamiNameDialog, CoreError> {
        Ok(self.core.clone_dialog(&key)?.into())
    }

    /// Why `name` cannot be the machine's new name, as typed.
    pub fn rename_problem(&self, key: String, name: String) -> Option<String> {
        self.core.rename_problem(&key, &name)
    }

    /// Whether the rename dialog's button goes ahead with `name`, as typed.
    pub fn can_rename(&self, key: String, name: String) -> bool {
        self.core.can_rename(&key, &name)
    }

    /// Why `name` cannot be the name of a clone, as typed.
    pub fn clone_problem(&self, name: String) -> Option<String> {
        self.core.clone_problem(&name)
    }

    /// Rename a stopped machine; its new key.
    pub fn rename_machine(&self, key: String, name: String) -> Result<String, CoreError> {
        Ok(self.core.rename_machine(&key, &name)?)
    }

    /// Clone a stopped machine. Cancellable; the finished operation's
    /// `result_machine` is the clone's key.
    pub fn clone_machine(
        &self,
        key: String,
        name: String,
    ) -> Result<std::sync::Arc<OrigamiOperation>, CoreError> {
        Ok(std::sync::Arc::new(OrigamiOperation(
            self.core.clone_machine(&key, &name)?,
        )))
    }

    /// What `remove_machine` would move and leave, for the alert that asks
    /// first. Changes nothing.
    pub fn remove_plan(&self, key: String) -> Result<OrigamiRemoved, CoreError> {
        let r = self.core.remove_plan(&key)?;
        Ok(OrigamiRemoved {
            name: r.name,
            disk_left: r.disk_left,
        })
    }

    /// Move a stopped machine's folder to the trash. `Busy` while it runs.
    pub fn remove_machine(&self, key: String) -> Result<OrigamiRemoved, CoreError> {
        let r = self.core.remove_machine(&key)?;
        Ok(OrigamiRemoved {
            name: r.name,
            disk_left: r.disk_left,
        })
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrigamiStage {
    pub surface: OrigamiSurface,
    pub has_screen: bool,
    pub screen_ready: bool,
    pub toggle: String,
    pub tooltip: String,
}

#[uniffi::export]
pub fn origami_console_panel_title(shown: bool, platform: OrigamiPlatform) -> String {
    f::console_panel_title(shown, platform.into()).into()
}

#[uniffi::export]
impl OrigamiMachine {
    pub fn stage(&self, platform: OrigamiPlatform) -> OrigamiStage {
        let t = self.0.stage(platform.into());
        OrigamiStage {
            surface: t.surface.into(),
            has_screen: t.has_screen,
            screen_ready: t.screen_ready,
            toggle: t.toggle.into(),
            tooltip: t.tooltip,
        }
    }

    pub fn show_surface(&self, surface: OrigamiSurface) {
        self.0.show_surface(surface.into());
    }

    pub fn set_console_use(
        &self,
        focused: bool,
        selected: bool,
        scrolled_back: bool,
        waiting: bool,
    ) {
        self.0.set_console_use(f::ConsoleUse {
            focused,
            selected,
            scrolled_back,
            waiting,
        });
    }

    pub fn console_keyed(&self) {
        self.0.console_keyed();
    }

    pub fn screen_ready_shown(&self) {
        self.0.screen_ready_shown();
    }

    /// What the machine shows as its state; `installing` is whether its install guide runs.
    pub fn shown_state(&self, installing: bool) -> OrigamiShownState {
        self.0.view().shown(installing).into()
    }

    /// The bar under the picture, or none unless the machine runs.
    pub fn status_bar(
        &self,
        follows: bool,
        captured: bool,
        platform: OrigamiPlatform,
    ) -> Option<OrigamiStatusBar> {
        f::status_bar(&self.0.view(), follows, captured, platform.into()).map(|b| {
            OrigamiStatusBar {
                picture: b.picture,
                pointer: b.pointer,
            }
        })
    }

    /// How many leading steps of the install guide the console shows done.
    /// Ask again on each console event while the guide shows.
    pub fn guide_seen(&self, steps: Vec<OrigamiGuideStep>) -> u32 {
        let steps: Vec<_> = steps
            .into_iter()
            .map(|s| f::GuideStep {
                send: s.send,
                title: s.title,
                watch: s.watch,
                typed: vec![],
                note: None,
                confirm: s.confirm,
            })
            .collect();
        self.0.guide_seen(&steps) as u32
    }

    /// The OS on the disk in `drive`, or none when it is not recognised.
    pub fn drive_os(&self, drive: String) -> Result<Option<String>, CoreError> {
        Ok(self.0.drive_os(&drive)?)
    }

    /// The Drives list: a title and caption for each drive.
    pub fn drive_rows(&self) -> Result<Vec<OrigamiDriveRow>, CoreError> {
        Ok(self
            .0
            .drive_rows()?
            .into_iter()
            .map(|r| OrigamiDriveRow {
                name: r.name,
                title: r.title,
                caption: r.caption,
                can_eject: r.can_eject,
            })
            .collect())
    }

    /// The stopped machine's CD drive is empty, so its Eject command is off. Cheap
    /// enough for a menu.
    pub fn has_empty_cd(&self) -> bool {
        self.0.has_empty_cd()
    }
}

#[uniffi::export]
impl OrigamiOperation {
    /// Why a finished operation failed, with what a person can do about it.
    pub fn failure(&self) -> Option<OrigamiErrorInfo> {
        match self.0.state() {
            f::OperationState::Failed(e) => Some(e.into()),
            _ => None,
        }
    }
}
