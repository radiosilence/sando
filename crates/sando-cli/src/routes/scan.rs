//! What a file of routes has: its addresses and what answers at each.
//!
//! An address is a struct with askamastar's `#[get]` or `#[post]`. A page
//! answers at one if the struct has `impl Page`, and a handler if it is a
//! `pub async fn` that takes the struct as its first or last argument, which is
//! what askamastar's `handle` asks of it. Both are looked for in the struct's
//! own file.

use std::ops::Range;

use proc_macro2::{Span, TokenStream};
use syn::{
    Attribute, FnArg, Ident, Item, ItemFn, ItemMod, ItemStruct, LitStr, Type, UseTree, Visibility,
};

#[derive(Debug, Default)]
pub struct Found {
    pub routes: Vec<Route>,
    /// Whether it has a `layer`, for what is in it and in its folder.
    pub layer: bool,
    /// The line of a `layer` that takes the router's state as well.
    pub layer_state: Option<usize>,
    /// Whether it says what the router's state is, as `__root.rs` does.
    pub context: bool,
    /// Whether it has a `not_found`, for an address that nothing is at.
    pub not_found: bool,
    /// The line of a `not_found` that no other module can name.
    pub hidden_not_found: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub method: Method,
    pub address: String,
    /// Where the address is written, with its quotes.
    pub at: Range<usize>,
    pub line: usize,
    /// The struct's name.
    pub name: String,
    pub answer: Answer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Method {
    Get,
    Post,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Page,
    /// The handler's name.
    Handler(String),
}

/// Something wrong at a line of the file.
#[derive(Debug, PartialEq, Eq)]
pub struct Wrong {
    pub line: usize,
    pub why: String,
}

/// Reads a file's text. What does not parse is `Err`; what parses and is wrong
/// is returned beside what is not.
pub fn read(text: &str) -> Result<(Found, Vec<Wrong>), Wrong> {
    let file = syn::parse_file(text).map_err(|error| Wrong {
        line: line(error.span()),
        why: error.to_string(),
    })?;
    let mut found = Found::default();
    let mut wrong = Vec::new();
    for item in &file.items {
        match item {
            Item::Struct(item) => {
                found.context |= is_open(&item.vis) && item.ident == "Context";
                let Some((method, address)) = route(item) else {
                    continue;
                };
                let line = line(address.span());
                match answer(item, &file.items) {
                    Ok(answer) => found.routes.push(Route {
                        method,
                        address: address.value(),
                        at: address.span().byte_range(),
                        line,
                        name: item.ident.to_string(),
                        answer,
                    }),
                    Err(why) => wrong.push(Wrong { line, why }),
                }
            }
            Item::Fn(item) if item.sig.ident == "layer" => {
                found.layer |= is_open(&item.vis);
                if item.sig.inputs.len() > 1 {
                    found.layer_state = Some(line(item.sig.ident.span()));
                }
                // It may be what keeps strangers out, so it is not passed over.
                if !is_open(&item.vis) {
                    wrong.push(Wrong {
                        line: line(item.sig.ident.span()),
                        why: "`layer` has to be `pub`, for the router to have it around these \
                              routes; one that is not for that has another name"
                            .to_owned(),
                    });
                }
            }
            Item::Fn(item) if item.sig.ident == "not_found" => {
                found.not_found |= is_open(&item.vis);
                if !is_open(&item.vis) {
                    found.hidden_not_found = Some(line(item.sig.ident.span()));
                }
            }
            Item::Type(item) => found.context |= is_open(&item.vis) && item.ident == "Context",
            Item::Use(item) if is_open(&item.vis) => {
                found.context |= names(&item.tree, "Context");
                found.layer |= names(&item.tree, "layer");
                found.not_found |= names(&item.tree, "not_found");
            }
            Item::Mod(item) => inside(item, &mut wrong),
            _ => {}
        }
    }
    Ok((found, wrong))
}

/// Says of each route in a module within the file that the router has none of
/// them.
fn inside(module: &ItemMod, wrong: &mut Vec<Wrong>) {
    let tests = |attr: &Attribute| {
        attr.path().is_ident("cfg") && attr.parse_args::<Ident>().is_ok_and(|cfg| cfg == "test")
    };
    if module.attrs.iter().any(tests) {
        return;
    }
    for item in module.content.iter().flat_map(|(_, items)| items) {
        match item {
            Item::Mod(module) => inside(module, wrong),
            Item::Struct(item) => {
                if let Some((_, address)) = route(item) {
                    let why = format!(
                        "`{}` is in `mod {}`, and the router has only what is in the file itself: \
                         move it out, or into a file of its own",
                        item.ident, module.ident
                    );
                    let line = line(address.span());
                    wrong.push(Wrong { line, why });
                }
            }
            _ => {}
        }
    }
}

/// The method and the address of `item`, if it is a route.
fn route(item: &ItemStruct) -> Option<(Method, LitStr)> {
    item.attrs.iter().find_map(|attr| {
        let name = &attr.path().segments.last()?.ident;
        let method = if name == "get" {
            Method::Get
        } else if name == "post" {
            Method::Post
        } else {
            return None;
        };
        // An attribute without an address is for askamastar to refuse.
        let address = attr.parse_args_with(|input: syn::parse::ParseStream| {
            let address = input.parse()?;
            let _: TokenStream = input.parse()?;
            Ok(address)
        });
        Some((method, address.ok()?))
    })
}

fn answer(route: &ItemStruct, items: &[Item]) -> Result<Answer, String> {
    let name = &route.ident;
    let conditional = |attrs: &[Attribute]| attrs.iter().any(|attr| attr.path().is_ident("cfg"));
    if conditional(&route.attrs) {
        return Err(format!(
            "`{name}` has a `#[cfg]`, and the router names every route whatever is set: \
             put it on what the route does"
        ));
    }
    if !is_open(&route.vis) {
        return Err(format!(
            "`{name}` has to be `pub`, for the router to name it"
        ));
    }
    if items.iter().any(|item| is_page(item, name)) {
        return Ok(Answer::Page);
    }
    let handlers: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            Item::Fn(item) if item.sig.asyncness.is_some() && takes(item, name) => Some(item),
            _ => None,
        })
        .collect();
    let open: Vec<_> = handlers.iter().filter(|item| is_open(&item.vis)).collect();
    match (open.as_slice(), handlers.as_slice()) {
        ([handler], _) if conditional(&handler.attrs) => Err(format!(
            "`{}` has a `#[cfg]`, and the router names every handler whatever is set: \
             put it on what the handler does",
            handler.sig.ident
        )),
        ([handler], _) => Ok(Answer::Handler(handler.sig.ident.to_string())),
        ([first, second, ..], _) => Err(format!(
            "`{}` and `{}` both take a `{name}`, and a route has one handler: only that is `pub`",
            first.sig.ident, second.sig.ident
        )),
        ([], [handler, ..]) => Err(format!(
            "`{}` has to be `pub`, for the router to name it",
            handler.sig.ident
        )),
        ([], []) => Err(format!(
            "nothing in this file answers for `{name}`: it needs an `impl Page`, or a \
             `pub async fn` that takes a `{name}` as its first or last argument"
        )),
    }
}

/// Whether `item` is `impl Page for name`.
fn is_page(item: &Item, name: &syn::Ident) -> bool {
    let Item::Impl(item) = item else { return false };
    let Some((of, _)) = &item.trait_ else {
        return false;
    };
    of.segments.last().is_some_and(|last| last.ident == "Page") && is(&item.self_ty, name)
}

/// Whether a function's first or last argument is a `name`.
fn takes(item: &ItemFn, name: &syn::Ident) -> bool {
    let inputs = &item.sig.inputs;
    [inputs.first(), inputs.last()]
        .into_iter()
        .flatten()
        .any(|arg| matches!(arg, FnArg::Typed(arg) if is(&arg.ty, name)))
}

fn is(ty: &Type, name: &syn::Ident) -> bool {
    match ty {
        Type::Path(ty) => ty.path.segments.last().is_some_and(|s| s.ident == *name),
        _ => false,
    }
}

fn is_open(vis: &Visibility) -> bool {
    !matches!(vis, Visibility::Inherited)
}

/// Whether a `use` brings something in as `name`.
fn names(tree: &UseTree, name: &str) -> bool {
    match tree {
        UseTree::Path(path) => names(&path.tree, name),
        UseTree::Name(own) => own.ident == name,
        UseTree::Rename(rename) => rename.rename == name,
        UseTree::Group(group) => group.items.iter().any(|tree| names(tree, name)),
        UseTree::Glob(_) => false,
    }
}

fn line(span: Span) -> usize {
    span.start().line
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
use askamastar::{Page, get, post};

#[get("/books/{slug}")]
#[derive(PartialEq)]
pub struct Book { slug: String }

impl askamastar::Page for Book { type Cx = (); }

#[askamastar::get("/books/{slug}/cover")]
pub(crate) struct Cover { slug: String }

pub async fn cover(shop: Shop, Cover { slug }: Cover) -> Response { todo!() }

async fn draw(at: Cover) -> Response { todo!() }
fn title(at: Cover) -> String { todo!() }

#[post("/books/{slug}/buy")]
pub struct Buy { slug: String }

pub async fn buy(at: Buy, shop: Shop) -> Redirect { todo!() }

pub type Context = Shop;
pub fn layer(routes: Router<Context>) -> Router<Context> { routes }
pub async fn not_found() {}
"#;

    #[test]
    fn a_route_is_found_with_what_answers_at_it() {
        let (found, wrong) = read(FILE).expect("it parses");
        assert_eq!(wrong, []);
        assert!(found.layer && found.context && found.not_found);
        let read: Vec<_> = found
            .routes
            .iter()
            .map(|route| (route.method, &*route.address, &*route.name, &route.answer))
            .collect();
        let handler = |name: &str| Answer::Handler(name.to_owned());
        assert_eq!(
            read,
            [
                (Method::Get, "/books/{slug}", "Book", &Answer::Page),
                (
                    Method::Get,
                    "/books/{slug}/cover",
                    "Cover",
                    &handler("cover")
                ),
                (Method::Post, "/books/{slug}/buy", "Buy", &handler("buy")),
            ]
        );
        let first = &found.routes[0];
        assert_eq!(&FILE[first.at.clone()], r#""/books/{slug}""#);
        assert_eq!(first.line, 4);
    }

    #[test]
    fn a_context_can_be_one_from_elsewhere() {
        for text in [
            "pub use crate::Context;",
            "pub use crate::{App as Context, Other};",
            "pub struct Context;",
        ] {
            let (found, _) = read(text).expect("it parses");
            assert!(found.context, "{text}");
        }
        let (found, _) = read("use crate::Context;").expect("it parses");
        assert!(!found.context, "one that no other module can name");
    }

    #[test]
    fn a_layer_is_never_passed_over() {
        for text in [
            "pub use crate::auth::layer;",
            "pub use crate::auth::{guard as layer, other};",
            "pub(crate) fn layer(r: R) -> R { r }",
        ] {
            let (found, wrong) = read(text).expect("it parses");
            assert!(found.layer && wrong.is_empty(), "{text}: {wrong:?}");
        }
        let (found, _) = read("\npub fn layer(r: R, app: &App) -> R { r }").expect("it parses");
        assert!(found.layer && found.layer_state == Some(2));
        let (found, wrong) = read("\nfn layer(r: R) -> R { r }").expect("it parses");
        assert!(!found.layer);
        assert_eq!(wrong[0].line, 2);
        assert!(wrong[0].why.contains("`layer` has to be `pub`"));
    }

    #[test]
    fn a_route_in_a_module_of_the_file_says_so() {
        let more = "pub mod more { pub mod yet { #[get(\"/a\")] pub struct A; } }";
        let (_, wrong) = read(more).expect("it parses");
        assert!(wrong[0].why.contains("`A` is in `mod yet`"), "{wrong:?}");
        let tests = format!("#[cfg(test)] {more}");
        assert_eq!(read(&tests).expect("it parses").1, []);
    }

    #[test]
    fn a_route_that_the_router_cannot_have_says_why() {
        for (text, why) in [
            (
                "#[get(\"/a\")] pub struct A;",
                "nothing in this file answers for `A`",
            ),
            (
                "#[get(\"/a\")] struct A;\nimpl Page for A {}",
                "`A` has to be `pub`",
            ),
            (
                "#[get(\"/a\")] pub struct A;\nasync fn a(at: A) {}",
                "`a` has to be `pub`",
            ),
            (
                "#[get(\"/a\")] pub struct A;\npub async fn a(at: A) {}\npub async fn b(at: A) {}",
                "`a` and `b` both take a `A`",
            ),
            (
                "#[cfg(debug_assertions)]\n#[get(\"/a\")]\npub struct A;\nimpl Page for A {}",
                "has a `#[cfg]`",
            ),
        ] {
            let (found, wrong) = read(text).expect("it parses");
            assert!(found.routes.is_empty(), "{text}");
            let [wrong] = wrong.as_slice() else {
                panic!("{text}: {wrong:?}");
            };
            assert!(wrong.why.contains(why), "{text}: {}", wrong.why);
        }
        let unread = read("pub struct A;\npub struct {").expect_err("it does not parse");
        assert_eq!(unread.line, 2);
    }
}
