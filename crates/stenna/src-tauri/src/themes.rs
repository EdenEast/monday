//! The user's own themes and CSS snippets, as Obsidian keeps them: plain
//! files in the data folder, edited in any text editor.
//!
//! ```text
//! <root>/themes/<name>/theme.css
//! <root>/themes/<name>/manifest.json   optional; names the author
//! <root>/snippets/<name>.css
//! ```
//!
//! The themes that come with Stenna belong to the page (`src/themes.ts`).
//! Which theme and snippets are in use is a preference of the page too, so
//! this only reads the files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
#[cfg(test)]
use ts_rs::TS;

/// Everything in the themes and snippets folders that can be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct UserCss {
    pub themes: Vec<UserTheme>,
    pub snippets: Vec<Snippet>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct UserTheme {
    /// Its folder's name.
    pub name: String,
    pub author: Option<String>,
    pub css: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub struct Snippet {
    /// Its file's name, without `.css`.
    pub name: String,
    pub css: String,
}

/// The folders the window can ask to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum CssFolder {
    Themes,
    Snippets,
}

impl CssFolder {
    pub fn path(self, root: &Path) -> PathBuf {
        root.join(match self {
            Self::Themes => "themes",
            Self::Snippets => "snippets",
        })
    }
}

/// Reads both folders. A file that cannot be read is logged and left out, so
/// one bad file never hides the others.
pub fn read(root: &Path) -> UserCss {
    let mut themes: Vec<_> = entries(&CssFolder::Themes.path(root))
        .into_iter()
        // File managers leave files of their own here, such as `desktop.ini`.
        .filter(|entry| entry.is_dir())
        .filter_map(|folder| {
            Some(UserTheme {
                css: css(&folder.join("theme.css"))?,
                name: folder.file_name()?.to_str()?.to_owned(),
                author: author(&folder.join("manifest.json")),
            })
        })
        .collect();
    themes.sort_by_key(|theme| theme.name.to_lowercase());
    let mut snippets: Vec<_> = entries(&CssFolder::Snippets.path(root))
        .into_iter()
        .filter(|file| file.extension().is_some_and(|ext| ext == "css"))
        .filter_map(|file| {
            Some(Snippet {
                css: css(&file)?,
                name: file.file_stem()?.to_str()?.to_owned(),
            })
        })
        .collect();
    snippets.sort_by_key(|snippet| snippet.name.to_lowercase());
    UserCss { themes, snippets }
}

/// Writes `css` as a new theme to edit, named after the theme it starts
/// from. Never replaces a theme. Returns the new theme's name.
pub fn copy(root: &Path, from: &str, css: &str) -> io::Result<String> {
    // The name comes from the window, so it must stay one folder's name.
    if from.is_empty() || from.contains(['/', '\\', ':']) {
        return Err(io::Error::other("That is not a theme's name."));
    }
    let themes = CssFolder::Themes.path(root);
    fs::create_dir_all(&themes)?;
    for number in 1.. {
        let name = match number {
            1 => format!("My {from}"),
            _ => format!("My {from} {number}"),
        };
        let folder = themes.join(&name);
        match fs::create_dir(&folder) {
            Ok(()) => {
                let manifest = serde_json::json!({ "name": name, "version": "1.0.0" });
                fs::write(folder.join("manifest.json"), format!("{manifest:#}\n"))?;
                fs::write(folder.join("theme.css"), css)?;
                return Ok(name);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!("some number is free")
}

/// Shows a folder in the system's file manager, making it first if needed.
/// Does not wait for the file manager.
#[cfg(desktop)]
pub fn open(folder: &Path) -> io::Result<()> {
    const FILE_MANAGER: &str = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    fs::create_dir_all(folder)?;
    let mut child = stenna_core::process::command(FILE_MANAGER)
        .arg(folder)
        .spawn()?;
    std::thread::Builder::new()
        .name("file-manager".into())
        .spawn(move || drop(child.wait()))?;
    Ok(())
}

/// What is in a folder. Empty if there is no such folder yet.
fn entries(folder: &Path) -> Vec<PathBuf> {
    match fs::read_dir(folder) {
        Ok(entries) => entries.flatten().map(|entry| entry.path()).collect(),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                log::warn!("could not read {}: {error}", folder.display());
            }
            Vec::new()
        }
    }
}

/// A file's bytes, without the byte order mark some Windows editors add,
/// which would spoil the first rule. A file that is not there is not worth a
/// warning, since this is read again and again.
fn bytes(file: &Path) -> Option<Vec<u8>> {
    match fs::read(file) {
        Ok(mut bytes) => {
            if bytes.starts_with(b"\xEF\xBB\xBF") {
                bytes.drain(..3);
            }
            Some(bytes)
        }
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                log::warn!("could not read {}: {error}", file.display());
            }
            None
        }
    }
}

fn css(file: &Path) -> Option<String> {
    // A stray byte from another encoding should not lose the whole theme.
    bytes(file).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn author(manifest: &Path) -> Option<String> {
    #[derive(Deserialize)]
    struct Manifest {
        author: Option<String>,
    }
    let manifest: Manifest = serde_json::from_slice(&bytes(manifest)?).ok()?;
    manifest.author
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, file: &str, text: &str) {
        let file = root.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn reads_themes_and_snippets_and_leaves_out_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put(root, "themes/Moss/theme.css", ".theme-dark {}");
        put(root, "themes/Moss/manifest.json", r#"{"author":"Ada"}"#);
        put(root, "themes/ash/theme.css", "body {}");
        put(root, "themes/ash/manifest.json", "not json");
        put(root, "themes/No css/manifest.json", "{}");
        put(root, "snippets/wide.css", ".note-doc {}");
        put(root, "themes/desktop.ini", "[.ShellClassInfo]");
        put(root, "snippets/readme.txt", "hello");

        let found = read(root);
        let theme = |name: &str, author: Option<&str>, css: &str| UserTheme {
            name: name.into(),
            author: author.map(Into::into),
            css: css.into(),
        };
        assert_eq!(
            found.themes,
            [
                theme("ash", None, "body {}"),
                theme("Moss", Some("Ada"), ".theme-dark {}"),
            ]
        );
        let wide = Snippet {
            name: "wide".into(),
            css: ".note-doc {}".into(),
        };
        assert_eq!(found.snippets, [wide]);
    }

    #[test]
    fn a_byte_order_mark_does_not_spoil_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put(root, "themes/Moss/theme.css", "\u{feff}.theme-dark {}");
        put(
            root,
            "themes/Moss/manifest.json",
            "\u{feff}{\"author\":\"Ada\"}",
        );
        put(root, "snippets/wide.css", "\u{feff}.note-doc {}");
        let found = read(root);
        assert_eq!(found.themes[0].css, ".theme-dark {}");
        assert_eq!(found.themes[0].author.as_deref(), Some("Ada"));
        assert_eq!(found.snippets[0].css, ".note-doc {}");
    }

    #[test]
    fn no_folders_means_no_themes() {
        let dir = tempfile::tempdir().unwrap();
        let nothing = UserCss {
            themes: Vec::new(),
            snippets: Vec::new(),
        };
        assert_eq!(read(dir.path()), nothing);
    }

    #[test]
    fn a_copy_never_replaces_a_theme() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(copy(dir.path(), "Nord", "one").unwrap(), "My Nord");
        assert_eq!(copy(dir.path(), "Nord", "two").unwrap(), "My Nord 2");
        let css: Vec<_> = read(dir.path()).themes.into_iter().map(|t| t.css).collect();
        assert_eq!(css, ["one", "two"]);
    }

    #[test]
    fn a_copy_stays_in_the_themes_folder() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["", "a/../../escape", r"a\..\..\escape", "C:escape"] {
            assert!(copy(dir.path(), name, "").is_err(), "{name:?}");
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
