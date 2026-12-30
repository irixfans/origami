//! `cargo xtask universal`: the macOS app and command-line packages, each for both
//! architectures. Mach-O files are joined with `lipo`; any other file must match in both.

use crate::archive::{self, Result};
use crate::{app, cargo, lock, notices, root, run, target_dir};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Mach-O thin files, either byte order and width. A fat file is not one:
/// there is nothing to join.
fn is_thin_macho(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some([0xcf, 0xfa, 0xed, 0xfe] | [0xce, 0xfa, 0xed, 0xfe])
    )
}

/// Signs a Mach-O file or bundle ad hoc, since `lipo` drops signatures and
/// Apple silicon refuses unsigned code. `build/sign/macos-sign.sh` replaces it.
fn sign(path: &Path) -> Result<()> {
    let mut codesign = Command::new("codesign");
    codesign
        .args(["--force", "--deep", "--sign", "-"])
        .arg(path);
    run(codesign)
}

/// Joins the trees `a` (arm64) and `b` (x86_64) into `out`, returning the
/// Mach-O files it wrote.
fn merge(a: &Path, b: &Path, out: &Path) -> Result<Vec<PathBuf>> {
    let mut joined = Vec::new();
    // Each build's seal differs and `sign` makes a new one for the joined bundle.
    let sealed = |rel: &PathBuf| rel.components().any(|c| c.as_os_str() == "_CodeSignature");
    let in_b: Vec<_> = archive::list(b)?
        .into_iter()
        .filter(|r| !sealed(r))
        .collect();
    let in_a: Vec<_> = archive::list(a)?
        .into_iter()
        .filter(|r| !sealed(r))
        .collect();
    if let Some(extra) = in_b.iter().find(|rel| !in_a.contains(rel)) {
        return Err(format!("{} is only in the x86_64 package", extra.display()).into());
    }
    fs::create_dir_all(out)?;
    for rel in in_a {
        let (pa, pb, po) = (a.join(&rel), b.join(&rel), out.join(&rel));
        if pa.is_dir() {
            fs::create_dir_all(&po)?;
            continue;
        }
        if !pb.is_file() {
            return Err(format!("{} is only in the arm64 package", rel.display()).into());
        }
        let (bytes_a, bytes_b) = (fs::read(&pa)?, fs::read(&pb)?);
        if bytes_a == bytes_b {
            archive::copy_file(&pa, &po)?;
        } else if is_thin_macho(&bytes_a) && is_thin_macho(&bytes_b) {
            if let Some(parent) = po.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut lipo = Command::new("lipo");
            lipo.arg("-create")
                .arg(&pa)
                .arg(&pb)
                .arg("-output")
                .arg(&po);
            run(lipo)?;
            fs::set_permissions(&po, fs::metadata(&pa)?.permissions())?;
            joined.push(po);
        } else {
            return Err(format!(
                "{} differs between the arm64 and x86_64 packages and is not a Mach-O file",
                rel.display()
            )
            .into());
        }
    }
    Ok(joined)
}

const MACS: [(&str, &str); 2] = [
    ("macos-arm64", "aarch64-apple-darwin"),
    ("macos-x86_64", "x86_64-apple-darwin"),
];

/// Builds both architectures on this Mac and writes the two universal packages into `out`.
pub fn dist(out: &Path) -> Result<()> {
    let host = lock::host_platform()?;
    if !host.starts_with("macos") {
        return Err(format!("universal builds on a Mac, not {host}").into());
    }
    let version = crate::embed_version();
    crate::stills::run()?;

    let triple = notices::triple("macos-arm64", None);
    let base = fs::read_to_string(root().join("THIRD_PARTY_NOTICES"))?;
    let cli_notices = notices::cli(&base, triple)?;
    let app_notices = cli_notices.clone()
        + &app::app_notices(
            "Rust crates (app)",
            &["origami-ffi"],
            triple,
            &root().join("Cargo.toml"),
        )?;
    let work = target_dir().join("dist/macos-universal");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work)?;
    // One path for both architectures: a new one would rebuild the credits and all that links them.
    let shown = work.join("THIRD_PARTY_NOTICES");
    fs::write(&shown, &app_notices)?;
    app::show_in_app(&shown);
    run(cargo(&app::macos_build_args(&MACS.map(|(_, t)| t))))?;

    let mut stages = Vec::new();
    let mut apps = Vec::new();
    for (platform, target) in MACS {
        let stage = crate::lay_out(platform, None, &app_notices)?;
        let product = app::Product {
            platform,
            version: &version,
            stage: &stage,
            out,
        };
        apps.push(app::macos_bundle(&product, Some(target))?);
        // The app has its copy, so the stage is now the command-line package's.
        fs::write(stage.join(notices::FILE), &cli_notices)?;
        stages.push(stage);
    }

    let bundle = work.join("Origami.app");
    merge(&apps[0], &apps[1], &bundle)?;
    sign(&bundle)?;
    app::zip_macos(
        &bundle,
        &out.join(format!("origami-{version}-macos-universal.zip")),
    )?;

    let tree = work.join("tree");
    for file in merge(&stages[0], &stages[1], &tree)? {
        sign(&file)?;
    }
    let top = format!("origami-cli-{version}");
    let file = out.join(format!("{top}-macos-universal.tar.gz"));
    archive::pack(&tree, &top, &file)?;
    println!("{}", file.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_thin_mach_o_files_are_joined() {
        assert!(is_thin_macho(&[0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1]));
        assert!(!is_thin_macho(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2]));
        assert!(!is_thin_macho(b"#!/bin/sh\n"));
        assert!(!is_thin_macho(&[]));
    }

    #[test]
    fn equal_files_merge_and_unequal_text_is_refused() {
        let dir = std::env::temp_dir().join(format!("xtask-universal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for side in ["a", "b"] {
            fs::create_dir_all(dir.join(side).join("share")).unwrap();
            fs::write(dir.join(side).join("share/same"), b"same").unwrap();
        }
        merge(&dir.join("a"), &dir.join("b"), &dir.join("ok")).unwrap();
        assert_eq!(fs::read(dir.join("ok/share/same")).unwrap(), b"same");
        fs::write(dir.join("b/share/same"), b"other").unwrap();
        let error = merge(&dir.join("a"), &dir.join("b"), &dir.join("bad"))
            .unwrap_err()
            .to_string();
        let path = Path::new("share").join("same").display().to_string();
        assert!(
            error.contains(&path) && error.contains("not a Mach-O"),
            "{error}"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
