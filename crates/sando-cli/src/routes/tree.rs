//! The module that `sdo` writes from the files of a directory of routes: each
//! file as a module, and a router with all that they have.
//!
//! A page's file is a module `__file` inside the one named for it, which has
//! what is `pub` in it, beside the modules of the page's folder. So `super` is
//! the same place in a page and in a file beside it, whether or not the page
//! has a folder. A `-` file that has a folder too is put beside its own module
//! for the same reason.
//!
//! The crates it names begin with `::`, since a page can have the name of one.
//!
//! rustfmt goes on to the files of a module only if it may format the module,
//! so that is as rustfmt leaves it: a blank line between modules keeps their
//! order. Only the router is passed over, where a line has one route.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use syn::{Attribute, Expr, Item, Lit, Meta};

use super::File;
use super::name::Kind;
use super::scan::{Answer, Method};

/// How the first line of every tree begins, by which one that somebody wrote
/// by hand is told from it.
pub const WRITTEN: &str = "//! Written by `sdo`";

/// The most columns that the code of a route takes before its address, unless
/// it is wider.
const WIDE: usize = 72;

/// A module, and those in it by name.
#[derive(Default)]
struct Node<'a> {
    /// The folder that all of its files are in or below, from the directory of
    /// routes. Its paths are from here.
    folder: Option<String>,
    file: Option<&'a File>,
    inner: BTreeMap<&'a str, Node<'a>>,
}

/// What the router has: a route, or a file's layer around some.
enum Entry<'a> {
    Route {
        method: Method,
        address: &'a str,
        call: String,
    },
    Layer {
        module: String,
        /// Whether it takes the router's state as well.
        state: bool,
        entries: Vec<Entry<'a>>,
    },
}

/// A line of the router's, with the method and the address of what it adds.
type Line<'a> = (String, Option<(Method, &'a str)>);

/// The text of the module beside the directory called `dir`.
pub fn write(dir: &str, files: &[File]) -> String {
    let mut root = Node::default();
    for file in files {
        root.add(file);
    }
    let mut out =
        format!("{WRITTEN} from the files in `{dir}/`. What is changed here is lost.\n\n");
    if files
        .iter()
        .any(|file| !file.found.routes.is_empty() || file.found.not_found)
    {
        out.push_str("use ::askamastar::RouterExt as _;\n\n");
    }
    root.modules(&mut out, dir, 0);

    let around = files.iter().find(|file| file.name.kind == Kind::Root);
    let has = |is: fn(&File) -> bool| around.is_some_and(is);
    let state = if has(|file| file.found.context) {
        "<__root::Context>"
    } else {
        ""
    };
    let layered = has(|file| file.found.layer);
    // One that is around no routes is not named.
    let mut entries = Vec::new();
    root.entries("", &mut entries);
    let of_root = has(|file| file.found.layer_state.is_some());
    let takes = if of_root || entries.iter().any(Entry::takes_state) {
        "state: &__root::Context"
    } else {
        ""
    };
    let _ = write!(
        out,
        "\n#[rustfmt::skip]\npub fn router({takes}) -> ::axum::Router{state} {{\n    "
    );
    if layered {
        out.push_str("__root::layer(");
    }
    out.push_str("::axum::Router::new()\n");
    let mut lines = Vec::new();
    list(&entries, 2, &mut lines);
    let width = lines
        .iter()
        .filter(|(_, note)| note.is_some())
        .map(|(code, _)| code.len())
        .filter(|width| *width <= WIDE)
        .max()
        .unwrap_or_default();
    for (code, note) in lines {
        let _ = match note {
            Some((method, address)) => {
                writeln!(out, "{code:width$}  // {:4} {address}", method.name())
            }
            None => writeln!(out, "{code}"),
        };
    }
    if has(|file| file.found.not_found) {
        out.push_str("        .nowhere(__root::not_found)\n");
    }
    out.push_str(match (layered, of_root) {
        (true, true) => "    , state)\n}\n",
        (true, false) => "    )\n}\n",
        (false, _) => "}\n",
    });
    out
}

impl<'a> Node<'a> {
    fn add(&mut self, file: &'a File) {
        let mut node = self;
        for part in &file.name.module {
            node = node.inner.entry(&part.name).or_default();
            node.folder = Some(match node.folder.take() {
                Some(folder) => shared(&folder, &part.folder),
                None => part.folder.clone(),
            });
        }
        node.file = Some(file);
    }

    fn folder(&self) -> &str {
        self.folder.as_deref().unwrap_or_default()
    }

    /// The modules in this one. `from` is what the paths of the outermost are
    /// from, which are beside the directory of routes and not in it.
    fn modules(&self, out: &mut String, from: &str, depth: usize) {
        let indent = "    ".repeat(depth);
        let path = |path: &str| match (from, below(path, self.folder())) {
            ("", "") => ".".to_owned(),
            ("", path) => path.to_owned(),
            (from, "") => from.to_owned(),
            (from, path) => format!("{from}/{path}"),
        };
        let around = |(name, _): &(&&str, &Node<'_>)| **name == "__root";
        let (first, rest): (Vec<_>, Vec<_>) = self.inner.iter().partition(around);
        for (at, (name, node)) in first.into_iter().chain(rest).enumerate() {
            if at > 0 {
                out.push('\n');
            }
            let mut line = |depth: usize, text: &str| {
                let _ = writeln!(out, "{}{text}", "    ".repeat(depth));
            };
            let folder = path(node.folder());
            let has_file = node.file.is_some();
            match node.file {
                Some(file) if file.name.kind == Kind::Beside => {
                    line(depth, &format!("#[path = \"{}\"]", path(&file.name.path)));
                    if node.inner.is_empty() {
                        line(depth, &format!("pub mod {name};"));
                        continue;
                    }
                    line(depth, &format!("mod _{name}_rs;\n"));
                    line(depth, &format!("#[path = \"{folder}\"]"));
                    line(depth, &format!("pub mod {name} {{"));
                    line(depth + 1, &format!("pub use super::_{name}_rs::*;"));
                }
                Some(file) => {
                    let path = below(&file.name.path, node.folder());
                    line(depth, &format!("#[path = \"{folder}\"]"));
                    line(depth, &format!("pub mod {name} {{"));
                    line(depth + 1, &format!("#[path = \"{path}\"]"));
                    line(depth + 1, "mod __file;");
                    line(depth + 1, "pub use __file::*;");
                }
                None => {
                    line(depth, &format!("#[path = \"{folder}\"]"));
                    line(depth, &format!("pub mod {name} {{"));
                }
            }
            if has_file && !node.inner.is_empty() {
                out.push('\n');
            }
            node.modules(out, "", depth + 1);
            let _ = writeln!(out, "{indent}}}");
        }
    }

    /// What this module and those in it have for the router. `module` is its
    /// path, with what separates it from a name in it.
    fn entries(&self, module: &str, into: &mut Vec<Entry<'a>>) {
        let mut entries = Vec::new();
        if let Some(file) = self.file {
            entries.extend(file.found.routes.iter().map(|route| Entry::Route {
                method: route.method,
                address: &route.address,
                call: match &route.answer {
                    Answer::Page => format!(".page::<{module}{}>()", route.name),
                    Answer::Handler(name) => format!(".handle({module}{name})"),
                },
            }));
        }
        for (name, node) in &self.inner {
            node.entries(&format!("{module}{name}::"), &mut entries);
        }
        // The layer of `__root.rs` is around everything.
        let layered = self
            .file
            .is_some_and(|file| file.found.layer && file.name.kind != Kind::Root);
        if layered && !entries.is_empty() {
            into.push(Entry::Layer {
                module: module.to_owned(),
                state: self
                    .file
                    .is_some_and(|file| file.found.layer_state.is_some()),
                entries,
            });
        } else {
            into.append(&mut entries);
        }
    }
}

impl Entry<'_> {
    /// Whether it is a layer that takes the router's state, or has one in it.
    fn takes_state(&self) -> bool {
        match self {
            Self::Route { .. } => false,
            Self::Layer { state, entries, .. } => *state || entries.iter().any(Self::takes_state),
        }
    }
}

/// The routes by address, and then those with a layer around them.
fn list<'a>(entries: &[Entry<'a>], depth: usize, lines: &mut Vec<Line<'a>>) {
    let indent = "    ".repeat(depth);
    let mut routes: Vec<_> = entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Route {
                method,
                address,
                call,
            } => Some((*address, *method, call)),
            Entry::Layer { .. } => None,
        })
        .collect();
    routes.sort_unstable();
    for (address, method, call) in routes {
        lines.push((format!("{indent}{call}"), Some((method, address))));
    }
    for entry in entries {
        if let Entry::Layer {
            module,
            state,
            entries,
        } = entry
        {
            let open = format!("{indent}.merge({module}layer(::axum::Router::new()");
            lines.push((open, None));
            list(entries, depth + 1, lines);
            let state = if *state { ", state" } else { "" };
            lines.push((format!("{indent}{state}))"), None));
        }
    }
}

/// Whether two trees say the same. rustfmt may have indented one as the site's
/// `rustfmt.toml` says.
pub fn is_same(one: &str, other: &str) -> bool {
    let text = |tree: &str| -> String { tree.split_whitespace().collect() };
    text(one) == text(other)
}

/// The files that a tree names, from the directory of routes.
pub fn named(tree: &str) -> BTreeSet<String> {
    let mut paths = Vec::new();
    // One with a mistake in it, such as a conflict from git, names nothing.
    if let Ok(tree) = syn::parse_file(tree) {
        within(&tree.items, "", &mut paths);
    }
    let from_routes = |path: &String| Some(path.split_once('/')?.1.to_owned());
    paths.iter().filter_map(from_routes).collect()
}

/// The files of `items`, whose paths are from `folder`.
fn within(items: &[Item], folder: &str, paths: &mut Vec<String>) {
    for item in items {
        let Item::Mod(item) = item else { continue };
        let Some(path) = item.attrs.iter().find_map(path) else {
            continue;
        };
        let path = match (folder, &*path) {
            ("", _) => path,
            (folder, ".") => folder.to_owned(),
            (folder, path) => format!("{folder}/{path}"),
        };
        match &item.content {
            Some((_, items)) => within(items, &path, paths),
            None => paths.push(path),
        }
    }
}

/// The text of a `#[path]`.
fn path(attr: &Attribute) -> Option<String> {
    match &attr.meta {
        Meta::NameValue(meta) if meta.path.is_ident("path") => match &meta.value {
            Expr::Lit(lit) => match &lit.lit {
                Lit::Str(path) => Some(path.value()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// The deepest folder that both are in or below.
fn shared(one: &str, other: &str) -> String {
    let both = one.split('/').zip(other.split('/'));
    let same: Vec<_> = both.take_while(|(a, b)| a == b).map(|(a, _)| a).collect();
    same.join("/")
}

/// `path` from `folder`, which it is or is below.
fn below<'a>(path: &'a str, folder: &str) -> &'a str {
    let below = path.strip_prefix(folder).unwrap_or(path);
    below.strip_prefix('/').unwrap_or(below)
}
