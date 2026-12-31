use crate::support;
use origami_machine::read_machine;
use std::path::Path;

fn ok(root: &Path, args: &[&str]) -> String {
    support::schema_5(root, args).unwrap()
}

fn fail(root: &Path, args: &[&str]) -> String {
    support::schema_5(root, args).unwrap_err()
}

fn create<'a>(dir: &'a str, prom: &'a str, options: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["create", dir, "--prom", prom];
    args.extend(options);
    args
}

#[cfg(unix)]
#[test]
fn create_uses_the_selected_qemu_catalogue_and_keeps_its_refusal() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let bundled = support::fake_runtime(root).join("qemu-system-mips64");
    let custom = support::fake_runtime(&root.join("developer"));
    let wrapper = custom.join("qemu-system-mips64");
    std::fs::remove_file(&wrapper).unwrap();
    support::script(
        &wrapper,
        &format!(
            "ORIGAMI_FAKE=\"schema-5,onyx350-display=future-display${{ORIGAMI_TEST_REFUSAL:-}}\" exec {} \"$@\"\n",
            origami_machine::shell_quote(bundled.to_str().unwrap()),
        ),
    );

    let prom = support::synthetic_prom(root);
    let machine = root.join("tvo");
    let args = [
        "create",
        machine.to_str().unwrap(),
        "--product",
        "onyx350",
        "--graphics",
        "ir3",
        "--graphics-slot",
        "widget-10",
        "--graphics-setting",
        "display=future-display",
        "--prom",
        prom.to_str().unwrap(),
    ];
    let bundled_refusal = fail(root, &args);
    assert!(
        bundled_refusal.contains("does not offer display=future-display"),
        "{bundled_refusal}"
    );
    assert!(!machine.exists());

    let checked = root.join("checked.json");
    let mut command = support::origami(root);
    let output = command
        .env("ORIGAMI_FAKE", "schema-5")
        .env(
            "ORIGAMI_TEST_REFUSAL",
            format!(
                ",refuse-pipe=widget-10/kona/ir3,check-log={}",
                checked.display()
            ),
        )
        .args(args)
        .arg("--qemu")
        .arg(&custom)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("developer QEMU rejected graphics pipe widget-10/kona/ir3"),
        "{output:?}"
    );
    let request: serde_json::Value =
        serde_json::from_slice(&std::fs::read(checked).unwrap()).unwrap();
    assert_eq!(request["machine"], "onyx350");
    assert!(request["memory-per-node-mib"].is_u64());
    assert_eq!(
        request["graphics"],
        serde_json::json!([{"slot": "widget-10", "family": "kona", "product": "ir3"}])
    );
    assert!(!machine.exists());

    let mut selected = args.to_vec();
    selected.extend(["--qemu", custom.to_str().unwrap()]);
    ok(root, &selected);
    let file = read_machine(&machine).unwrap();
    assert_eq!(file.pipe[0].settings["display"], "future-display");
    assert_eq!(
        file.engine.developer().unwrap().unwrap().qemu_catalogue,
        Some(dunce::canonicalize(&custom).unwrap())
    );
    let summary = ok(
        root,
        &[
            "info",
            "-m",
            machine.to_str().unwrap(),
            "--qemu",
            custom.to_str().unwrap(),
        ],
    );
    assert!(
        summary.contains("outside the shipped catalogue")
            && summary.contains("developer QEMU catalogue"),
        "{summary}"
    );
    let plain = support::origami(root)
        .env("ORIGAMI_FAKE", "schema-5")
        .args(["info", "-m", machine.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!plain.status.success(), "{plain:?}");
    assert!(
        String::from_utf8_lossy(&plain.stdout).contains("developer QEMU catalogue"),
        "{plain:?}"
    );
}

#[test]
fn developer_qemu_devices_are_kept_and_rendered_as_device_arguments() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let runtime = support::fake_runtime(root);
    let machine = root.join("developer");
    let path = machine.to_str().unwrap();
    let prom = support::synthetic_prom(root);
    let qemu = runtime.to_str().unwrap();
    ok(
        root,
        &[
            "create",
            path,
            "--preset",
            "octane-impact",
            "--prom",
            prom.to_str().unwrap(),
            "--qemu",
            qemu,
            "--qemu-device",
            "sgi-octane-pci-cage,slot=widget-13",
            "--qemu-device",
            "sgi-sonic-usp,bus=widget-13.0,addr=1",
        ],
    );
    let args = support::origami(root)
        .env("ORIGAMI_FAKE", "schema-5")
        .args(["info", "-m", path, "--command", "--json", "--qemu", qemu])
        .output()
        .unwrap();
    assert!(args.status.success(), "{args:?}");
    let json: serde_json::Value = serde_json::from_slice(&args.stdout).unwrap();
    let argv = json["args"].as_array().unwrap();
    for name in [
        "sgi-octane-pci-cage,slot=widget-13",
        "sgi-sonic-usp,addr=1,bus=widget-13.0",
    ] {
        assert!(
            argv.windows(2)
                .any(|pair| pair[0] == "-device" && pair[1] == name),
            "{json}"
        );
    }
    let plain = ok(root, &["info", "-m", path]);
    assert!(
        plain.contains("developer QEMU device outside the shipped catalogue"),
        "{plain}"
    );
}

#[test]
fn a_machine_is_created_by_what_it_is() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let prom = support::synthetic_prom(root);
    let prom = prom.to_str().unwrap();
    let make = |name: &str, options: &[&str]| {
        let dir = root.join(name);
        let said = ok(root, &create(dir.to_str().unwrap(), prom, options));
        (said, read_machine(&dir).unwrap())
    };

    let (said, file) = make(
        "deskside",
        &[
            "--product",
            "origin2000-deskside",
            "--processors",
            "2",
            "--memory",
            "128",
            "--graphics",
            "si",
            "--io-prom",
            prom,
        ],
    );
    assert!(
        said.contains("Origin 2000 deskside, 2 CPUs, on qemu"),
        "{said}"
    );
    assert_eq!(file.machine.product, "origin2000-deskside");
    assert_eq!(file.machine.memory_per_node, "128MiB");
    assert_eq!(file.pipe[0].product, "si");

    let nodes = ["--product", "origin3400", "--nodes", "4"];
    let (_, file) = make("o3400", &nodes);
    assert_eq!(file.machine.nodes, vec![4; 4]);

    // Without counts the machine gets those its processor comes in.
    let r12000 = ["--product", "origin200", "--processor", "r12000-270mhz-4mb"];
    let (_, file) = make("o200", &r12000);
    assert_eq!(file.machine.nodes, [2]);

    let dual = [
        "--product",
        "origin200",
        "--nodes",
        "2",
        "--processors",
        "2",
    ];
    let (_, file) = make("dual", &dual);
    assert_eq!(file.machine.nodes, [2, 2]);
}

#[test]
fn a_wrong_part_of_a_product_lists_the_right_ones() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let dir = root.join("machine");
    for (options, message) in [
        (&["--product", "cray"][..], ", octane2, "),
        #[cfg(not(feature = "iris"))]
        (
            &["--product", "indy"],
            "no engine here builds the product indy",
        ),
        (
            &["--product", "origin200", "--processor", "r9"],
            "qemu cannot build it: origin200 has no processor module r9; choose r10000-180mhz-1mb",
        ),
        (
            &["--product", "origin200", "--processors", "4"],
            "qemu cannot build it: ",
        ),
        (
            &["--product", "origin200", "--memory", "7"],
            "choose 64, 128,",
        ),
        (
            &["--product", "origin200", "--graphics", "v6"],
            "no graphics product v6; choose",
        ),
        (
            &["--preset", "o2", "--product", "o2"],
            "cannot be used with",
        ),
        (&[], "--preset <PRESET>"),
    ] {
        let error = fail(root, &create(dir.to_str().unwrap(), "unread", options));
        assert!(error.contains(message), "{options:?}: {error}");
        assert!(!dir.exists());
    }
}

const NO_MAGNUM: &str = "Origami cannot run a MIPS Magnum in this version, unless you give it \
                         a QEMU of your own that has qemu-system-mips64el";

#[test]
fn a_magnum_is_refused_plainly_where_its_qemu_is_missing() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("magnum");
    let options = ["--product", "magnum"];
    let error = fail(
        root.path(),
        &create(dir.to_str().unwrap(), "unread", &options),
    );
    assert!(error.contains(NO_MAGNUM), "{error}");
    assert!(!error.contains("choose"), "{error}");
    assert!(!dir.exists());
}

#[test]
fn a_magnum_made_elsewhere_is_refused_and_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let dir = root.join("magnum");
    let path = dir.to_str().unwrap();
    let prom = support::synthetic_prom(root);
    let o2 = ["--product", "o2"];
    ok(root, &create(path, prom.to_str().unwrap(), &o2));
    let file = dir.join("machine.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let text = text.replacen("\"o2\"", "\"magnum\"", 1);
    std::fs::write(&file, &text).unwrap();
    for args in [
        &["info", "-m", path][..],
        &["run", "-m", path],
        &["config", "show", "-m", path],
    ] {
        let error = fail(root, args);
        assert!(error.contains(NO_MAGNUM), "{args:?}: {error}");
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}

/// IRIX stops on this machine, so New Machine leaves it out.
#[test]
fn an_onyx4_with_a_g2_brick_is_not_listed() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("g2");
    let path = path.to_str().unwrap();
    let listed = fail(root.path(), &["create", path, "--product", "cray"]);
    assert!(listed.contains(", onyx4, "), "{listed}");
    assert!(!listed.contains("onyx4-g2"), "{listed}");
}

#[test]
fn origin_bios_keeps_the_image_without_creating_node_flash() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let stock_prom = root.join("stock-sized.bin");
    std::fs::write(&stock_prom, vec![0; 1_476_264]).unwrap();
    let stock = root.join("flash");
    ok(
        root,
        &create(
            stock.to_str().unwrap(),
            stock_prom.to_str().unwrap(),
            &["--preset", "origin300-2"],
        ),
    );
    assert!(support::init_args(root).contains(stock_prom.to_str().unwrap()));
    assert!(stock.join("state/node0-flash.raw").exists());
    assert!(read_machine(&stock).unwrap().machine.bios.is_none());

    std::fs::remove_file(support::init_tool(root)).unwrap();
    let bios = root.join("custom.bin");
    let bytes = vec![7; 75_224];
    std::fs::write(&bios, &bytes).unwrap();
    let io = root.join("custom-io.bin");
    std::fs::write(&io, [3, 4, 5]).unwrap();

    for (name, options) in [
        ("o300", &["--preset", "origin300-2"][..]),
        (
            "o2000",
            &[
                "--product",
                "origin2000-deskside",
                "--graphics",
                "none",
                "--io-prom",
                io.to_str().unwrap(),
            ][..],
        ),
    ] {
        let dir = root.join(name);
        let path = dir.to_str().unwrap();
        let mut args = vec!["create", path, "--bios", bios.to_str().unwrap()];
        args.extend(options);
        ok(root, &args);
        assert_eq!(std::fs::read(dir.join("state/bios.raw")).unwrap(), bytes);
        let file = read_machine(&dir).unwrap();
        assert_eq!(
            file.machine.bios.unwrap().io_prom_size,
            (name == "o2000").then_some(3)
        );
        let firmware = file.firmware.unwrap();
        assert_eq!(
            firmware.boot_prom.unwrap().sha256,
            origami_machine::sha256_hex(&bytes)
        );
        let command = ok(
            root,
            &["info", "-m", path, "--command", "--display", "none"],
        );
        assert!(
            command.contains("-bios") && command.contains("bios.raw"),
            "{command}"
        );
        assert!(!command.contains("-flash"), "{command}");
        if name == "o300" {
            assert_eq!(
                std::fs::metadata(dir.join("state/nvram0.raw"))
                    .unwrap()
                    .len(),
                32768
            );
            assert!(command.contains("nvram0=nvram0"));
        } else {
            assert_eq!(
                std::fs::read(dir.join("state/bios-io-prom.raw")).unwrap(),
                [3, 4, 5]
            );
            assert_eq!(
                firmware.io_prom.unwrap().sha256,
                origami_machine::sha256_hex(&[3, 4, 5])
            );
            assert!(command.contains("io-prom=") && command.contains("bios-io-prom.raw"));
            assert!(!command.contains("nvram0=nvram0"));
        }
    }
}

#[test]
fn bios_rejects_conflicting_or_missing_input() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let dest = root.join("machine");
    let args = [
        "create",
        dest.to_str().unwrap(),
        "--preset",
        "origin300-2",
        "--bios",
        "nonexistent-bios.bin",
    ];
    let missing = fail(root, &args);
    assert!(
        missing.contains("cannot read BIOS image nonexistent-bios.bin"),
        "{missing}"
    );
    assert!(!dest.exists());
    let mut conflict = args.to_vec();
    conflict.extend(["--prom", "nonexistent-stock-prom.bin"]);
    let conflict = fail(root, &conflict);
    assert!(conflict.contains("cannot be used with"), "{conflict}");
    let mut iris = args.to_vec();
    iris.extend(["--engine", "iris"]);
    let unsupported = fail(root, &iris);
    assert!(
        unsupported.contains("--bios requires the QEMU engine"),
        "{unsupported}"
    );
    assert!(!dest.exists());
}

#[test]
fn origin_rejects_changed_bios_files_before_launch() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let dir = root.join("o2000");
    let path = dir.to_str().unwrap();
    let source = root.join("source.bin");
    std::fs::write(&source, [1, 2, 3]).unwrap();
    ok(
        root,
        &[
            "create",
            path,
            "--product",
            "origin2000-deskside",
            "--graphics",
            "none",
            "--bios",
            source.to_str().unwrap(),
            "--io-prom",
            source.to_str().unwrap(),
        ],
    );
    ok(root, &["net", "set", "-m", path, "--mode", "none"]);
    let xdg = root.join("xdg");
    std::fs::create_dir(&xdg).unwrap();
    let serve = |ephemeral| {
        let mut command = support::origami(root);
        command
            .env("ORIGAMI_FAKE", "schema-5,exit-early")
            .env(support::runtime_dir_in(&xdg).0, &xdg)
            .env("ORIGAMI_EPHEMERAL_DIR", root.join("eph"))
            .args(["serve", path, "--display", "none"]);
        if ephemeral {
            command.arg("--ephemeral");
        }
        let output = command.output().unwrap();
        assert!(!output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stderr).into_owned()
    };

    let boot = dir.join("state/bios.raw");
    std::fs::write(&boot, [4, 5, 6]).unwrap();
    let changed_boot = serve(false);
    assert!(
        changed_boot.contains("bios.raw") && changed_boot.contains("SHA-256"),
        "{changed_boot}"
    );
    std::fs::write(&boot, [1, 2]).unwrap();
    let truncated = serve(true);
    assert!(
        truncated.contains("bios.raw") && truncated.contains("expected 3 bytes"),
        "{truncated}"
    );
    std::fs::write(&boot, [1, 2, 3]).unwrap();

    let io = dir.join("state/bios-io-prom.raw");
    std::fs::write(&io, [7, 8, 9]).unwrap();
    let changed_io = serve(true);
    assert!(
        changed_io.contains("bios-io-prom.raw") && changed_io.contains("SHA-256"),
        "{changed_io}"
    );
    let invalid = fail(root, &["config", "validate", "-m", path]);
    assert!(
        invalid.contains("bios-io-prom.raw") && invalid.contains("SHA-256"),
        "{invalid}"
    );
    std::fs::write(&io, [1, 2, 3]).unwrap();

    let mut file = read_machine(&dir).unwrap();
    file.firmware.as_mut().unwrap().io_prom = None;
    origami_machine::write_machine(&dir, &file).unwrap();
    let missing = serve(true);
    assert!(
        missing.contains("bios-io-prom.raw") && missing.contains("missing firmware provenance"),
        "{missing}"
    );
    assert!(!dir.join("logs/fake-qemu.log").exists());
}

#[test]
fn origin300_bios_size_error_points_to_a_compatible_qemu() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let dir = root.join("o300");
    let path = dir.to_str().unwrap();
    let bios = root.join("short.bin");
    std::fs::write(&bios, [1, 2, 3]).unwrap();
    ok(
        root,
        &[
            "create",
            path,
            "--preset",
            "origin300-2",
            "--bios",
            bios.to_str().unwrap(),
        ],
    );
    ok(root, &["net", "set", "-m", path, "--mode", "none"]);
    let start = |error| {
        let output = support::origami(root)
            .env("ORIGAMI_FAKE", format!("schema-5,exit-early={error}"))
            .args(["serve", path, "--display", "none"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stderr).into_owned()
    };

    let size = "origin300: PROM image must be exactly 16777216 bytes";
    let failure = start(size);
    assert!(
        failure.contains(size) && failure.contains("origami run --qemu DIR"),
        "{failure}"
    );
    let unrelated = start("origin300: unrelated startup failure");
    assert!(unrelated.contains("unrelated startup failure"));
    assert!(!unrelated.contains("origami run --qemu DIR"));
}

/// The apps don't offer this one, so only the command line makes it.
#[test]
fn the_r3000a_indigo_can_be_created_by_name() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let dir = root.join("r3000a");
    let prom = root.join("ip12prom.bin");
    std::fs::write(&prom, [7; 262144]).unwrap();
    let choice = ["--preset", "indigo", "--processor", "r3000a-33-0m"];
    let (path, prom) = (dir.to_str().unwrap(), prom.to_str().unwrap());
    ok(root, &create(path, prom, &choice));
    let file = read_machine(&dir).unwrap();
    assert_eq!(file.machine.processor.as_deref(), Some("r3000a-33-0m"));
    assert_eq!(file.firmware.unwrap().boot_prom.unwrap().kind, "ip12-prom");
}

/// The Indigo's PROM is read from a file at each start, so the machine keeps
/// it. A missing user-supplied PROM must not be replaced with a download.
#[test]
fn a_machine_that_reads_its_prom_at_each_start_keeps_it() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let dir = root.join("indigo");
    let path = dir.to_str().unwrap();
    let listed = fail(root, &["create", path, "--product", "cray"]);
    assert!(listed.contains(", indigo, "), "{listed}");
    assert!(!dir.exists());

    let prom = root.join("ip20prom.bin");
    std::fs::write(&prom, [7; 524288]).unwrap();
    let prom = prom.to_str().unwrap();
    ok(root, &create(path, prom, &["--product", "indigo"]));
    let record = |dir: &std::path::Path| {
        let firmware = read_machine(dir).unwrap().firmware.unwrap();
        firmware.boot_prom.unwrap()
    };
    let made = record(&dir);
    assert_eq!(made.kind, "ip20-prom");
    assert_eq!(made.sha256, origami_machine::sha256_hex(&[7; 524288]));
    let command = ok(root, &["info", "-m", path, "--command"]).replace('\\', "/");
    assert!(
        command.contains("-bios") && command.contains("state/boot-prom.raw"),
        "{command}"
    );

    let copy = root.join("copy");
    ok(root, &["clone", path, copy.to_str().unwrap()]);
    let kept = copy.join("state/boot-prom.raw");
    assert_eq!(std::fs::read(&kept).unwrap(), [7; 524288]);
    let copy_path = copy.to_str().unwrap();
    ok(root, &["config", "validate", "-m", copy_path]);

    // Not the PROM it was made with, then none, then another given by hand.
    std::fs::write(&kept, [8; 524288]).unwrap();
    let error = fail(root, &["config", "validate", "-m", copy_path]);
    assert!(error.contains("is not the ip20-prom"), "{error}");
    std::fs::remove_file(&kept).unwrap();
    let error = fail(root, &["config", "validate", "-m", copy_path]);
    assert!(error.contains("--prom FILE"), "{error}");
    let error = fail(root, &["config", "upgrade", "-m", copy_path]);
    assert!(
        error.contains("indigo was made with its own ip20-prom; supply --prom FILE"),
        "{error}"
    );
    assert!(!kept.exists());
    assert_eq!(record(&copy), made);
    std::fs::write(root.join("other.bin"), [9; 524288]).unwrap();
    let other = root.join("other.bin");
    let other = other.to_str().unwrap();
    ok(
        root,
        &["config", "upgrade", "-m", copy_path, "--prom", other],
    );
    ok(root, &["config", "validate", "-m", copy_path]);
    assert_eq!(
        record(&copy).sha256,
        origami_machine::sha256_hex(&[9; 524288])
    );
}

#[test]
fn a_machine_is_made_of_the_modules_given_and_they_can_be_changed() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let prom = support::synthetic_prom(root);
    let prom = prom.to_str().unwrap();
    let dir = root.join("o3400");
    let path = dir.to_str().unwrap();
    let with_c04 = [
        "--module",
        "001c10=c-brick:4",
        "--module",
        "001i14=i-brick",
        "--module",
        "001r19=r-brick",
        "--module",
        "001c04=c-brick:2",
    ];
    let args = [&["--product", "origin3400"], &with_c04[..]].concat();
    ok(root, &create(path, prom, &args));
    assert!(dir.join("state/001c04-node0-flash.raw").is_file());
    assert_eq!(
        ok(root, &["config", "modules", "-m", path]),
        "module 001c10=c-brick:4\nmodule 001i14=i-brick\nmodule 001r19=r-brick\n\
         module 001c04=c-brick:2\ncable 001c10/link,001r19/2\ncable 001c04/link,001r19/3\n\
         cable 001c10/xio,001i14/a\n"
    );
    let shown = ok(root, &["config", "show", "-m", path]);
    assert!(
        shown.contains("modules: 001c10 C-brick (4 CPUs), "),
        "{shown}"
    );

    let before = std::fs::read(dir.join("machine.toml")).unwrap();
    let change = |option: &[&str]| {
        let args = [&["config", "modules", "-m", path], option].concat();
        support::schema_5(root, &args)
    };
    for (option, message) in [
        (&["--remove", "001c11"][..], "there is no module at 001c11"),
        (&["--module", "001c04=r-brick"], "has to be removed first"),
        (&["--module", "001c04"], "such as 001c04=c-brick:4"),
        (&["--no-cable", "001c10/link,001c04/link"], "no cable joins"),
        (
            &[
                "--no-cable",
                "001c10/link,001r19/2",
                "--no-cable",
                "001c04/link,001r19/3",
                "--no-cable",
                "001c10/xio,001i14/a",
            ],
            "every cable",
        ),
    ] {
        let error = change(option).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
    assert_eq!(std::fs::read(dir.join("machine.toml")).unwrap(), before);
}

/// The examples of docs/usage.md, in its order.
#[test]
fn the_standard_cables_follow_the_modules() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let prom = support::synthetic_prom(root);
    let dir = root.join("my-o3400");
    let path = dir.to_str().unwrap();
    let usage = include_str!("../../docs/usage.md").replace("\r\n", "\n");
    let usage = usage.replace("\\\n", "");
    let (_, section) = usage.split_once("\n## Modules\n").unwrap();
    let (section, _) = section.split_once("\n## ").unwrap();
    let examples = section.lines().filter(|line| line.starts_with("origami "));
    let mut ran = 0;
    for example in examples {
        let words = example.split_whitespace().skip(1);
        let mut args: Vec<_> = words
            .map(|word| if word == "my-o3400" { path } else { word })
            .collect();
        args.extend(["--prom", prom.to_str().unwrap()]);
        ok(root, &args);
        let file = read_machine(&dir).unwrap();
        assert!(file.machine.cables.is_empty(), "{example}");
        ran += 1;
    }
    assert_eq!(ran, 4);
}

/// The released QEMU does not say what a machine is made of.
#[test]
fn the_released_qemu_refuses_a_change_of_modules() {
    let root = tempfile::tempdir().unwrap();
    let dir = support::create(root.path(), "machine", "origin3200", &[]);
    let options = ["--module", "001i11=i-brick"];
    let args = [
        &["config", "modules", "-m", dir.to_str().unwrap()],
        &options[..],
    ]
    .concat();
    let error = support::fail(root.path(), &args);
    assert!(error.contains("needs a newer qemu"), "{error}");
}
