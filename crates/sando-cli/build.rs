//! Lists every file under `templates/`, for `sdo new` to carry. Most of it is
//! links into the repository's `examples/`, which cargo follows when it
//! packages the crate.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

fn main() -> io::Result<()> {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let mut files = String::from("&[\n");
    list(&root.join("templates"), "", &mut files)?;
    files.push(']');
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it"));
    fs::write(out.join("templates.rs"), files)
}

fn list(dir: &Path, under: &str, files: &mut String) -> io::Result<()> {
    println!("cargo::rerun-if-changed={}", dir.display());
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().into_string().expect("a UTF-8 name");
        // What a file manager leaves, such as .DS_Store.
        if name.starts_with('.') {
            continue;
        }
        let (path, name) = (entry.path(), format!("{under}{name}"));
        if path.is_dir() {
            list(&path, &format!("{name}/"), files)?;
        } else {
            println!("cargo::rerun-if-changed={}", path.display());
            writeln!(files, "({name:?}, include_bytes!({path:?})),").expect("writing to a string");
        }
    }
    Ok(())
}
