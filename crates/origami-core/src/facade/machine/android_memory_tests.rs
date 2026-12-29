use super::super::android_machines::AndroidHostMemory;
use super::super::{
    AndroidError, Config, Core, CreateRequest, ErrorKind, HostProfile, OperationState,
};
#[cfg(any(target_os = "linux", target_os = "android"))]
use crate::Change;
use origami_engine::fake::FakeEngine;
use origami_engine::{
    Description, Engine, EngineInfo, LaunchPlan, Report, Result, Session, Wake, Wiring,
};
use origami_machine::describe::Problem;
use origami_machine::dir::MachineDir;
use origami_machine::model::Machine as MachineModel;
use origami_machine::stores::FirmwareSet;
use origami_machine::Build;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

// Creation fsyncs the disk copy, which can take seconds on a busy runner.
const WAIT: Duration = Duration::from_secs(60);

struct QemuTestEngine {
    fake: FakeEngine,
    machines: Arc<Description>,
    embedded_prom: tempfile::TempDir,
    engine_id: &'static str,
    plan_gate:
        std::sync::Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
}

impl QemuTestEngine {
    fn new() -> Self {
        Self::with_engine("qemu", "octane2")
    }

    fn iris() -> Self {
        Self::with_engine("iris", "indy")
    }

    fn with_engine(engine_id: &'static str, product: &str) -> Self {
        let fake = FakeEngine::new();
        let embedded_prom = tempfile::tempdir().unwrap();
        let embedded_prom_file = embedded_prom.path().join("prom.bin");
        std::fs::write(&embedded_prom_file, [0u8; 16]).unwrap();
        let mut machines = (*fake.describe().unwrap()).clone();
        let base = machines.builds[0].clone();
        let machine = machines.machine("fake").unwrap().clone();
        let mut products = vec![product];
        if engine_id == "qemu" {
            products.extend(["octane", "o2"]);
        }
        machines.engine = engine_id.into();
        let named = |product: &&str| {
            let mut machine = machine.clone();
            machine.name = (*product).into();
            machine
        };
        machines.machines = products.iter().map(named).collect();
        let build = |product: &str| {
            let mut build = base.clone();
            build.product = product.into();
            build.id.product = product.into();
            build.memory.default = 64;
            build.memory.accepted = vec![64, 128];
            let fake_data = build.engine.remove("fake").unwrap();
            build.engine = [(engine_id.into(), fake_data)].into();
            if product == "visws320" {
                build.scsi_buses[0].targets = vec![0, 1];
                let mut flash = build.stores[1].clone();
                flash.name = "boot-prom".into();
                flash.size = 512 * 1024;
                build.stores.push(flash);
            }
            build
        };
        machines.builds = products.into_iter().map(build).collect();
        Self {
            fake,
            machines: Arc::new(machines),
            embedded_prom,
            engine_id,
            plan_gate: std::sync::Mutex::new(None),
        }
    }

    fn as_fake_model(model: &MachineModel) -> MachineModel {
        let mut model = model.clone();
        model.engine.id = "fake".into();
        model.product = "fake".into();
        for drive in &mut model.drives {
            drive.target = drive.target.max(1);
        }
        model
    }
}

impl Engine for QemuTestEngine {
    fn info(&self) -> EngineInfo {
        let mut info = self.fake.info();
        info.id = self.engine_id.into();
        info.capabilities.host_dns = self.engine_id == "iris";
        for drives in &mut info.capabilities.disk_formats {
            drives.formats.push(origami_engine::DiskFormat::Chd);
        }
        info
    }

    fn describe(&self) -> Result<Arc<Description>> {
        Ok(self.machines.clone())
    }

    fn rebind_imported_overlay(&self, _: &Path, _: &Path, _: &Path) -> Result<()> {
        Ok(())
    }

    fn private_launch_problem(&self, build: &Build) -> Option<String> {
        matches!(
            (self.engine_id, build.product.as_str()),
            ("qemu", "o2") | ("iris", "octane2")
        )
        .then(|| "The test runner has no private console for this configuration".into())
    }

    fn problems(&self, _model: &MachineModel, build: &Build) -> Vec<Problem> {
        self.private_launch_problem(build)
            .map(|why| Problem::new("product", "system", why))
            .into_iter()
            .collect()
    }

    fn firmware(
        &self,
        offering: &Build,
        boot_prom: Option<&Path>,
        io_prom: Option<&Path>,
    ) -> Result<FirmwareSet> {
        let embedded = self.embedded_prom.path().join("prom.bin");
        let boot_prom = if self.engine_id == "iris" {
            boot_prom
        } else {
            boot_prom.or(Some(embedded.as_path()))
        };
        self.fake.firmware(offering, boot_prom, io_prom)
    }

    fn validate(&self, model: &MachineModel, dir: &MachineDir) -> Report {
        self.fake.validate(&Self::as_fake_model(model), dir)
    }

    fn guest_writes(&self, dir: &MachineDir, drive: &origami_machine::Drive) -> Vec<PathBuf> {
        dir.guest_writes(&format!("{}-overlays", self.engine_id), &[], drive)
    }

    fn prepare_stores(&self, offering: &Build, proms: &FirmwareSet, state: &Path) -> Result<()> {
        self.fake.prepare_stores(offering, proms, state)
    }

    fn create_disk(&self, stem: &Path, size_mib: u64) -> Result<PathBuf> {
        self.fake.create_disk(stem, size_mib)
    }

    fn plan(&self, model: &MachineModel, dir: &MachineDir, wiring: &Wiring) -> Result<LaunchPlan> {
        let gate = self.plan_gate.lock().unwrap().take();
        if let Some((entered, release)) = gate {
            entered.send(()).unwrap();
            release.recv().unwrap();
        }
        self.fake.plan(&Self::as_fake_model(model), dir, wiring)
    }

    fn launch(&self, plan: LaunchPlan, wake: Wake) -> Result<Arc<dyn Session>> {
        self.fake.launch(plan, wake)
    }
}

fn android_config(root: &Path) -> Config {
    let mut config = Config::new(root);
    config.profile = HostProfile::android();
    config
}

fn host_memory() -> AndroidHostMemory {
    AndroidHostMemory {
        total_bytes: 800 * 1024 * 1024,
        available_bytes: 800 * 1024 * 1024,
        low_memory: false,
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn shared_qemu_machine(root: &Path) -> (Core, Core, String) {
    let first = Core::new(
        android_config(root),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    let second = Core::new(
        android_config(root),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    first.set_android_memory_info(host_memory());
    let prom = root.join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let created = first
        .create_machine(CreateRequest {
            name: "shared".into(),
            offering: "octane2.1".into(),
            engine: Some("qemu".into()),
            boot_prom: Some(prom),
            memory_per_node_mib: Some(64),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.wait(Some(WAIT)), OperationState::Succeeded);
    (first, second, created.result_machine().unwrap())
}

#[test]
fn android_allows_a_three_cpu_configuration_the_engine_accepts() {
    let root = tempfile::tempdir().unwrap();
    let mut engine = QemuTestEngine::new();
    let builds = &mut Arc::make_mut(&mut engine.machines).builds;
    let mut build = builds[0].clone();
    build.cpus = 3;
    build.cpus_per_node = vec![3];
    build.id.population = build.cpus_per_node.clone();
    builds.push(build.clone());
    let core = Core::new(android_config(root.path()), vec![Arc::new(engine)], None).unwrap();
    core.set_android_memory_info(host_memory());

    let catalogue = core.catalogue().unwrap();
    let option = catalogue
        .iter()
        .find(|option| option.id == build.id.to_string())
        .unwrap();
    assert!(option.memory_choices.iter().any(|c| c.allowed));

    let imported = root.path().join("imported");
    std::fs::create_dir(&imported).unwrap();
    let mut model = MachineModel::from_build(&build, None, None, vec![], Default::default());
    model.network.mode = "none".into();
    origami_machine::write_machine(&imported, &model.to_file()).unwrap();
    let machine = core.open_machine("imported").unwrap();
    assert!(machine.android_memory_admission().allowed);
    let persisted = origami_machine::read_machine(&imported).unwrap();
    assert_eq!(persisted.machine.nodes, build.cpus_per_node);
}

#[test]
fn core_create_rejects_an_engine_problem_on_a_listed_configuration() {
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());

    let result = core.create_machine(CreateRequest {
        name: "unsupported".into(),
        offering: "o2.1".into(),
        engine: Some("qemu".into()),
        memory_per_node_mib: Some(64),
        ..Default::default()
    });

    match result {
        Err(error) => assert_eq!(error.kind, ErrorKind::Unsupported),
        Ok(_) => panic!("Core created a configuration the runner refuses"),
    }
    assert!(!root.path().join("unsupported").exists());
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn android_atomic_qemu_disk_copy_can_resolve_firmware_without_a_local_prom() {
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());
    let disk = root.path().join("system.raw");
    std::fs::write(&disk, [0u8; 512]).unwrap();

    let operation = core
        .create_machine(CreateRequest {
            name: "qemu-no-local-prom".into(),
            offering: "octane2.1".into(),
            engine: Some("qemu".into()),
            system_disk: Some(super::super::SystemDisk::Image {
                file: disk,
                copy: true,
                overlay: false,
            }),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(operation.wait(Some(WAIT)), OperationState::Succeeded);
    assert_eq!(
        core.open_machine(&operation.result_machine().unwrap())
            .unwrap()
            .settings()
            .unwrap()
            .drives
            .len(),
        1
    );
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn only_a_user_mode_machine_of_an_engine_that_asks_for_dns_needs_the_host_to_answer_it() {
    let wants_dns = |engine: QemuTestEngine, id: &str, mode| {
        let root = tempfile::tempdir().unwrap();
        let core = Core::new(android_config(root.path()), vec![Arc::new(engine)], None).unwrap();
        core.set_android_memory_info(host_memory());
        let prom = root.path().join("prom.bin");
        std::fs::write(&prom, [0u8; 16]).unwrap();
        let created = core
            .create_machine(CreateRequest {
                name: "dns".into(),
                offering: id.into(),
                boot_prom: Some(prom),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(created.wait(Some(WAIT)), OperationState::Succeeded);
        let machine = core
            .open_machine(&created.result_machine().unwrap())
            .unwrap();
        machine.set_network(mode, "", None, None).unwrap();
        machine.settings().unwrap().network.host_dns
    };
    use crate::NetworkMode as N;
    assert!(wants_dns(QemuTestEngine::iris(), "indy.1", N::User));
    assert!(!wants_dns(QemuTestEngine::iris(), "indy.1", N::Private));
    assert!(!wants_dns(QemuTestEngine::iris(), "indy.1", N::None));
    assert!(!wants_dns(QemuTestEngine::new(), "octane2.1", N::User));
}

#[test]
fn android_firmware_only_iris_failure_cleans_its_atomic_stage() {
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::iris())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());
    let operation = core
        .create_machine(CreateRequest {
            name: "iris-needs-prom".into(),
            offering: "indy.1".into(),
            engine: Some("iris".into()),
            system_disk: None,
            ..Default::default()
        })
        .unwrap();

    match operation.wait(Some(WAIT)) {
        OperationState::Failed(error) => {
            assert!(error.message.to_ascii_lowercase().contains("prom"));
        }
        other => panic!("firmware-only Iris create without its PROM should fail: {other:?}"),
    }
    assert!(!root.path().join("iris-needs-prom").exists());
    assert!(root
        .path()
        .read_dir()
        .unwrap()
        .filter_map(|entry| entry.ok())
        .all(|entry| !entry
            .file_name()
            .to_string_lossy()
            .starts_with(".origami-create-")));
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn android_atomic_image_copy_can_use_engine_resolved_qemu_firmware() {
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());
    let disk = root.path().join("system.raw");
    std::fs::write(&disk, [0u8; 512]).unwrap();

    let operation = core
        .create_machine(CreateRequest {
            name: "qemu-no-local-prom".into(),
            offering: "octane2.1".into(),
            engine: Some("qemu".into()),
            system_disk: Some(super::super::SystemDisk::Image {
                file: disk,
                copy: true,
                overlay: false,
            }),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(operation.wait(Some(WAIT)), OperationState::Succeeded);
    let machine = core
        .open_machine(&operation.result_machine().unwrap())
        .unwrap();
    assert_eq!(machine.settings().unwrap().drives.len(), 1);
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn an_open_core_checks_start_memory_after_another_core_edits_machine_toml() {
    let root = tempfile::tempdir().unwrap();
    let (first, second, key) = shared_qemu_machine(root.path());
    let stale = first.open_machine(&key).unwrap();
    let editing = second.open_machine(&key).unwrap();
    assert!(stale.android_memory_admission().allowed);

    editing.apply_change(&Change::SetMemory(128)).unwrap();
    assert_eq!(stale.inner.model.lock().unwrap().memory.per_node_mib, 64);
    assert!(!stale.android_memory_admission().allowed);
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn start_refuses_a_machine_whose_on_disk_memory_changed_after_open() {
    let root = tempfile::tempdir().unwrap();
    let (first, second, key) = shared_qemu_machine(root.path());
    let stale = first.open_machine(&key).unwrap();
    let editing = second.open_machine(&key).unwrap();
    editing.apply_change(&Change::SetMemory(128)).unwrap();

    let operation = stale.start().unwrap();
    match operation.wait(Some(WAIT)) {
        OperationState::Failed(error) => {
            assert!(
                error.message.contains("enough free memory"),
                "{}",
                error.message
            );
        }
        other => panic!("stale Core start was not refused: {other:?}"),
    }
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn android_does_not_offer_an_engine_it_would_not_start_the_machine_on() {
    let root = tempfile::tempdir().unwrap();
    let (_, _, key) = shared_qemu_machine(root.path());
    let iris = QemuTestEngine::with_engine("iris", "octane2");
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new()), Arc::new(iris)],
        None,
    )
    .unwrap();
    let rows = core.open_machine(&key).unwrap().engine_rows().unwrap();
    let unsupported = "The test runner has no private console for this configuration";
    let refused = |row: &super::super::EngineRow| row.notes.iter().any(|note| note == unsupported);
    assert_eq!(rows.iter().map(refused).collect::<Vec<_>>(), [false, true]);
}

/// Android starts an Octane2 on QEMU only, and the changes iris kept come along.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn android_offers_to_copy_the_disk_of_an_imported_octane2_of_iris() {
    let root = tempfile::tempdir().unwrap();
    let (_, _, key) = shared_qemu_machine(root.path());
    let source = Path::new(&key);
    let base = source.join("drives/disk.chd");
    std::fs::create_dir_all(source.join("drives")).unwrap();
    let chd =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../origami-qemu/tests/fixtures/synthetic.chd");
    std::fs::copy(chd, &base).unwrap();
    let mut file = origami_machine::read_machine(source).unwrap();
    file.switch_engine("iris", &[]);
    let drive = serde_json::json!({
        "name": "system", "type": "disk", "image": "drives/disk.chd",
        "bus": 0, "target": 1, "overlay": true,
    });
    file.drive.push(serde_json::from_value(drive).unwrap());
    origami_machine::write_machine(source, &file).unwrap();
    let slot = origami_machine::sha256_hex(b"0:1");
    let writes = source.join("state/iris-overlays").join(slot);
    std::fs::create_dir_all(&writes).unwrap();
    let identity = origami_machine::protected_media::BaseIdentity::read(&base).unwrap();
    let identity = serde_json::to_vec(&identity).unwrap();
    std::fs::write(writes.join("base.json"), identity).unwrap();
    std::fs::write(writes.join("diff.chd"), b"guest writes").unwrap();
    std::fs::write(writes.join("ready"), b"1\n").unwrap();

    let open = |library: &Path| {
        let iris = QemuTestEngine::with_engine("iris", "octane2");
        let engines: Vec<Arc<dyn Engine>> = vec![Arc::new(QemuTestEngine::new()), Arc::new(iris)];
        Core::new(android_config(library), engines, None).unwrap()
    };
    // An export needs a private folder outside the library.
    let away = tempfile::tempdir().unwrap();
    let private = std::os::unix::fs::PermissionsExt::from_mode(0o700);
    std::fs::set_permissions(away.path(), private).unwrap();
    let staged = away.path().join("shared");
    let machine = open(root.path()).open_machine(&key).unwrap();
    let exported = machine.export_snapshot(&staged).unwrap().wait(Some(WAIT));
    assert_eq!(exported, OperationState::Succeeded);
    let phone = open(&away.path().join("phone"));
    let import = phone.import_snapshot(&staged, "Octane2").unwrap();
    assert_eq!(import.wait(Some(WAIT)), OperationState::Succeeded);
    let machine = phone.open_machine(&import.result_machine().unwrap());
    let rows = machine.unwrap().engine_rows().unwrap();
    let unsupported = "The test runner has no private console for this configuration";
    assert!(rows[1].current && rows[1].notes.iter().any(|note| note == unsupported));
    let drives: Vec<_> = rows[0].drives.iter().map(|drive| &drive.title).collect();
    assert_eq!(drives, ["System disk"], "{:?}", rows[0].notes);
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn start_checks_private_runner_eligibility_again_after_open() {
    let root = tempfile::tempdir().unwrap();
    let (first, second, key) = shared_qemu_machine(root.path());
    let stale = first.open_machine(&key).unwrap();
    let editing = second.open_machine(&key).unwrap();
    let _lock = origami_machine::control::lock_for_edit(Path::new(&key), "testing").unwrap();
    let mut file = origami_machine::read_machine(Path::new(&key)).unwrap();
    file.machine.product = "o2".into();
    origami_machine::write_machine(Path::new(&key), &file).unwrap();
    drop(_lock);

    let operation = stale.start().unwrap();
    match operation.wait(Some(WAIT)) {
        OperationState::Failed(error) => assert_eq!(error.kind, ErrorKind::Unsupported),
        other => panic!("start launched a model without a private console: {other:?}"),
    }
    assert!(editing.view().state == super::super::MachineState::NotRunning);
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn concurrent_starts_hold_memory_through_pause_and_release_on_exit() {
    use super::super::{Control, StopKind};
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(AndroidHostMemory {
        total_bytes: 1000 * 1024 * 1024,
        available_bytes: 1000 * 1024 * 1024,
        low_memory: false,
    });
    let prom = root.path().join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let mut machines = Vec::new();
    for name in ["first", "second"] {
        let created = core
            .create_machine(CreateRequest {
                name: name.into(),
                offering: "octane2.1".into(),
                engine: Some("qemu".into()),
                boot_prom: Some(prom.clone()),
                memory_per_node_mib: Some(64),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(created.wait(Some(WAIT)), OperationState::Succeeded);
        machines.push(
            core.open_machine(&created.result_machine().unwrap())
                .unwrap(),
        );
    }
    let gate = Arc::new(std::sync::Barrier::new(3));
    let threads: Vec<_> = machines
        .iter()
        .cloned()
        .map(|machine| {
            let gate = gate.clone();
            std::thread::spawn(move || {
                gate.wait();
                machine.start().unwrap().wait(Some(WAIT))
            })
        })
        .collect();
    gate.wait();
    let states: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(
        states
            .iter()
            .filter(|s| **s == OperationState::Succeeded)
            .count(),
        1
    );
    let winner = states
        .iter()
        .position(|s| *s == OperationState::Succeeded)
        .unwrap();
    let loser = 1 - winner;
    machines[winner].control(Control::Pause).unwrap();
    assert!(!machines[loser].android_memory_admission().allowed);
    assert_eq!(
        machines[winner]
            .stop(StopKind::Force)
            .unwrap()
            .wait(Some(WAIT)),
        OperationState::Succeeded
    );
    let deadline = std::time::Instant::now() + WAIT;
    while !machines[loser].android_memory_admission().allowed {
        assert!(
            std::time::Instant::now() < deadline,
            "exited reservation was not released"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        machines[loser].start().unwrap().wait(Some(WAIT)),
        OperationState::Succeeded
    );
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn cancelled_start_releases_its_pending_memory_reservation() {
    let root = tempfile::tempdir().unwrap();
    let engine = Arc::new(QemuTestEngine::new());
    let core = Core::new(android_config(root.path()), vec![engine.clone()], None).unwrap();
    core.set_android_memory_info(AndroidHostMemory {
        total_bytes: 1000 * 1024 * 1024,
        available_bytes: 1000 * 1024 * 1024,
        low_memory: false,
    });
    let prom = root.path().join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let created = core
        .create_machine(CreateRequest {
            name: "cancel".into(),
            offering: "octane2.1".into(),
            engine: Some("qemu".into()),
            boot_prom: Some(prom),
            memory_per_node_mib: Some(64),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.wait(Some(WAIT)), OperationState::Succeeded);
    let machine = core
        .open_machine(&created.result_machine().unwrap())
        .unwrap();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    *engine.plan_gate.lock().unwrap() = Some((entered_tx, release_rx));
    let start = machine.start().unwrap();
    entered_rx.recv_timeout(WAIT).unwrap();
    assert!(!fits(&core));
    assert!(start.cancel());
    release_tx.send(()).unwrap();
    assert_eq!(start.wait(Some(WAIT)), OperationState::Cancelled);
    assert!(fits(&core));
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn watcher_spawn_failure_releases_memory_before_engine_launch() {
    let root = tempfile::tempdir().unwrap();
    let engine = Arc::new(QemuTestEngine::new());
    let core = Core::new(android_config(root.path()), vec![engine.clone()], None).unwrap();
    core.set_android_memory_info(AndroidHostMemory {
        total_bytes: 1000 * 1024 * 1024,
        available_bytes: 1000 * 1024 * 1024,
        low_memory: false,
    });
    let prom = root.path().join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let created = core
        .create_machine(CreateRequest {
            name: "watch".into(),
            offering: "octane2.1".into(),
            engine: Some("qemu".into()),
            boot_prom: Some(prom),
            memory_per_node_mib: Some(64),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.wait(Some(WAIT)), OperationState::Succeeded);
    let machine = core
        .open_machine(&created.result_machine().unwrap())
        .unwrap();
    machine
        .inner
        .shared
        .fail_watch_spawn
        .store(true, std::sync::atomic::Ordering::Release);
    assert!(matches!(
        machine.start().unwrap().wait(Some(WAIT)),
        OperationState::Failed(_)
    ));
    assert!(engine.fake.sessions().is_empty());
    assert!(fits(&core));
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn failed_watcher_handoff_reaps_exited_session_before_next_admission() {
    use super::super::StopKind;
    let root = tempfile::tempdir().unwrap();
    let engine = Arc::new(QemuTestEngine::new());
    let core = Core::new(android_config(root.path()), vec![engine], None).unwrap();
    core.set_android_memory_info(AndroidHostMemory {
        total_bytes: 1000 * 1024 * 1024,
        available_bytes: 1000 * 1024 * 1024,
        low_memory: false,
    });
    let prom = root.path().join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let created = core
        .create_machine(CreateRequest {
            name: "handoff".into(),
            offering: "octane2.1".into(),
            engine: Some("qemu".into()),
            boot_prom: Some(prom),
            memory_per_node_mib: Some(64),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.wait(Some(WAIT)), OperationState::Succeeded);
    let machine = core
        .open_machine(&created.result_machine().unwrap())
        .unwrap();
    machine
        .inner
        .shared
        .fail_watch_handoff
        .store(true, std::sync::atomic::Ordering::Release);
    assert_eq!(
        machine.start().unwrap().wait(Some(WAIT)),
        OperationState::Succeeded
    );
    assert!(!fits(&core));
    assert_eq!(
        machine.stop(StopKind::Force).unwrap().wait(Some(WAIT)),
        OperationState::Succeeded
    );
    let deadline = std::time::Instant::now() + WAIT;
    while !fits(&core) {
        assert!(std::time::Instant::now() < deadline, "exit was not reaped");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_size_the_device_cannot_hold_is_blocked_in_the_core_words() {
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    let choices = |core: &Core| {
        let all = core.catalogue().unwrap();
        all.iter()
            .find(|o| o.id == "octane2.1")
            .unwrap()
            .memory_choices
            .clone()
    };
    // No reading of the device's memory yet: nothing can be promised.
    let unknown = choices(&core);
    assert!(!unknown.is_empty());
    for c in &unknown {
        assert!(!c.allowed, "{} MiB", c.mib);
        assert_eq!(
            c.problem.as_deref(),
            Some(AndroidError::OrigamiCouldntCheckTheMemoryAvailable.text())
        );
    }
    core.set_android_memory_info(AndroidHostMemory {
        total_bytes: 400 * 1024 * 1024,
        available_bytes: 400 * 1024 * 1024,
        low_memory: false,
    });
    let small = choices(&core);
    let blocked: Vec<_> = small.iter().filter(|c| !c.allowed).collect();
    assert!(!blocked.is_empty(), "{small:?}");
    for c in blocked {
        assert_eq!(
            c.problem.as_deref(),
            Some(AndroidError::NeedsMoreMemoryThanThisDeviceHas.text())
        );
    }
    assert!(small
        .iter()
        .filter(|c| c.allowed)
        .all(|c| c.problem.is_none()));
    // The system's own low-memory flag blocks every size however much is free.
    core.set_android_memory_info(AndroidHostMemory {
        total_bytes: 32 * 1024 * 1024 * 1024,
        available_bytes: 32 * 1024 * 1024 * 1024,
        low_memory: true,
    });
    for c in choices(&core) {
        assert!(!c.allowed, "{} MiB", c.mib);
        assert_eq!(
            c.problem.as_deref(),
            Some(AndroidError::NeedsMoreMemoryThanThisDeviceHas.text())
        );
    }
    core.set_android_memory_info(host_memory());
    let roomy = choices(&core);
    let sixty_four = roomy.iter().find(|c| c.mib == 64).unwrap();
    assert!(sixty_four.allowed && sixty_four.problem.is_none());
}

/// Whether the description says the 64 MiB Octane2 fits beside what runs.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn fits(core: &Core) -> bool {
    let all = core.catalogue().unwrap();
    let octane = all.iter().find(|o| o.id == "octane2.1").unwrap();
    octane
        .memory_choices
        .iter()
        .find(|c| c.mib == 64)
        .unwrap()
        .allowed
}

#[test]
fn android_catalogue_lists_available_and_blocked_engine_configurations() {
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());
    let catalogue = core.catalogue().unwrap();
    let ids: Vec<_> = catalogue.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["octane2.1", "octane.1", "o2.1"]);
    let octane = &catalogue[1];
    assert_eq!(
        (octane.engine.as_str(), octane.product.as_str()),
        ("qemu", "octane")
    );
    assert!(octane.memory_choices.iter().any(|choice| choice.allowed));
    assert!(catalogue[2].memory_choices.iter().all(|choice| {
        !choice.allowed
            && choice.problem.as_deref()
                == Some("The test runner has no private console for this configuration")
    }));
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn android_creates_new_models_offline() {
    let root = tempfile::tempdir().unwrap();
    let engine = Arc::new(QemuTestEngine::new());
    let mut config = android_config(root.path());
    config.trash = |path| std::fs::remove_dir_all(path).map_err(|error| error.to_string());
    let core = Core::new(config, vec![engine], None).unwrap();
    core.set_android_memory_info(host_memory());
    let prom = root.path().join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let created = core
        .create_machine(CreateRequest {
            name: "m".into(),
            offering: "octane.1".into(),
            boot_prom: Some(prom),
            memory_per_node_mib: Some(64),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.wait(Some(WAIT)), OperationState::Succeeded);
    let key = created.result_machine().unwrap();
    assert_eq!(
        core.open_machine(&key)
            .unwrap()
            .settings()
            .unwrap()
            .network
            .mode,
        crate::NetworkMode::None
    );
    core.remove_machine(&key).unwrap();
    assert!(!Path::new(&key).exists());
}

#[test]
fn the_fake_engine_on_an_android_profile_is_neither_filtered_nor_memory_gated() {
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(FakeEngine::new())],
        None,
    )
    .unwrap();
    let all = core.catalogue().unwrap();
    let fake = all.iter().find(|o| o.id == "fake.1").unwrap();
    assert!(!fake.memory_choices.is_empty());
    assert!(fake
        .memory_choices
        .iter()
        .all(|c| c.allowed && c.problem.is_none()));
}

#[test]
fn the_desktop_profile_lists_every_offering_and_leaves_networking_on() {
    let root = tempfile::tempdir().unwrap();
    let mut config = Config::new(root.path());
    config.profile = HostProfile::desktop();
    let core = Core::new(config, vec![Arc::new(QemuTestEngine::new())], None).unwrap();
    let ids: Vec<_> = core
        .catalogue()
        .unwrap()
        .into_iter()
        .map(|o| o.id)
        .collect();
    assert_eq!(ids, ["octane2.1", "octane.1", "o2.1"]);
}

#[test]
fn an_offering_says_where_its_firmware_comes_from_and_which_memory_this_host_runs() {
    use super::super::FirmwareSource;
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::iris())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());
    let indy = core.catalogue().unwrap().remove(0);
    assert_eq!(indy.firmware, FirmwareSource::Bundled);
    assert_eq!(indy.memory_default_mib, 64);
    let choices: Vec<_> = indy
        .memory_choices
        .iter()
        .map(|c| (c.mib, c.allowed))
        .collect();
    assert_eq!(choices, [(64, true), (128, false)]);
    assert!(indy.memory_choices[1].problem.is_some());

    let mut config = Config::new(root.path());
    config.profile = HostProfile::desktop();
    let desktop = Core::new(config, vec![Arc::new(QemuTestEngine::iris())], None).unwrap();
    let indy = desktop.catalogue().unwrap().remove(0);
    assert_eq!(indy.firmware, FirmwareSource::Bundled);
    assert!(indy
        .memory_choices
        .iter()
        .all(|c| c.allowed && c.problem.is_none()));
    let mut config = Config::new(root.path());
    config.profile = HostProfile::desktop();
    let qemu = Core::new(config, vec![Arc::new(QemuTestEngine::new())], None).unwrap();
    assert_eq!(
        qemu.catalogue().unwrap()[0].firmware,
        FirmwareSource::Downloaded
    );
}

#[test]
fn the_android_profile_refuses_an_image_used_in_place() {
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());
    let image = root.path().join("disk.img");
    std::fs::write(&image, vec![0u8; 1 << 16]).unwrap();
    let refused = core.create_machine(CreateRequest {
        name: "m".into(),
        offering: "octane2.1".into(),
        memory_per_node_mib: Some(64),
        system_disk: Some(super::super::SystemDisk::Image {
            file: image,
            copy: false,
            overlay: false,
        }),
        ..Default::default()
    });
    assert_eq!(refused.err().map(|e| e.kind), Some(ErrorKind::Invalid));
    assert!(!root.path().join("m").exists());
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn the_android_profile_creates_a_non_irix_machine_with_an_empty_disk() {
    use super::super::{DiskChoice, NewMachineForm, SystemDisk};
    let root = tempfile::tempdir().unwrap();
    let mut config = android_config(root.path());
    config.profile.memory_admission = false;
    let core = Core::new(
        config,
        // Use a listed non-IRIX product because Altix presets remain unlisted for New Machine.
        vec![Arc::new(QemuTestEngine::with_engine("qemu", "magnum"))],
        None,
    )
    .unwrap();
    let check = core
        .check_new_machine(&NewMachineForm {
            offering: Some(("magnum.1".into(), "qemu".into())),
            name: "magnum".into(),
            memory_mib: Some(64),
            disk: DiskChoice::Empty,
            ready_chosen: false,
            image_chosen: false,
            firmware_chosen: true,
            ready_available: false,
        })
        .unwrap();
    assert!(check.can_create, "{:?}", check.problems);
    assert!(check
        .disks
        .iter()
        .find(|d| d.option.choice == DiskChoice::Empty)
        .is_some_and(|d| d.offered));

    let prom = root.path().join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let created = core
        .create_machine(CreateRequest {
            name: "magnum".into(),
            offering: "magnum.1".into(),
            memory_per_node_mib: Some(64),
            boot_prom: Some(prom),
            system_disk: Some(SystemDisk::Empty { gb: 1 }),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.wait(Some(WAIT)), OperationState::Succeeded);
    let key = created.result_machine().unwrap();
    let machine = core.open_machine(&key).unwrap();
    assert_eq!(machine.settings().unwrap().drives.len(), 1);
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn a_machine_says_why_it_cannot_start_under_each_rule() {
    use super::super::StartProblemKind;
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());
    let prom = root.path().join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let make = |name: &str, mib| {
        let op = core
            .create_machine(CreateRequest {
                name: name.into(),
                offering: "octane2.1".into(),
                boot_prom: Some(prom.clone()),
                memory_per_node_mib: Some(mib),
                ..Default::default()
            })
            .unwrap();
        op.wait(Some(WAIT));
        core.open_machine(&op.result_machine().unwrap()).unwrap()
    };
    let small = make("small", 64);
    assert_eq!(small.start_problem(), None);
    let listed = core.list_machines().unwrap();
    assert!(listed
        .iter()
        .all(|m| m.network_mode == Some(crate::NetworkMode::None)));
    assert!(listed.iter().all(|m| m.start_problem.is_none()));

    core.set_android_memory_info(AndroidHostMemory {
        total_bytes: 400 * 1024 * 1024,
        available_bytes: 400 * 1024 * 1024,
        low_memory: false,
    });
    assert_eq!(
        small.start_problem().map(|p| p.kind),
        Some(StartProblemKind::Memory)
    );
    let listed = core.list_machines().unwrap();
    assert_eq!(
        listed[0].start_problem.as_ref().map(|p| p.kind),
        Some(StartProblemKind::Memory)
    );
    core.set_android_memory_info(host_memory());

    small
        .set_network(crate::NetworkMode::Vmnet, "", None, None)
        .unwrap();
    assert_eq!(
        small.start_problem().map(|p| p.kind),
        Some(StartProblemKind::NetworkMode)
    );
    small
        .set_network(crate::NetworkMode::User, "", None, None)
        .unwrap();
    assert_eq!(small.start_problem(), None);
    let started = small.start().unwrap();
    started.wait(Some(WAIT));
    assert_eq!(
        small.start_problem().map(|p| p.kind),
        Some(StartProblemKind::Running)
    );
}

// Private creation publishes with renameat2, which only Linux and Android have.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn a_machine_lists_the_network_modes_its_host_offers_and_starts() {
    use crate::NetworkMode as M;
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::new())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());
    let prom = root.path().join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let op = core
        .create_machine(CreateRequest {
            name: "m".into(),
            offering: "octane2.1".into(),
            boot_prom: Some(prom),
            memory_per_node_mib: Some(64),
            ..Default::default()
        })
        .unwrap();
    op.wait(Some(WAIT));
    let machine = core.open_machine(&op.result_machine().unwrap()).unwrap();
    let rows = |m: &super::super::Machine| {
        m.network_choices()
            .unwrap()
            .into_iter()
            .map(|c| (c.choice.mode, c.selected, c.enabled))
            .collect::<Vec<_>>()
    };
    // Off is selected, User and Private both start, and there is no Bridged.
    assert_eq!(
        rows(&machine),
        [
            (M::User, false, true),
            (M::Private, false, true),
            (M::None, true, true)
        ]
    );
    let mut config = Config::new(root.path());
    config.profile = HostProfile::for_platform(crate::facade::Platform::Macos);
    let mac = Core::new(config, vec![Arc::new(QemuTestEngine::new())], None).unwrap();
    let machine = mac.open_machine(&op.result_machine().unwrap()).unwrap();
    let modes: Vec<_> = rows(&machine).into_iter().map(|r| r.0).collect();
    assert_eq!(modes, [M::User, M::Private, M::Vmnet, M::None]);
    assert!(rows(&machine).iter().all(|r| r.2));
}

#[cfg(target_os = "linux")]
#[test]
fn a_visual_workstation_boots_the_first_ide_disk_and_has_only_shared_networking() {
    use crate::NetworkMode as M;
    let root = tempfile::tempdir().unwrap();
    let engine = Arc::new(QemuTestEngine::with_engine("qemu", "visws320"));
    let open = |profile| {
        let mut config = Config::new(root.path());
        config.profile = profile;
        Core::new(config, vec![engine.clone()], None).unwrap()
    };
    let desktop = open(HostProfile::for_platform(crate::facade::Platform::Macos));
    let image = root.path().join("disk.img");
    std::fs::write(&image, vec![0u8; 1 << 16]).unwrap();
    let second = root.path().join("second.img");
    std::fs::copy(&image, &second).unwrap();
    let op = desktop
        .create_machine(CreateRequest {
            name: "m".into(),
            offering: "visws320.1".into(),
            system_disk: Some(super::super::SystemDisk::Image {
                file: image,
                copy: true,
                overlay: false,
            }),
            windows: Some(crate::WindowsRelease::Nt40),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(op.wait(Some(WAIT)), OperationState::Succeeded);
    let key = op.result_machine().unwrap();
    let machine = desktop.open_machine(&key).unwrap();
    let drives = machine.settings().unwrap().drives;
    assert_eq!((drives[0].bus, drives[0].target), (0, 0));
    // Windows 2000 has a tablet and keeps the person's pointer. The rest capture the mouse.
    let has = |windows| {
        let file = origami_machine::read_machine(Path::new(&key)).unwrap();
        assert_eq!(file.machine.windows, windows);
        let row = &desktop.list_machines().unwrap()[0];
        let own = windows == Some(crate::WindowsRelease::Windows2000);
        assert_eq!((row.own_pointer, row.capture_first), (own, !own));
    };
    has(Some(crate::WindowsRelease::Nt40));

    // The firmware starts the Windows on the disk, and on one that is attached
    // later. Settings changes a disk in two edits.
    let settings = || {
        let flash = std::fs::read(Path::new(&key).join("state/boot-prom.raw")).unwrap();
        flash[0x7a000..0x7c000].to_vec()
    };
    let nt40 = include_bytes!("../../../tests/data/visws/nt40.bin");
    let w2k = include_bytes!("../../../tests/data/visws/w2k.bin");
    assert_eq!(settings(), nt40);
    let swap = |windows| {
        let name = machine.settings().unwrap().drives[0].name.clone();
        machine.apply_change(&Change::DetachDrive(name)).unwrap();
        let at = crate::ScsiAddress { bus: 0, target: 0 };
        machine
            .apply_change(&Change::AttachDrive(crate::DriveRequest {
                windows,
                ..crate::DriveRequest::new(&second, crate::DriveKind::Disk, at)
            }))
            .unwrap();
    };
    swap(None);
    assert_eq!(settings(), nt40);
    has(Some(crate::WindowsRelease::Nt40));
    swap(Some(crate::WindowsRelease::Windows2000));
    assert_eq!(settings(), w2k);
    has(Some(crate::WindowsRelease::Windows2000));
    let download = engine.embedded_prom.path().join("prom.bin");
    assert_eq!(std::fs::read(download).unwrap(), [0; 16]);

    // Another disk chosen for a missing one is set up too.
    std::fs::remove_file(&second).unwrap();
    let found = root.path().join("found.img");
    std::fs::write(&found, crate::facade::tests::visws_disk()).unwrap();
    let name = machine.missing_disk_for_repair().unwrap().unwrap();
    let repair = || {
        let repair = machine.repair_missing_disk(&found, &name).unwrap();
        repair.wait(Some(WAIT))
    };
    // Saved changes that need another disk stop the repair, and the entry stays.
    let set_overlay = |overlay| {
        let mut file = origami_machine::read_machine(Path::new(&key)).unwrap();
        file.drive[0].overlay = overlay;
        origami_machine::write_machine(Path::new(&key), &file).unwrap();
    };
    let saved = Path::new(&key)
        .join("state/overlays")
        .join(origami_machine::sha256_hex(b"0:0"));
    std::fs::create_dir_all(&saved).unwrap();
    set_overlay(true);
    let OperationState::Failed(error) = repair() else {
        panic!("the repair was not refused");
    };
    assert!(error.message.contains("original CHD"), "{}", error.message);
    assert_eq!(settings(), w2k);
    std::fs::remove_dir(&saved).unwrap();
    set_overlay(false);
    // A firmware file that cannot be written leaves the disk to repair again.
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        use std::os::unix::fs::PermissionsExt;
        let state = Path::new(&key).join("state");
        let mode =
            |mode| std::fs::set_permissions(&state, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o500);
        assert!(matches!(repair(), OperationState::Failed(_)));
        mode(0o700);
        assert_eq!(settings(), w2k);
        assert!(machine.missing_disk_for_repair().unwrap().is_some());
    }
    assert_eq!(repair(), OperationState::Succeeded);
    has(Some(crate::WindowsRelease::Windows2000));
    let loader = b"OSLoader=\\arcldr.exe;\0";
    let found = settings();
    assert!(found.windows(loader.len()).any(|part| part == loader));

    // So is one that keeps its saved changes. This disk names no Windows or loader.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let chd = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../origami-qemu/tests/fixtures/synthetic.chd");
        let (original, copy) = (root.path().join("original.chd"), root.path().join("copy"));
        std::fs::copy(&chd, &original).unwrap();
        std::fs::copy(&chd, &copy).unwrap();
        let mut file = origami_machine::read_machine(Path::new(&key)).unwrap();
        file.drive[0].image = original.display().to_string();
        file.drive[0].overlay = true;
        origami_machine::write_machine(Path::new(&key), &file).unwrap();
        let base = origami_machine::protected_media::BaseIdentity::read(&original).unwrap();
        std::fs::create_dir(&saved).unwrap();
        std::fs::write(saved.join("base.json"), serde_json::to_vec(&base).unwrap()).unwrap();
        std::fs::write(saved.join("disk.qcow2"), b"guest writes").unwrap();
        std::fs::remove_file(&original).unwrap();
        let repair = machine.repair_missing_disk(&copy, &name).unwrap();
        assert_eq!(repair.wait(Some(WAIT)), OperationState::Succeeded);
        let kept = std::fs::read(saved.join("disk.qcow2")).unwrap();
        assert_eq!(kept, b"guest writes");
        assert_eq!(settings(), w2k);
        has(Some(crate::WindowsRelease::Windows2000));
    }
    assert!(!machine.shares_policy().unwrap().can_add);

    let usable = |machine: &super::super::Machine| {
        let mut choices = machine.network_choices().unwrap();
        choices.retain(|choice| choice.enabled);
        choices.iter().map(|c| c.choice.mode).collect::<Vec<_>>()
    };
    assert_eq!(usable(&machine), [M::User, M::None]);
    let refused = machine.set_network(M::Vmnet, "", None, None).unwrap_err();
    assert_eq!(
        refused.message,
        "This machine can't use Private or Bridged networking."
    );
    // The command line makes the change itself.
    let refused = machine
        .apply_change(&crate::Change::SetNetwork(crate::NetworkChange {
            mode: M::Private,
            endpoint: None,
            interface: None,
            share_address: None,
            subnet: None,
            mac: None,
        }))
        .unwrap_err();
    assert!(refused
        .message
        .contains("can't use Private or Bridged networking"));

    let android = open(HostProfile::android());
    android.set_android_memory_info(host_memory());
    let machine = android.open_machine(&key).unwrap();
    assert_eq!(usable(&machine), [M::None]);
    let refused = machine.set_network(M::User, "", None, None).unwrap_err();
    assert_eq!(
        refused.message,
        "This machine has no network on Android yet."
    );
}

#[test]
fn the_new_machine_form_is_checked_by_the_core() {
    use super::super::{DiskChoice, FormField as F, FormProblemKind as K, NewMachineForm};
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(
        android_config(root.path()),
        vec![Arc::new(QemuTestEngine::iris())],
        None,
    )
    .unwrap();
    core.set_android_memory_info(host_memory());
    std::fs::create_dir(root.path().join("taken")).unwrap();
    std::fs::write(root.path().join("taken/machine.toml"), "").unwrap();
    let good = NewMachineForm {
        offering: Some(("indy.1".into(), "iris".into())),
        name: "indy".into(),
        memory_mib: Some(64),
        disk: DiskChoice::NoDisk,
        ready_chosen: false,
        image_chosen: false,
        firmware_chosen: true,
        ready_available: false,
    };
    let fields = |form: &NewMachineForm| {
        core.check_new_machine(form)
            .unwrap()
            .problems
            .into_iter()
            .map(|p| (p.field, p.kind))
            .collect::<Vec<_>>()
    };
    assert!(core.check_new_machine(&good).unwrap().can_create);
    let with = |f: &dyn Fn(&mut NewMachineForm)| {
        let mut form = good.clone();
        f(&mut form);
        form
    };
    assert_eq!(
        fields(&with(&|f| f.name = "taken".into())),
        [(F::Name, K::NameTaken)]
    );
    assert_eq!(
        fields(&with(&|f| f.name = "a/b".into())),
        [(F::Name, K::Invalid)]
    );
    assert_eq!(
        fields(&with(&|f| f.offering = None)),
        [(F::Offering, K::Missing)]
    );
    assert_eq!(
        fields(&with(&|f| f.memory_mib = Some(128))),
        [(F::Memory, K::NotOffered)]
    );
    assert_eq!(fields(&with(&|f| f.firmware_chosen = false)), []);
    let mut config = android_config(root.path());
    config.profile.user_firmware_engines = &["iris"];
    let asking = Core::new(config, vec![Arc::new(QemuTestEngine::iris())], None).unwrap();
    asking.set_android_memory_info(host_memory());
    let missing = asking
        .check_new_machine(&with(&|f| f.firmware_chosen = false))
        .unwrap()
        .problems
        .into_iter()
        .map(|p| (p.field, p.kind))
        .collect::<Vec<_>>();
    assert_eq!(missing, [(F::Firmware, K::Missing)]);
    assert_eq!(
        fields(&with(&|f| f.disk = DiskChoice::Image)),
        [(F::Disk, K::Missing)]
    );
    assert_eq!(
        fields(&with(&|f| f.disk = DiskChoice::Install)),
        [(F::Disk, K::NotOffered)]
    );
    let disks = core.check_new_machine(&good).unwrap().disks;
    let install = disks
        .iter()
        .find(|d| d.option.choice == DiskChoice::Install)
        .unwrap();
    assert!(!install.offered && install.reason.is_some());
}

#[test]
fn desktop_warns_without_blocking_when_free_memory_is_tight() {
    use super::super::android_machines::GIB;
    let root = tempfile::tempdir().unwrap();
    let mut config = Config::new(root.path());
    config.profile = HostProfile::desktop();
    let core = Core::new(config, vec![Arc::new(QemuTestEngine::iris())], None).unwrap();
    let tight = AndroidHostMemory {
        total_bytes: 8 * GIB,
        available_bytes: 380 * (1 << 20),
        low_memory: false,
    };
    core.set_host_memory(tight);
    let offer = core.catalogue().unwrap().remove(0);
    assert!(offer
        .memory_choices
        .iter()
        .all(|c| c.allowed && c.problem.is_none()));
    assert_eq!(offer.memory_choices[0].mib, 64);
    assert_eq!(offer.memory_choices[0].warning, None);
    assert_eq!(offer.memory_choices[1].mib, 128);
    assert!(offer.memory_choices[1].warning.is_some());

    let prom = root.path().join("prom.bin");
    std::fs::write(&prom, [0u8; 16]).unwrap();
    let op = core
        .create_machine(CreateRequest {
            name: "indy".into(),
            offering: "indy.1".into(),
            boot_prom: Some(prom),
            memory_per_node_mib: Some(128),
            ..Default::default()
        })
        .unwrap();
    assert!(matches!(op.wait(Some(WAIT)), OperationState::Succeeded));

    let key = root.path().join("indy").to_string_lossy().into_owned();
    let machine = core.open_machine(&key).unwrap();
    assert_eq!(machine.start_problem(), None);
    let check = core.memory_check(&key).unwrap();
    assert!(check.allowed);
    assert!(check.warning.is_some());
    assert!(matches!(
        core.start_memory_alert(&key).unwrap(),
        Some(super::super::AlertKind::LowMemory { .. })
    ));
    let settings = machine.settings().unwrap();
    assert!(settings
        .memory_choices
        .iter()
        .find(|c| c.mib == 128)
        .unwrap()
        .warning
        .is_some());

    core.set_host_memory(AndroidHostMemory {
        total_bytes: 8 * GIB,
        available_bytes: 2 * GIB,
        low_memory: false,
    });
    assert_eq!(core.start_memory_alert(&key).unwrap(), None);
}
