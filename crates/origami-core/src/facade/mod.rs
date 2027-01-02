//! The facade front ends call: [`Core`], the machine library, [`Machine`]
//! handles, [`Operation`]s, [`Event`]s and the [`Command`] table.
//!
//! Threading: every method may be called from any thread. Fast calls
//! (`view`, `heads`, `take_frame`, input, console) are safe on a UI thread.
//! Long calls (`start`, `stop`, `create_machine`) return an [`Operation`].
//! The observer is called on a thread the core owns, with no lock held.

mod alerts;
mod android_machines;
mod android_reservations;
mod child;
mod commands;
mod console;
mod core;
mod cpu;
mod diagnostics;
mod disks;
mod error;
mod event;
mod flow;
mod host_profile;
mod install;
mod key_text;
mod labels;
mod lease;
mod machine;
mod modules;
pub(crate) mod network;
mod new_machine;
mod operation;
mod osview;
mod quit;
mod ready;
mod rename;
mod saved_sign_in;
mod serve_events;
mod settings;
mod shown;
mod surface;
mod ui_text;
mod versions;
mod workspace;

pub use alerts::{
    alert, empty_state, toast, trash_name, Alert, AlertButton, AlertKind, ButtonRole, EmptyKind,
    EmptyState, Toast, ToastKind,
};
pub use android_machines::{
    requires_local_prom, AndroidHostMemory, AndroidMemoryAdmission, HostMemory, MemoryCheck,
};
pub use commands::{
    commands_for, display_keys, shortcut_groups, Command, EnabledWhen, Platform, Shortcut,
    ShortcutGroup, ShortcutItem,
};
#[cfg(feature = "selftest")]
pub use core::selftest_trashed;
pub use core::{
    is_managed_altix, Config, Core, CreateRequest, EngineSummary, FirmwareSource, MachineSummary,
    MemoryChoice, OfferingSummary, Removed, SystemDisk,
};
pub(crate) use core::{name_problem, CreationStage, STAGE_MARKER};
pub use cpu::{CpuLoadReport, CpuLoadSource};
pub use diagnostics::{CpuUse, MachineFacts, Redactor};
pub use disks::{
    classify_drop, disk_labels, disk_options, disk_options_for, disk_options_for_machine,
    drop_caption, image_verdict, size_label, windows_question, windows_question_at, DiskChoice,
    DiskImageCheck, DiskLabels, DiskOption, DropKind, ImageVerdict, WindowsOnDisk, WindowsQuestion,
};
pub use error::{CoreError, CoreResult, ErrorFix, ErrorKind};
pub use event::{Event, EventKind, Observer};
pub use flow::{
    step_titles, texts, ApplyState, CheckState, CloseAction, CloseQuestion, DiskState, InstallDisk,
    InstallFlow, InstallStep, StepState, StepTitle,
};
pub use host_profile::{HostLayout, HostProfile, InstalledLayout};
pub use install::{
    default_install_releases, guide_header, install_footer, install_media_folder, install_releases,
    seen_steps, waiting_for, GuideStep, InstallAddonChoice, InstallGuide, InstallMethod,
    InstallPlan, InstallProfile, InstallRelease, InstallSetup, InstallSetupAddon, MediaFolder,
    StepNote, Typed,
};
pub use key_text::typed_text_problem;
pub(crate) use labels::aligned;
pub use labels::{
    diagnostics_groups, diagnostics_report, diagnostics_text, engine_name, memory_label,
    pointer_status, shipped_text, summary_cards, DiagnosticsFold, DiagnosticsGroup, SummaryCard,
};
pub use lease::{connect as connect_install_console, Cancel, InstallStart, Starter};
pub(crate) use machine::classify_exit;
pub use machine::{
    BootConsole, CdChange, CdProblem, CdProblemKind, ConsoleChunk, ConsoleView, ExitReason,
    FrameHook, HeadView, HookId, Interruption, Machine, MachineNetworkChoice, MachineState,
    MachineView, Monitor, StartProblem, StartProblemKind, StopKind,
};
pub use modules::{CableRow, ModuleAction, ModuleEntry, ModuleKind, ModulePane, ModuleRow};
pub use network::{
    bridged_setup, bridged_setup_for, host_network_modes, host_network_modes_for,
    network_modes_for, BridgedSetup, IdentityField, IdentityPreview, NetworkChoice, NetworkSetting,
};
pub use new_machine::{
    host_problem, model_choice, CpuChoice, DiskChoiceState, FormField, FormProblem,
    FormProblemKind, Listed, ModelChoice, ModelWanted, NewMachineCheck, NewMachineForm,
};
pub use operation::{InstallFailure, Operation, OperationState};
pub use osview::{Osview, OsviewBar, OsviewKey, OsviewSegment, CAPTION as OSVIEW_CAPTION};
pub use quit::{QuitMachine, QuitStep};
pub use ready::{CachedDisk, NewMachineMedia, ReadyDisk, ReadyOffering, ReadyRefresh};
pub use rename::NameDialog;
pub(crate) use settings::drive_title;
pub use settings::{
    check_share_name, startup_value, suggest_share_name, ConsolePortSetting, DriveRow,
    DriveSetting, EngineRow, MachineSettings, Named, PipeSetting, ShareSetting, SharesPolicy,
};
pub use shown::{
    file_manager, in_own_window, library_line, library_line_for, machine_card, monitors,
    no_drawing_card, one_way_upgrade_warning, row, row_description, row_description_for,
    row_in_own_window, show_in_label, showing, state_label, status_bar, ActionKind, Card,
    CardAction, LibraryLine, OwnWindowPage, Row, ShownState, StateLabel, StatusBar, Tone,
};
pub use surface::{
    console_in_new_window, console_panel_title, show_console, show_screen, ConsoleUse, StageTiming,
    StageView, Surface,
};
pub use ui_text::{
    android_closed_origami, battery_low, capture_hint, close_other_apps, device_is_hot, every_text,
    exported, free_left, function_key, key_locked, key_on, machine_id_caption, machine_ready,
    machines_running, mib, model_with_memory, new_machine_network_notice, no_machine_matches,
    not_enough_memory, own_pointer_note, paused_to_cool, port_forward_summary, power_off_progress,
    saving_notice, screen_name, screen_stopped, screenshot_file_name, stopped_by_android,
    title_and_value, title_with_colon, version_line, AlertText, AndroidError, DiagnosticsLabel,
    GuestLabel, KeyName, LibraryLabel, SettingsLabel, TransferLabel, UiString,
};
pub use versions::{
    app_version, component_lines, components, details_with_versions, instigator_version,
    version_text, Component,
};
pub use workspace::{OpenedWindow, Restored, Shown, WindowId, Workspace, WorkspaceRow};

pub use origami_machine::vocabulary::Shipped;

pub use origami_engine::{
    Control, CpuLoad, CursorInfo, Frame, FrameStats, FrameUpdate, InputEvent, Key, PointerButton,
    RunProblem,
};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod android_creation_tests;

#[cfg(test)]
mod words_guard;
