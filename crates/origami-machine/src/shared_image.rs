//! Disk images that machines beside each other share, or that one machine attaches twice.

use crate::dir::{with_suffix, MachineDir};
use crate::error::{Kind, Kinded};
use crate::{control, read_machine, Drive, Result};
use std::path::Path;

/// By file identity, which does not depend on how the name was spelled.
#[cfg(unix)]
pub fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |path: &Path| path.metadata().ok().map(|m| (m.dev(), m.ino()));
    id(a).is_some() && id(a) == id(b)
}

#[cfg(not(unix))]
pub fn same_file(a: &Path, b: &Path) -> bool {
    matches!((dunce::canonicalize(a), dunce::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Refuse `drives` of `dir` when another drive here or in a sibling machine
/// would conflict on the same underlying disk image.
pub fn refuse_conflicts(dir: &Path, drives: &[Drive]) -> Result<()> {
    check_conflicts(dir, drives, false)
}

/// Like [`refuse_conflicts`] during attachment, allowing identical-mode self duplicates
/// that test fixtures attach without starting.
pub fn refuse_attach_conflicts(dir: &Path, drives: &[Drive]) -> Result<()> {
    check_conflicts(dir, drives, true)
}

fn check_conflicts(dir: &Path, drives: &[Drive], allow_same_mode_self: bool) -> Result<()> {
    let written: Vec<&Drive> = drives.iter().filter(|d| written(d)).collect();
    if written.is_empty() {
        return Ok(());
    }
    let own = MachineDir::new(dir);
    self_conflict(&own, &written, allow_same_mode_self)?;
    for other in crate::mac::siblings(dir) {
        if !other.join("machine.toml").try_exists().unwrap_or(true) {
            continue;
        }
        match sibling_conflict(&own, &written, &MachineDir::new(&other)) {
            Ok(None) => (),
            Ok(Some(error)) => return Err(error),
            Err(error) => eprintln!(
                "origami: did not check whether {} shares a disk image: {error}",
                other.display()
            ),
        }
    }
    Ok(())
}

fn written(drive: &Drive) -> bool {
    drive.kind == "disk" && !drive.read_only && !drive.image.is_empty()
}

fn self_conflict(dir: &MachineDir, drives: &[&Drive], allow_same_mode: bool) -> Result<()> {
    for (i, first) in drives.iter().enumerate() {
        let image = dir.resolve(&first.image);
        for second in &drives[i + 1..] {
            if allow_same_mode && first.overlay == second.overlay {
                continue;
            }
            if same_file(&image, &dir.resolve(&second.image)) {
                return Err(format!(
                    "{} is attached more than once to this machine ({} and {}); \
                     detach one of them first",
                    image.display(),
                    first.name,
                    second.name
                )
                .into());
            }
        }
    }
    Ok(())
}

fn busy(message: String) -> crate::Error {
    Kinded::new(Kind::Busy, message).into()
}

fn sibling_conflict(
    dir: &MachineDir,
    drives: &[&Drive],
    other: &MachineDir,
) -> Result<Option<crate::Error>> {
    let file = read_machine(other.path())?;
    let running = control::is_locked(other.path())?;
    for drive in drives {
        let image = dir.resolve(&drive.image);
        for theirs in file.drive.iter().filter(|d| written(d)) {
            let their_image = other.resolve(&theirs.image);
            if !same_file(&image, &their_image) {
                continue;
            }
            if let Some(error) = pair_conflict(dir, drive, &image, other, theirs, running)? {
                return Ok(Some(error));
            }
        }
    }
    Ok(None)
}

fn pair_conflict(
    dir: &MachineDir,
    drive: &Drive,
    image: &Path,
    other: &MachineDir,
    theirs: &Drive,
    running: bool,
) -> Result<Option<crate::Error>> {
    let (img, other_dir) = (image.display(), other.path().display());
    if drive.overlay && theirs.overlay {
        if running && !has_private_overlay(other, theirs)? && has_beside(image) {
            return Ok(Some(busy(format!(
                "{other_dir} is running and writes beside {img}; stop that machine first"
            ))));
        }
        return Ok(None);
    }
    if drive.overlay && !theirs.overlay {
        if running {
            return Ok(Some(busy(format!(
                "{other_dir} is running and writes to {img}, which this machine has an \
                 overlay on; stop that machine first"
            ))));
        }
        let diff = with_suffix(image, ".diff.chd");
        // Without this, QEMU/iris without an own folder would append into the sibling's diff.
        if crate::is_chd(image) && diff.exists() && !has_private_overlay(dir, drive)? {
            return Ok(Some(
                format!(
                    "{} holds {other_dir}'s direct changes to {img}, which this machine's \
                     overlay cannot share; fold {other_dir} or detach the disk there first",
                    diff.display()
                )
                .into(),
            ));
        }
        return Ok(None);
    }
    if !drive.overlay && theirs.overlay {
        let message = format!(
            "{other_dir} has an overlay on {img}, and writing to the image would spoil it; \
             use an overlay here too, or detach the disk there first"
        );
        if running {
            return Ok(Some(busy(message)));
        }
        if has_writes(other, theirs)? {
            return Ok(Some(message.into()));
        }
        return Ok(None);
    }
    if running {
        return Ok(Some(busy(format!(
            "{other_dir} is running and writes to {img}; stop that machine first, or use \
             overlays on both machines"
        ))));
    }
    Ok(None)
}

fn has_beside(image: &Path) -> bool {
    with_suffix(image, ".diff.chd").exists() || with_suffix(image, ".overlay").exists()
}

fn is_empty_pending(at: &Path) -> bool {
    at.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'))
        && at.is_dir()
        && std::fs::read_dir(at).is_ok_and(|mut r| r.next().is_none())
}

fn has_private_overlay(dir: &MachineDir, drive: &Drive) -> Result<bool> {
    let qemu = dir
        .guest_writes("overlays", &[], drive)
        .into_iter()
        .any(|at| !is_empty_pending(&at));
    let iris_chd = dir
        .guest_writes("iris-overlays", &[], drive)
        .into_iter()
        .any(|at| !is_empty_pending(&at));
    let iris_raw = !crate::iris_disk_writes(dir.path(), drive)?.is_empty();
    Ok(qemu || iris_chd || iris_raw)
}

/// Whether any engine has saved guest writes over the image of `drive`.
fn has_writes(dir: &MachineDir, drive: &Drive) -> Result<bool> {
    let qemu_writes = dir
        .guest_writes("overlays", &[], drive)
        .into_iter()
        .any(|at| !is_empty_pending(&at) && !crate::is_empty_overlay(&at.join("disk.qcow2")));
    let iris_chd_writes = dir
        .guest_writes("iris-overlays", &[], drive)
        .into_iter()
        .any(|at| at.join("diff.chd").exists() || at.join("ready").exists());
    let iris_raw_writes = !crate::iris_disk_writes(dir.path(), drive)?.is_empty();
    let legacy_beside = drive.overlay
        && !has_private_overlay(dir, drive)?
        && has_beside(&dir.resolve(&drive.image));
    Ok(qemu_writes || iris_chd_writes || iris_raw_writes || legacy_beside)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{write_machine, MachineFile};

    fn machine_with_drives(dir: &Path, drives: Vec<Drive>) {
        std::fs::create_dir_all(dir).unwrap();
        let mut file = MachineFile::parse(
            "format = 5\n[engine]\nid = \"qemu\"\n[machine]\nmodel = \"origin200\"\n\
             nodes = 1\ncpus_per_node = 1\nmemory_per_node = \"256MiB\"\n",
        )
        .unwrap();
        file.drive = drives;
        write_machine(dir, &file).unwrap();
    }

    fn disk(name: &str, target: u32, image: &Path, overlay: bool) -> Drive {
        Drive {
            name: name.into(),
            kind: "disk".into(),
            bus: 0,
            target,
            image: image.to_string_lossy().into_owned(),
            read_only: false,
            overlay,
            vendor: None,
            product: None,
            serial: None,
            vendor_specific: None,
            ready_login: None,
        }
    }

    fn nonempty_qcow2(dir: &Path, drive: &Drive) {
        let folder = dir.join("state/overlays").join(crate::sha256_hex(
            format!("{}:{}", drive.bus, drive.target).as_bytes(),
        ));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("disk.qcow2"), b"non-empty-placeholder").unwrap();
    }

    #[test]
    fn two_overlay_siblings_both_start_concurrently() {
        let root = tempfile::tempdir().unwrap();
        let image = root.path().join("shared.chd");
        std::fs::write(&image, b"chd").unwrap();
        let a = root.path().join("a");
        let b = root.path().join("b");
        let d_a = disk("disk1", 1, &image, true);
        let d_b = disk("disk1", 1, &image, true);
        machine_with_drives(&a, vec![d_a.clone()]);
        machine_with_drives(&b, vec![d_b.clone()]);

        let _lock_a = control::lock_for_edit(&a, "running").unwrap();
        refuse_conflicts(&b, std::slice::from_ref(&d_b)).unwrap();
        nonempty_qcow2(&b, &d_b);
        refuse_conflicts(&a, std::slice::from_ref(&d_a)).unwrap();
    }

    #[test]
    fn direct_sibling_refuses_when_overlay_sibling_has_writes_or_runs() {
        let root = tempfile::tempdir().unwrap();
        let image = root.path().join("shared.chd");
        std::fs::write(&image, b"chd").unwrap();
        let a = root.path().join("a");
        let b = root.path().join("b");
        let d_a = disk("disk1", 1, &image, true);
        let d_b = disk("disk1", 1, &image, false);
        machine_with_drives(&a, vec![d_a.clone()]);
        machine_with_drives(&b, vec![d_b.clone()]);

        // Stopped with no writes yet: direct start succeeds.
        refuse_conflicts(&b, std::slice::from_ref(&d_b)).unwrap();

        // Running overlay: direct refuses with Busy.
        {
            let _lock_a = control::lock_for_edit(&a, "running").unwrap();
            let err = refuse_conflicts(&b, std::slice::from_ref(&d_b)).unwrap_err();
            assert_eq!(Kinded::kind_of(err.as_ref()), Some(Kind::Busy));
            assert!(err.to_string().contains("has an overlay on"), "{err}");
        }

        // Stopped with saved iris CHD writes: direct still refuses.
        let iris_dir = a
            .join("state/iris-overlays")
            .join(crate::sha256_hex(b"0:1"));
        std::fs::create_dir_all(&iris_dir).unwrap();
        std::fs::write(iris_dir.join("diff.chd"), b"writes").unwrap();
        let err = refuse_conflicts(&b, std::slice::from_ref(&d_b)).unwrap_err();
        assert!(err.to_string().contains("has an overlay on"), "{err}");

        // Stopped with empty QEMU overlay does not block direct writes.
        std::fs::remove_dir_all(&iris_dir).unwrap();
        let qemu_dir = a.join("state/overlays").join(crate::sha256_hex(b"0:1"));
        std::fs::create_dir_all(&qemu_dir).unwrap();
        let mut empty_qcow2 = vec![0u8; 4096];
        empty_qcow2[..4].copy_from_slice(b"QFI\xfb");
        empty_qcow2[4..8].copy_from_slice(&3u32.to_be_bytes());
        empty_qcow2[20..24].copy_from_slice(&12u32.to_be_bytes());
        empty_qcow2[24..32].copy_from_slice(&512u64.to_be_bytes());
        empty_qcow2[36..40].copy_from_slice(&1u32.to_be_bytes());
        empty_qcow2[40..48].copy_from_slice(&512u64.to_be_bytes());
        std::fs::write(qemu_dir.join("disk.qcow2"), empty_qcow2).unwrap();
        refuse_conflicts(&b, std::slice::from_ref(&d_b)).unwrap();

        // Stopped with non-empty QEMU overlay refuses direct writes.
        nonempty_qcow2(&a, &d_a);
        assert!(refuse_conflicts(&b, std::slice::from_ref(&d_b)).is_err());
    }

    #[test]
    fn overlay_sibling_refuses_while_direct_sibling_runs_or_left_chd_diff() {
        let root = tempfile::tempdir().unwrap();
        let image = root.path().join("shared.chd");
        std::fs::write(&image, b"chd").unwrap();
        let a = root.path().join("a");
        let b = root.path().join("b");
        let d_a = disk("disk1", 1, &image, true);
        let d_b = disk("disk1", 1, &image, false);
        machine_with_drives(&a, vec![d_a.clone()]);
        machine_with_drives(&b, vec![d_b]);

        {
            let _lock_b = control::lock_for_edit(&b, "running").unwrap();
            let err = refuse_conflicts(&a, std::slice::from_ref(&d_a)).unwrap_err();
            assert_eq!(Kinded::kind_of(err.as_ref()), Some(Kind::Busy));
            assert!(
                err.to_string().contains("is running and writes to"),
                "{err}"
            );
        }

        // Direct iris stopped and left IMAGE.diff.chd beside IMAGE.
        std::fs::write(root.path().join("shared.chd.diff.chd"), b"diff").unwrap();
        let err = refuse_conflicts(&a, std::slice::from_ref(&d_a)).unwrap_err();
        assert!(err.to_string().contains("shared.chd.diff.chd"), "{err}");
        assert!(err.to_string().contains("direct changes"), "{err}");
    }

    #[test]
    fn two_direct_siblings_run_sequentially_not_concurrently() {
        let root = tempfile::tempdir().unwrap();
        let image = root.path().join("shared.raw");
        std::fs::write(&image, b"raw").unwrap();
        let subdir = root.path().join("subdir");
        std::fs::create_dir(&subdir).unwrap();
        let dotdot_alias = subdir.join("../shared.raw");
        let a = root.path().join("a");
        let b = root.path().join("b");
        let d_a = disk("disk1", 1, &image, false);
        let d_b = disk("disk1", 1, &dotdot_alias, false);
        machine_with_drives(&a, vec![d_a]);
        machine_with_drives(&b, vec![d_b.clone()]);

        refuse_conflicts(&b, std::slice::from_ref(&d_b)).unwrap();
        {
            let _lock_a = control::lock_for_edit(&a, "running").unwrap();
            let err = refuse_conflicts(&b, std::slice::from_ref(&d_b)).unwrap_err();
            assert_eq!(Kinded::kind_of(err.as_ref()), Some(Kind::Busy));
            assert!(
                err.to_string().contains("is running and writes to"),
                "{err}"
            );
        }

        #[cfg(unix)]
        {
            let link = root.path().join("alias.raw");
            std::fs::hard_link(&image, &link).unwrap();
            let d_link = disk("disk1", 1, &link, false);
            let _lock_a = control::lock_for_edit(&a, "running").unwrap();
            let err = refuse_conflicts(&b, std::slice::from_ref(&d_link)).unwrap_err();
            assert_eq!(Kinded::kind_of(err.as_ref()), Some(Kind::Busy));
        }
    }

    #[test]
    fn same_image_attached_twice_in_one_machine_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let image = root.path().join("shared.chd");
        std::fs::write(&image, b"chd").unwrap();
        let m = root.path().join("m");
        let d1 = disk("disk1", 1, &image, true);
        let d2 = disk("disk2", 2, &image, false);
        machine_with_drives(&m, vec![d1.clone(), d2.clone()]);

        let err = refuse_conflicts(&m, &[d1.clone(), d2.clone()]).unwrap_err();
        assert!(err.to_string().contains("attached more than once"), "{err}");
        let err = refuse_attach_conflicts(&m, &[d1, d2]).unwrap_err();
        assert!(err.to_string().contains("attached more than once"), "{err}");
    }
}
