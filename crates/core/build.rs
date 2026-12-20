//! Puts transcribe.cpp's shared libraries next to what cargo builds on Linux,
//! Android and macOS. On Linux and macOS, programs look for them in their own
//! folder (see `.cargo/config.toml`). On Windows transcribe.cpp's own build script copies
//! its DLLs there. On Linux and Android this also gathers them in
//! `<profile>/transcribe-libs`, which Linux packaging and Android Gradle/adb
//! recipes copy from.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    // On macOS the code for each kind of processor is a `.so` as well.
    let kinds: &[&str] = match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("linux" | "android") => &[".so"],
        Ok("macos") => &[".so", ".dylib"],
        _ => return Ok(()),
    };
    // `<profile>/build/<crate>/out`: the programs go in `<profile>`, and the
    // tests in its `deps`.
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let profile = out
        .ancestors()
        .find(|dir| dir.file_name() == Some(OsStr::new("build")))
        .and_then(Path::parent)
        .expect("OUT_DIR is in the profile's build folder");
    // The libraries, and the code for each kind of processor, by file name.
    let mut libs = BTreeMap::new();
    for name in [
        "DEP_TRANSCRIBE_CPP_RUNTIME_DIR",
        "DEP_TRANSCRIBE_CPP_MODULE_DIR",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
        let Some(from) = env::var_os(name) else {
            continue;
        };
        for entry in fs::read_dir(from)? {
            let path = entry?.path();
            let Some(file) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if kinds.iter().any(|kind| file.contains(kind)) {
                libs.insert(file.to_owned(), path);
            }
        }
    }
    for (file, path) in &libs {
        for to in [profile.to_path_buf(), profile.join("deps")] {
            fs::create_dir_all(&to)?;
            copy(path, &to.join(file))?;
        }
    }
    // A Mac keeps the libraries in Monday.app, not in this folder.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        return Ok(());
    }
    // The AppImage takes this whole folder (ARCHITECTURE Deployment (Linux)),
    // so it holds each library once, under the name the loader asks for:
    // `libggml.so.1`, not also `libggml.so` and `libggml.so.1.1.0`. That is
    // the shortest numbered name, or the plain `.so` name for the CPU
    // libraries, which have no other. Emptied first, so a
    // library transcribe.cpp no longer builds does not stay in it.
    let mut chosen: BTreeMap<&str, (usize, &str)> = BTreeMap::new();
    for file in libs.keys() {
        let (stem, version) = file.split_once(".so").expect("the name has .so");
        let rank = match version.matches('.').count() {
            0 => usize::MAX,
            parts => parts,
        };
        if chosen.get(stem).is_none_or(|&(best, _)| rank < best) {
            chosen.insert(stem, (rank, file));
        }
    }
    let bundle = profile.join("transcribe-libs");
    match fs::remove_dir_all(&bundle) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    fs::create_dir_all(&bundle)?;
    for (_, file) in chosen.values() {
        copy(&libs[*file], &bundle.join(file))?;
    }
    Ok(())
}

/// Replaces `to`, rather than writing over it: a running Monday may have the
/// old one open.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let _ = fs::remove_file(to);
    fs::copy(from, to).map(drop)
}
