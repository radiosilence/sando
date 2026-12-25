//! What an empty file becomes: a page at the address of its name, with a
//! template.
//!
//! The sites that `sdo new` writes have a `Layout` in `__root.rs`, made with
//! `Layout::of(page, context)`, and `__root/layout.html`, which draws it around
//! a page's blocks. A page of a site that has both starts out in it. Any other
//! starts as a document of its own.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use syn::{Item, Visibility};

use super::name::{ENDING, Name};

pub struct Starter {
    pub page: String,
    /// The template and where it goes, unless there is one.
    pub template: Option<(PathBuf, String)>,
}

/// The names that a page brings in, which its own cannot be.
const TAKEN: [&str; 7] = [
    "Page",
    "State",
    "Result",
    "Context",
    "Layout",
    "Translate",
    "Translator",
];

/// Writes the page of `name`, in the directory of routes at `dir`. `around` is
/// the text of `__root.rs`, and `is_drawn` says whether a page has a template
/// already, as one does that was moved away and left its template behind.
pub fn write(
    dir: &Path,
    name: &Name,
    around: Option<&str>,
    is_drawn: impl Fn(&str) -> bool,
) -> Starter {
    let package = dir.ancestors().find(|dir| dir.join("Cargo.toml").is_file());
    let templates = package.map(|package| package.join(templates(package)));
    let folder = name.path.trim_end_matches(ENDING);
    let layout = templates
        .as_ref()
        .and_then(|dir| std::fs::read_to_string(dir.join("__root/layout.html")).ok());
    let site = around.and_then(Site::read);
    let blocks = layout.as_deref().map(blocks).unwrap_or_default();
    let main = ["main", "content", "body"]
        .into_iter()
        .find(|name| blocks.contains(name));

    let drawn = site.zip(main);
    let root = package.and_then(|package| module(package, dir));
    let root = root.unwrap_or_else(|| "super".to_owned() + &"::super".repeat(name.module.len()));
    let template = match drawn {
        Some((_, main)) => {
            let title = if blocks.contains(&"title") {
                format!("{{% block title %}}{}{{% endblock %}}\n", name.address)
            } else {
                String::new()
            };
            format!(
                "{{% extends \"__root/layout.html\" %}}\n{title}{{% block {main} %}}\n  \
                 <h1>{}</h1>\n{{% endblock %}}\n",
                name.address
            )
        }
        None => alone(&name.address),
    };
    let mut view = format!("{folder}/page.html");
    let mut nth = 1;
    while is_drawn(&view) {
        nth += 1;
        view = format!("{folder}/page-{nth}.html");
    }
    let at = templates.map(|dir| dir.join(&view));
    Starter {
        page: page(name, &view, &root, drawn.map(|(site, _)| site)),
        template: at.filter(|at| !at.exists()).map(|at| (at, template)),
    }
}

/// What `__root.rs` has for a page.
#[derive(Clone, Copy)]
struct Site {
    /// Whether its layout knows the page's language.
    translates: bool,
}

impl Site {
    /// None unless a page can be drawn in its `Layout`, from its `Context`.
    fn read(text: &str) -> Option<Self> {
        let file = syn::parse_file(text).ok()?;
        let (found, _) = super::scan::read(text).ok()?;
        let is_layout =
            |ty: &syn::Type| matches!(ty, syn::Type::Path(ty) if ty.path.is_ident("Layout"));
        let methods = file.items.iter().filter_map(|item| match item {
            Item::Impl(item) if item.trait_.is_none() && is_layout(&item.self_ty) => {
                Some(&item.items)
            }
            _ => None,
        });
        let open: Vec<_> = methods
            .flatten()
            .filter_map(|item| match item {
                syn::ImplItem::Fn(item) if !matches!(item.vis, Visibility::Inherited) => {
                    Some(&item.sig)
                }
                _ => None,
            })
            .collect();
        let has = |name: &str, inputs: usize| {
            open.iter()
                .any(|sig| sig.ident == name && sig.inputs.len() == inputs)
        };
        (found.context && has("of", 2)).then(|| Self {
            translates: has("translator", 1),
        })
    }
}

fn page(name: &Name, template: &str, root: &str, site: Option<Site>) -> String {
    let address = &name.address;
    let page = named(address);
    let view = format!("{page}View");
    let params: Vec<_> = address
        .split('/')
        .filter_map(|segment| segment.strip_prefix('{')?.strip_suffix('}'))
        .map(|name| name.trim_start_matches('*'))
        .collect();
    let fields = if params.is_empty() {
        ";".to_owned()
    } else {
        let fields = params.iter().map(|name| format!("    {name}: String,\n"));
        format!(" {{\n{}}}", fields.collect::<String>())
    };
    let Some(site) = site else {
        return format!(
            r#"use askamastar::{{Page, get, view}};
use axum::response::Result;

#[get("{address}")]
pub struct {page}{fields}

#[view("{template}")]
pub struct {view};

impl Page for {page} {{
    type Cx = ();
    type View = {view};

    async fn load(&self, (): &()) -> Result<{view}> {{
        Ok({view})
    }}
}}
"#
        );
    };
    let (gettext, translate) = if site.translates {
        (
            "use askama_gettext::{Translate, Translator};\n",
            format!(
                r"
impl Translate for {view} {{
    fn translator(&self) -> Translator<'_> {{
        self.layout.translator()
    }}
}}
"
            ),
        )
    } else {
        ("", String::new())
    };
    format!(
        r#"{gettext}use askamastar::{{Page, get, view}};
use axum::extract::State;
use axum::response::Result;

use {root}::__root::{{Context, Layout}};

#[get("{address}")]
pub struct {page}{fields}

#[view("{template}")]
pub struct {view} {{
    layout: Layout,
}}

impl Page for {page} {{
    type Cx = State<Context>;
    type View = {view};

    async fn load(&self, cx: &State<Context>) -> Result<{view}> {{
        let layout = Layout::of(self, cx);
        Ok({view} {{ layout }})
    }}
}}
{translate}"#
    )
}

/// A document with nothing around it.
fn alone(address: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>{address}</title>
    {{{{ askamastar::head() }}}}
  </head>
  <body{{{{ askamastar::body() }}}}>
    <h1>{address}</h1>
  </body>
</html>
"#
    )
}

/// The name of the page at `address`: `About` at `/about`, `BooksSlug` at
/// `/books/{slug}`.
fn named(address: &str) -> String {
    let segments: Vec<_> = address.split('/').filter(|s| !s.is_empty()).collect();
    let fixed = segments.iter().rposition(|s| !s.starts_with('{'));
    let mut name = String::new();
    for segment in &segments[fixed.unwrap_or_default()..] {
        let words = segment.split(|c: char| !c.is_ascii_alphanumeric());
        for word in words {
            let (first, rest) = word.split_at(word.len().min(1));
            name.push_str(&first.to_ascii_uppercase());
            name.push_str(rest);
        }
    }
    if name.is_empty() {
        return "Index".to_owned();
    }
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert_str(0, "Page");
    }
    if TAKEN.contains(&&*name) {
        name.push_str("Page");
    }
    name
}

/// The path that names the module of the routes from anywhere in the crate, if
/// it is where cargo looks for one.
fn module(package: &Path, dir: &Path) -> Option<String> {
    let below = dir.strip_prefix(package.join("src")).ok()?;
    let names: Vec<_> = below
        .iter()
        .map(|name| name.to_str())
        .collect::<Option<_>>()?;
    Some(format!("crate::{}", names.join("::")))
}

/// Where askama looks for the package's templates.
fn templates(package: &Path) -> String {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Askama {
        general: General,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct General {
        dirs: Vec<String>,
    }
    std::fs::read_to_string(package.join("askama.toml"))
        .ok()
        .and_then(|text| toml::from_str::<Askama>(&text).ok())
        .and_then(|askama| askama.general.dirs.into_iter().next())
        .unwrap_or_else(|| "templates".to_owned())
}

/// The names of a template's blocks.
fn blocks(template: &str) -> Vec<&str> {
    template
        .split("{%")
        .skip(1)
        .filter_map(|tag| {
            let tag = tag.trim_start_matches(['-', '~', '+']).trim_start();
            let name = tag.strip_prefix("block")?.split_whitespace().next()?;
            Some(name.trim_end_matches(['-', '~', '+']))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_named_for_the_end_of_its_address() {
        for (address, name) in [
            ("/", "Index"),
            ("/about", "About"),
            ("/sign-out", "SignOut"),
            ("/books/{slug}", "BooksSlug"),
            ("/books/{slug}/edit", "Edit"),
            ("/{name}", "Name"),
            ("/files/{*splat}", "FilesSplat"),
            ("/404", "Page404"),
            ("/state", "StatePage"),
            ("/robots.txt", "RobotsTxt"),
        ] {
            assert_eq!(named(address), name, "{address}");
        }
    }

    #[test]
    fn a_layout_s_blocks_are_found() {
        let layout = "{% block title %}{% endblock %}{%- block main -%}{% endblock %}";
        assert_eq!(blocks(layout), ["title", "main"]);
    }
}
