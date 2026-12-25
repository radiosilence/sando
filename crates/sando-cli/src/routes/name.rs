//! What a file's name says: the address of what is in it, and the module it is.
//!
//! The names are TanStack Router's, as its physical file routes read them. A
//! folder and a `.` both separate segments, `$slug` is a parameter, `$` alone is
//! all that is left of the address, `index` is
//! the address of its folder, `route` is its folder itself, a segment in
//! parentheses or that begins with `_` is in no address, `[x]` is `x` whatever
//! it would mean, and a file or folder that begins with `-` has no address of
//! its own.

/// The ending of every file that is read.
pub const ENDING: &str = ".rs";

/// A file of the directory of routes, as far as its name goes.
#[derive(Debug, PartialEq, Eq)]
pub struct Name {
    /// From the directory of routes: `books/$slug/-by.rs`.
    pub path: String,
    pub kind: Kind,
    /// The address of its page, or of the page whose folder it is in.
    pub address: String,
    /// The module it is, from that of the routes.
    pub module: Vec<Part>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `__root.rs`: what every page has around it.
    Root,
    /// `books/$slug.rs`: what is at an address.
    Route,
    /// `_signed_in.rs`: what the pages in the folder `_signed_in` share.
    Around,
    /// `-by.rs`, or any file in a folder that begins with `-`: something that
    /// the page whose folder it is in needs.
    Beside,
}

/// A module on the way to a file, and the folder of what names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub folder: String,
}

/// What a segment of a name is.
enum Segment {
    Fixed(String),
    Param(String),
    /// All that is left of the address: `$`.
    Splat,
    /// In no address: `_signed_in` or `(shop)`.
    Pathless(String),
    Group(String),
    Index,
    Route,
}

impl Name {
    /// Reads `path`, which is from the directory of routes and ends in `.rs`.
    pub fn parse(path: &str) -> Result<Self, String> {
        let stem = path.strip_suffix(ENDING).unwrap_or(path);
        let components: Vec<_> = stem.split('/').collect();
        if components.last() == Some(&"mod") {
            return Err(
                "a file is named for its address, so a module has no `mod.rs` here".to_owned(),
            );
        }
        // From here on, nothing is part of an address.
        let named = components
            .iter()
            .position(|component| component.starts_with('-'))
            .unwrap_or(components.len());
        let is_beside = named < components.len();
        let folder = |at: usize| components[..at].join("/");

        let mut kind = Kind::Route;
        let mut address = String::new();
        let mut module = Vec::new();
        for (at, component) in components[..named].iter().enumerate() {
            let part = |name: String| Part {
                name,
                folder: folder(at),
            };
            if *component == "__root" {
                if at > 0 || named > 1 {
                    return Err(
                        "`__root` is around every page, so no page is in it or below another"
                            .to_owned(),
                    );
                }
                kind = Kind::Root;
                module.push(part("__root".to_owned()));
                continue;
            }
            let segments = segments(component)?;
            let count = segments.len();
            for (i, segment) in segments.into_iter().enumerate() {
                // `index` and `route` mean something only where a name ends.
                let ends = at + 1 == named && i + 1 == count;
                kind = Kind::Route;
                match segment.read(ends)? {
                    Segment::Fixed(text) => {
                        address.push('/');
                        address.push_str(text.strip_suffix('_').unwrap_or(&text));
                        module.push(part(identifier(&text)));
                    }
                    Segment::Param(name) => {
                        address.push_str("/{");
                        address.push_str(name.strip_suffix('_').unwrap_or(&name));
                        address.push('}');
                        module.push(part(name));
                    }
                    Segment::Splat if !ends => {
                        return Err(
                            "a `$` alone is all that is left of an address, so no page is below it"
                                .to_owned(),
                        );
                    }
                    Segment::Splat => {
                        address.push_str("/{*splat}");
                        module.push(part("splat".to_owned()));
                    }
                    Segment::Pathless(name) => {
                        kind = Kind::Around;
                        module.push(part(identifier(&name)));
                    }
                    Segment::Group(name) => {
                        if ends && !is_beside {
                            return Err(format!(
                                "`({name})` only groups files, so it has none of its own; \
                                 `_{name}.rs` is for what they share"
                            ));
                        }
                        module.push(part(identifier(&name)));
                    }
                    Segment::Index => module.push(part("index".to_owned())),
                    Segment::Route if module.is_empty() => {
                        return Err(
                            "`route.rs` is a folder's own file; the page at `/` is `index.rs`"
                                .to_owned(),
                        );
                    }
                    Segment::Route => {
                        let last = components[..at].last().unwrap_or(&"");
                        if last.starts_with('_') {
                            kind = Kind::Around;
                        }
                    }
                }
            }
        }
        for (at, component) in components.iter().enumerate().skip(named) {
            kind = Kind::Beside;
            let name = identifier(component);
            if !name.chars().any(|c| c.is_ascii_alphanumeric()) {
                return Err(format!("`{component}` is no name for a module"));
            }
            let folder = folder(at);
            module.push(Part { name, folder });
        }
        if address.is_empty() {
            address.push('/');
        }
        Ok(Self {
            path: path.to_owned(),
            kind,
            address,
            module,
        })
    }

    /// The names of its module's path.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.module.iter().map(|part| &*part.name)
    }
}

/// A segment's characters, and whether each was in square brackets, where it
/// means only itself.
struct Written(Vec<(char, bool)>);

/// The segments of a file's or a folder's name, which a `.` separates.
fn segments(component: &str) -> Result<Vec<Written>, String> {
    let mut segments = vec![Vec::new()];
    let mut escaped = false;
    for c in component.chars() {
        match c {
            '[' if !escaped => escaped = true,
            ']' if escaped => escaped = false,
            '.' if !escaped => segments.push(Vec::new()),
            _ => {
                if let Some(last) = segments.last_mut() {
                    last.push((c, escaped));
                }
            }
        }
    }
    if escaped {
        return Err("a `[` is not closed".to_owned());
    }
    if segments.iter().any(Vec::is_empty) {
        return Err("a segment of the name is empty; `[.]` is a dot in an address".to_owned());
    }
    Ok(segments.into_iter().map(Written).collect())
}

impl Written {
    fn read(&self, ends: bool) -> Result<Segment, String> {
        let text: String = self.0.iter().map(|(c, _)| c).collect();
        let plain = self.0.iter().all(|(_, escaped)| !escaped);
        let first = self.0.first().filter(|(_, escaped)| !escaped);
        let first = first.map(|(c, _)| *c);
        if ends && plain && text == "index" {
            return Ok(Segment::Index);
        }
        if ends && plain && text == "route" {
            return Ok(Segment::Route);
        }
        if let Some(name) = text.strip_prefix('$')
            && first == Some('$')
        {
            if name.is_empty() {
                return Ok(Segment::Splat);
            }
            if syn::parse_str::<syn::Ident>(name).is_err() {
                return Err(format!("`${name}` is no name for a field"));
            }
            return Ok(Segment::Param(name.to_owned()));
        }
        if first == Some('(') && text.ends_with(')') {
            let name = &text[1..text.len() - 1];
            if name.chars().any(|c| c.is_ascii_alphanumeric()) {
                return Ok(Segment::Group(name.to_owned()));
            }
        }
        if first == Some('_') {
            if !text.chars().any(|c| c.is_ascii_alphanumeric()) {
                return Err(format!("`{text}` is no name for a module"));
            }
            return Ok(Segment::Pathless(text));
        }
        let fits = |c: char| c.is_ascii_alphanumeric() || "-._~".contains(c);
        if let Some(c) = text.chars().find(|c| !fits(*c)) {
            let why = match c {
                '{' | '}' | '$' => "a parameter is a whole segment, as in `$slug`",
                _ => "an address has letters, digits, `-`, `.`, `_` and `~`",
            };
            return Err(format!("`{c}` cannot be in `{text}`: {why}"));
        }
        if !text.chars().any(|c| c.is_ascii_alphanumeric()) {
            return Err(format!("`{text}` is no name for a module"));
        }
        Ok(Segment::Fixed(text))
    }
}

/// `text` as the name of a module.
fn identifier(text: &str) -> String {
    let mut name: String = text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    name.make_ascii_lowercase();
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert(0, '_');
    }
    // A word of the language's, such as `type` or `self`.
    if name != "_" && syn::parse_str::<syn::Ident>(&name).is_err() {
        name.push('_');
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &str) -> (String, String, Kind) {
        let name = Name::parse(path).unwrap_or_else(|why| panic!("{path}: {why}"));
        let module: Vec<_> = name.module.into_iter().map(|part| part.name).collect();
        (name.address, module.join("::"), name.kind)
    }

    #[test]
    fn a_name_is_an_address_and_a_module() {
        for (path, address, module, kind) in [
            ("index.rs", "/", "index", Kind::Route),
            ("about.rs", "/about", "about", Kind::Route),
            ("books/index.rs", "/books", "books::index", Kind::Route),
            ("books.index.rs", "/books", "books::index", Kind::Route),
            ("books/route.rs", "/books", "books", Kind::Route),
            (
                "books/$slug.rs",
                "/books/{slug}",
                "books::slug",
                Kind::Route,
            ),
            (
                "books.$slug.rs",
                "/books/{slug}",
                "books::slug",
                Kind::Route,
            ),
            (
                "books_.$slug.edit.rs",
                "/books/{slug}/edit",
                "books_::slug::edit",
                Kind::Route,
            ),
            ("$.rs", "/{*splat}", "splat", Kind::Route),
            ("files/$.rs", "/files/{*splat}", "files::splat", Kind::Route),
            ("files.$.rs", "/files/{*splat}", "files::splat", Kind::Route),
            (
                "files/$/-listed.rs",
                "/files/{*splat}",
                "files::splat::_listed",
                Kind::Beside,
            ),
            ("sign-out.rs", "/sign-out", "sign_out", Kind::Route),
            ("robots[.]txt.rs", "/robots.txt", "robots_txt", Kind::Route),
            ("[index].rs", "/index", "index", Kind::Route),
            ("[_]next.rs", "/_next", "_next", Kind::Route),
            ("404.rs", "/404", "_404", Kind::Route),
            ("type.rs", "/type", "type_", Kind::Route),
            ("(shop)/cart.rs", "/cart", "shop::cart", Kind::Route),
            ("_signed_in.rs", "/", "_signed_in", Kind::Around),
            ("_signed_in/route.rs", "/", "_signed_in", Kind::Around),
            (
                "_signed_in/library.rs",
                "/library",
                "_signed_in::library",
                Kind::Route,
            ),
            (
                "library/_wide.rs",
                "/library",
                "library::_wide",
                Kind::Around,
            ),
            ("__root.rs", "/", "__root", Kind::Root),
            ("__root/-actions.rs", "/", "__root::_actions", Kind::Beside),
            ("-listed.rs", "/", "_listed", Kind::Beside),
            ("index/-actions.rs", "/", "index::_actions", Kind::Beside),
            (
                "books/$slug/-by.rs",
                "/books/{slug}",
                "books::slug::_by",
                Kind::Beside,
            ),
            (
                "library/-actions/apply.rs",
                "/library",
                "library::_actions::apply",
                Kind::Beside,
            ),
        ] {
            let expected = (address.to_owned(), module.to_owned(), kind);
            assert_eq!(read(path), expected, "{path}");
        }
    }

    #[test]
    fn a_module_is_in_the_folder_of_what_names_it() {
        let name = Name::parse("a.b/$c/-d/e.rs").expect("a name");
        let parts: Vec<_> = name
            .module
            .iter()
            .map(|part| (part.name.as_str(), part.folder.as_str()))
            .collect();
        let expected = [
            ("a", ""),
            ("b", ""),
            ("c", "a.b"),
            ("_d", "a.b/$c"),
            ("e", "a.b/$c/-d"),
        ];
        assert_eq!(parts, expected);
    }

    #[test]
    fn a_name_that_no_address_has_says_why() {
        for (path, why) in [
            ("mod.rs", "no `mod.rs` here"),
            ("books/mod.rs", "no `mod.rs` here"),
            ("route.rs", "is `index.rs`"),
            ("files/$/edit.rs", "no page is below it"),
            ("files.$.edit.rs", "no page is below it"),
            ("$2.rs", "no name for a field"),
            ("$type.rs", "no name for a field"),
            ("post-{$id}.rs", "a parameter is a whole segment"),
            ("caf\u{e9}.rs", "an address has letters"),
            ("(shop).rs", "`_shop.rs` is for what they share"),
            ("books..rs", "a segment of the name is empty"),
            ("robots[.txt.rs", "is not closed"),
            ("__root/about.rs", "no page is in it"),
            ("shop/__root.rs", "no page is in it"),
            ("_.rs", "no name for a module"),
            ("-.rs", "no name for a module"),
        ] {
            let said = Name::parse(path).expect_err(path);
            assert!(said.contains(why), "{path}: {said}");
        }
    }
}
