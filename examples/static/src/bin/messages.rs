//! Extracts the messages in `templates/` into every locale's catalogue.
//! `sdo dev` runs it whenever a template changes, as the `messages` step in
//! `Sando.toml`. A language is added there, with an empty catalogue that this
//! then fills in.

use std::io;
use std::path::{Path, PathBuf};

use anyhow::Context;
use askama_gettext::{Syntax, extract, merge};

use static_example::{LOCALES, SOURCE};

fn main() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    templates(&root.join("templates"), &mut files)?;
    files.sort();

    let mut messages = Vec::new();
    for path in &files {
        // Relative, so a `#:` reference reads the same on every machine.
        let relative = path.strip_prefix(root).unwrap_or(path);
        let source = std::fs::read_to_string(path)?;
        messages.extend(
            extract::from_str(&source, &relative.to_string_lossy(), &Syntax::default())
                .with_context(|| format!("extracting from {}", relative.display()))?,
        );
    }

    for locale in LOCALES {
        let path = root.join("locales").join(locale.code).join("messages.po");
        if std::fs::metadata(&path)?.len() == 0 {
            std::fs::remove_file(&path)?;
            merge::create_catalog(&path, locale.code)?;
        }
        let summary = merge::into_catalog(&path, locale.code, &messages)
            .with_context(|| format!("merging into {}", path.display()))?;
        for (was, is) in &summary.reworded {
            println!(
                "{}: {was:?} is now {is:?}, its translation flagged fuzzy",
                locale.code
            );
        }
        for id in &summary.removed {
            println!("{}: {id:?} removed", locale.code);
        }
        if summary.untranslated > 0 && locale.code != SOURCE {
            println!("{}: {} untranslated", locale.code, summary.untranslated);
        }
    }
    Ok(())
}

/// Every template in `dir`, and in the directories it holds.
fn templates(dir: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            templates(&path, found)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == "html")
        {
            found.push(path);
        }
    }
    Ok(())
}
