//! Extracts the messages in `templates/` into every locale's catalogue.
//! `sdo dev` runs it whenever a template changes, as the `messages` step in
//! `Sando.toml`. A language is added there, with an empty catalogue that this
//! then fills in.

use std::path::Path;

use anyhow::Context;
use askama_gettext::{Syntax, extract, merge};

use static_example::{LOCALES, SOURCE};

fn main() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files: Vec<_> = std::fs::read_dir(root.join("templates"))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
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
