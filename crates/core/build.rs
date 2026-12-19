//! Puts transcribe.cpp's shared libraries next to what cargo builds on Linux.
//! The programs look for them in their own folder (see `.cargo/config.toml`).
//! On Windows transcribe.cpp's own build script copies its DLLs there.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_TRANSCRIBE").is_none()
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux")
    {
        return Ok(());
    }
    // `<profile>/build/<crate>/out`: the programs go in `<profile>`, and the
    // tests in its `deps`.
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let profile = out
        .ancestors()
        .find(|dir| dir.file_name() == Some(OsStr::new("build")))
        .and_then(Path::parent)
        .expect("OUT_DIR is in the profile's build folder");
    // The libraries, and the code for each kind of processor.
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
            let Some(file) = path.file_name() else {
                continue;
            };
            if !file.to_string_lossy().contains(".so") {
                continue;
            }
            for to in [profile.to_path_buf(), profile.join("deps")] {
                fs::create_dir_all(&to)?;
                let to = to.join(file);
                // Replaced, not written over: a running Monday may have the
                // old one open.
                let _ = fs::remove_file(&to);
                fs::copy(&path, to)?;
            }
        }
    }
    Ok(())
}
