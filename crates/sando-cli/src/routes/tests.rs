use super::*;

/// A page at `address`, and what else its file has.
fn page(address: &str, name: &str, more: &str) -> String {
    format!("#[get({address:?})]\npub struct {name};\nimpl Page for {name} {{}}\n{more}")
}

/// A handler for what is posted to `address`.
fn action(address: &str, name: &str) -> String {
    let handler = name.to_lowercase();
    format!("#[post({address:?})]\npub struct {name};\npub async fn {handler}(at: {name}) {{}}\n")
}

struct Site(tempfile::TempDir);

impl Site {
    /// A package whose files these are, from its directory of routes.
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(dir.path().join("Cargo.toml"), "").expect("a manifest");
        let site = Self(dir);
        std::fs::create_dir_all(site.dir()).expect("the directory of routes");
        for (path, text) in files {
            site.write(path, text);
        }
        site
    }

    fn dir(&self) -> PathBuf {
        self.0.path().join("src/routes")
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.dir().join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("its folder");
        std::fs::write(path, text).expect("writing a file");
    }

    fn rename(&self, from: &str, to: &str) {
        let to = self.dir().join(to);
        std::fs::create_dir_all(to.parent().expect("a parent")).expect("its folder");
        std::fs::rename(self.dir().join(from), to).expect("renaming a file");
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.dir().join(path)).expect("reading a file")
    }

    fn module(&self) -> String {
        self.read("../routes.rs")
    }

    fn run(&self, edit: Edit) -> Result<Done, Problems> {
        run(&self.dir(), edit)
    }

    /// What is wrong with it, which has to be something.
    fn wrong(&self) -> String {
        let problems = self.run(Edit::Files).expect_err("it is wrong");
        problems.to_string()
    }
}

/// One of everything a directory of routes can have.
fn everything() -> Site {
    let root =
        "pub type Context = App;\npub fn layer(r: R) -> R { r }\npub async fn not_found() {}";
    Site::new(&[
        ("__root.rs", root),
        ("__root/-actions.rs", &action("/sign-out", "SignOut")),
        ("-listed.rs", ""),
        ("index.rs", &page("/", "Home", "")),
        ("about.rs", &page("/about", "About", "")),
        ("404.rs", &page("/404", "NotFound", "")),
        ("(shop)/basket.rs", &page("/basket", "Basket", "")),
        ("_signed_in.rs", "pub fn layer(r: R) -> R { r }"),
        (
            "_signed_in/library.rs",
            &page("/library", "Library", &action("/library/scan", "Scan")),
        ),
        (
            "_signed_in/library/-actions.rs",
            &action("/library/{id}/drop", "Drop"),
        ),
        (
            "_signed_in/library/-actions/apply.rs",
            &(action("/library/apply", "Apply") + "pub fn layer(r: R) -> R { r }"),
        ),
        ("books/index.rs", &page("/books", "Books", "")),
        ("books/$slug.rs", &page("/books/{slug}", "Book", "")),
        ("books/$slug/-by.rs", ""),
        (
            "books.$slug.edit.rs",
            &page("/books/{slug}/edit", "Edit", ""),
        ),
    ])
}

#[test]
fn a_module_has_every_file_and_a_router_every_route() {
    let site = everything();
    let done = site.run(Edit::Files).expect("nothing is wrong");
    let expected = r#"//! Written by `sdo` from the files in `routes/`. What is changed here is lost.

use ::askamastar::RouterExt as _;

#[path = "routes"]
pub mod __root {
    #[path = "__root.rs"]
    mod __file;
    pub use __file::*;

    #[path = "__root/-actions.rs"]
    pub mod _actions;
}

#[path = "routes"]
pub mod _404 {
    #[path = "404.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes/-listed.rs"]
pub mod _listed;

#[path = "routes"]
pub mod _signed_in {
    #[path = "_signed_in.rs"]
    mod __file;
    pub use __file::*;

    #[path = "_signed_in"]
    pub mod library {
        #[path = "library.rs"]
        mod __file;
        pub use __file::*;

        #[path = "library/-actions.rs"]
        mod __actions_rs;

        #[path = "library"]
        pub mod _actions {
            pub use super::__actions_rs::*;

            #[path = "-actions/apply.rs"]
            pub mod apply;
        }
    }
}

#[path = "routes"]
pub mod about {
    #[path = "about.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes"]
pub mod books {
    #[path = "books"]
    pub mod index {
        #[path = "index.rs"]
        mod __file;
        pub use __file::*;
    }

    #[path = "."]
    pub mod slug {
        #[path = "books/$slug.rs"]
        mod __file;
        pub use __file::*;

        #[path = "books/$slug/-by.rs"]
        pub mod _by;

        #[path = "."]
        pub mod edit {
            #[path = "books.$slug.edit.rs"]
            mod __file;
            pub use __file::*;
        }
    }
}

#[path = "routes"]
pub mod index {
    #[path = "index.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes"]
pub mod shop {
    #[path = "(shop)"]
    pub mod basket {
        #[path = "basket.rs"]
        mod __file;
        pub use __file::*;
    }
}

#[rustfmt::skip]
pub fn router() -> ::axum::Router<__root::Context> {
    __root::layer(::axum::Router::new()
        .page::<index::Home>()                                        // GET  /
        .page::<_404::NotFound>()                                     // GET  /404
        .page::<about::About>()                                       // GET  /about
        .page::<shop::basket::Basket>()                               // GET  /basket
        .page::<books::index::Books>()                                // GET  /books
        .page::<books::slug::Book>()                                  // GET  /books/{slug}
        .page::<books::slug::edit::Edit>()                            // GET  /books/{slug}/edit
        .handle(__root::_actions::signout)                            // POST /sign-out
        .merge(_signed_in::layer(::axum::Router::new()
            .page::<_signed_in::library::Library>()                   // GET  /library
            .handle(_signed_in::library::scan)                        // POST /library/scan
            .handle(_signed_in::library::_actions::drop)              // POST /library/{id}/drop
            .merge(_signed_in::library::_actions::apply::layer(::axum::Router::new()
                .handle(_signed_in::library::_actions::apply::apply)  // POST /library/apply
            ))
        ))
        .nowhere(__root::not_found)
    )
}
"#;
    let module = site.module();
    assert_eq!(module, expected, "it is:\n{module}");
    assert_eq!(done.warnings, Vec::<String>::new());
    assert_eq!(done.routes.len(), 12);
    let first = &done.routes[0];
    let first = (first.method, &*first.address, &*first.file, &*first.answer);
    assert_eq!(first, ("GET", "/", "index.rs", "Home"));

    let mut files = Vec::new();
    walk(&site.dir(), "", &mut files).expect("the files");
    assert_eq!(tree::named(&module), files.into_iter().collect());

    let again = site.run(Edit::Files).expect("nothing is wrong");
    assert_eq!(again.written, [], "it is written only when it differs");
}

#[test]
fn a_layer_is_given_the_state_that_it_takes() {
    let site = everything();
    let guard = "\npub fn layer(r: R, app: &App) -> R { r }";
    site.write("_signed_in.rs", guard);
    site.run(Edit::Files).expect("nothing is wrong");
    let module = site.module();
    for has in [
        "pub fn router(state: &__root::Context) -> ::axum::Router<__root::Context> {",
        "// POST /library/apply\n            ))\n        , state))\n",
    ] {
        assert!(module.contains(has), "it is:\n{module}");
    }

    site.write("_signed_in.rs", "");
    site.write("__root.rs", &format!("pub type Context = App;{guard}"));
    site.run(Edit::Files).expect("nothing is wrong");
    let module = site.module();
    assert!(module.ends_with("    , state)\n}\n"), "it is:\n{module}");
    assert!(module.contains("router(state: &"), "it is:\n{module}");

    site.write("__root.rs", guard);
    let wrong = site.wrong();
    let says = "__root.rs:2: `layer` takes the router's state, which `__root.rs` names";
    assert!(wrong.contains(says), "{wrong}");
}

/// It goes from the module to the files that the module names, and leaves the
/// module as it is.
#[test]
fn rustfmt_formats_the_pages_and_not_the_module() {
    let site = everything();
    site.write("about.rs", "pub   struct About;");
    site.write("books/$slug/-by.rs", "pub   struct By;");
    site.write(
        "_signed_in/library/-actions/apply.rs",
        "pub   struct Apply;",
    );
    let format = |more: &[&str]| {
        let mut rustfmt = std::process::Command::new("rustfmt");
        rustfmt.args(["--edition", "2024", "--files-with-diff"]);
        rustfmt.args(more).arg(site.dir().with_extension("rs"));
        let output = rustfmt.output().expect("rustfmt is installed");
        String::from_utf8(output.stdout).expect("paths")
    };
    site.run(Edit::Module).expect("nothing is wrong");
    let written = site.module();
    let changed = format(&["--check"]);
    for path in ["about.rs", "$slug/-by.rs", "-actions/apply.rs"] {
        assert!(changed.contains(path), "{path}: {changed}");
    }
    assert!(!changed.contains("routes.rs"), "{changed}");

    format(&["--config", "hard_tabs=true"]);
    assert_ne!(site.module(), written);
    let done = site.run(Edit::Nothing);
    assert!(done.is_ok(), "tabs are no difference");
}

#[test]
fn what_may_be_changed_is_all_that_is() {
    let site = everything();
    let stale = site.run(Edit::Nothing).expect_err("there is no module");
    assert!(
        stale.to_string().contains("`sdo routes` does"),
        "it says what to do: {stale}"
    );
    assert!(!site.dir().with_extension("rs").exists());

    site.run(Edit::Module).expect("nothing is wrong");
    site.run(Edit::Nothing).expect("the module is there now");
    site.write("contact.rs", "");
    let done = site.run(Edit::Module).expect("a file can be empty");
    assert_eq!(site.read("contact.rs"), "", "a build changes no page");
    assert_eq!(done.warnings.len(), 1, "but it says so");
}

#[test]
fn what_a_page_s_forms_do_is_with_it_wherever_that_is() {
    let site = everything();
    let buy = action("/books/{slug}/buy", "Buy");
    site.write("books/index/-actions.rs", &buy);
    let done = site.run(Edit::Files).expect("the list has a form too");
    let by = |address: &str| done.routes.iter().find(|route| route.address == address);
    let found = by("/books/{slug}/buy").map(|route| &*route.file);
    assert_eq!(found, Some("books/index/-actions.rs"));
}

#[test]
fn an_empty_file_that_is_new_becomes_a_page() {
    let site = everything();
    site.run(Edit::Files).expect("nothing is wrong");
    site.write("books/$slug/reviews.rs", "\n");
    // As an editor leaves it for a moment, on its way to saving it.
    site.write("about.rs", "");
    site.write("books/$slug/-more.rs", "");
    site.run(Edit::Files).expect("nothing is wrong");

    let page = site.read("books/$slug/reviews.rs");
    assert!(
        page.contains(
            "#[get(\"/books/{slug}/reviews\")]\npub struct Reviews {\n    slug: String,\n}"
        ),
        "it has the address of its name:\n{page}"
    );
    assert!(page.contains("#[view(\"books/$slug/reviews/page.html\")]"));
    let template = site.read("../../templates/books/$slug/reviews/page.html");
    assert!(template.contains("<h1>/books/{slug}/reviews</h1>"));
    assert!(
        site.module()
            .contains(".page::<books::slug::reviews::Reviews>()"),
        "{}",
        site.module()
    );
    assert_eq!(site.read("about.rs"), "", "it was a page before");
    assert_eq!(site.read("books/$slug/-more.rs"), "", "it is no page");
}

#[test]
fn a_page_starts_out_in_the_site_s_layout() {
    let site = everything();
    site.write(
        "__root.rs",
        "pub type Context = App;\npub struct Layout;\nimpl Layout {\n    \
         pub fn of(page: &impl Address, app: &App) -> Self { Self }\n    \
         pub fn translator(&self) -> Translator<'_> { todo!() }\n}",
    );
    let layout = "<title>{% block title %}{% endblock %}</title>{% block content %}{% endblock %}";
    site.write("../../templates/__root/layout.html", layout);
    site.write("contact.rs", "");
    site.run(Edit::Files).expect("nothing is wrong");
    let page = site.read("contact.rs");
    for has in [
        "use crate::routes::__root::{Context, Layout};",
        "let layout = Layout::of(self, cx);",
        "impl Translate for ContactView {",
    ] {
        assert!(page.contains(has), "{has}:\n{page}");
    }
    assert_eq!(
        site.read("../../templates/contact/page.html"),
        "{% extends \"__root/layout.html\" %}\n\
         {% block title %}/contact{% endblock %}\n\
         {% block content %}\n  <h1>/contact</h1>\n{% endblock %}\n"
    );
}

#[test]
fn a_page_that_is_moved_takes_what_is_under_its_address_along() {
    let site = everything();
    site.run(Edit::Files).expect("nothing is wrong");
    site.rename("_signed_in/library.rs", "shelf.rs");
    site.rename("_signed_in/library", "shelf");
    let done = site.run(Edit::Files).expect("nothing is wrong");
    let addresses: Vec<_> = done
        .routes
        .iter()
        .filter(|route| route.file.starts_with("shelf"))
        .map(|route| &*route.address)
        .collect();
    let expected = ["/shelf", "/shelf/apply", "/shelf/scan", "/shelf/{id}/drop"];
    assert_eq!(addresses, expected);
    assert!(site.read("shelf.rs").contains("#[get(\"/shelf\")]"));

    site.rename("books/$slug.rs", "books/$isbn.rs");
    site.rename("books/index.rs", "novels.rs");
    let done = site.run(Edit::Files).expect("nothing is wrong");
    let has = |address: &str| done.routes.iter().any(|route| route.address == address);
    assert!(has("/books/{isbn}") && has("/novels"), "{:?}", done.routes);
    assert!(has("/books/{slug}/edit"), "that is a page of its own");
}

#[test]
fn a_file_that_does_not_parse_is_rustc_s_to_report_if_the_module_names_it() {
    let site = everything();
    site.run(Edit::Files).expect("nothing is wrong");
    let module = site.module();
    site.write("about.rs", "pub struct {");
    let problems = site.run(Edit::Files).expect_err("it does not parse");
    assert!(problems.are_rustc_s);
    assert_eq!(site.module(), module, "the module has it still");
    site.write("new.rs", "pub struct {");
    let problems = site.run(Edit::Files).expect_err("they do not parse");
    assert!(!problems.are_rustc_s, "rustc has not heard of the new one");
    assert!(problems.to_string().contains("routes/new.rs:1: "));
}

#[test]
fn a_module_that_somebody_wrote_is_left_alone() {
    let site = everything();
    site.write("../routes.rs", "mod index;\n");
    let said = site.wrong();
    assert!(said.contains("somebody else wrote this one"), "{said}");
    assert_eq!(site.module(), "mod index;\n");
}

#[test]
fn what_cannot_be_a_router_says_why() {
    for (path, text, why) in [
        (
            "books/$isbn.rs",
            page("/books/{isbn}", "Other", ""),
            "`GET /books/{slug}` is in `books/$isbn.rs` too",
        ),
        (
            "books.$slug.rs",
            String::new(),
            "`books.$slug.rs` is named for `/books/{slug}` too",
        ),
        (
            "books/slug.rs",
            page("/books/slug", "Slug", ""),
            "is the module `books::slug` too",
        ),
        (
            "-more.rs",
            page("/more", "More", ""),
            "a file whose name begins with `-` has none",
        ),
        (
            "_signed_out.rs",
            page("/more", "More", ""),
            "this file has no address",
        ),
        (
            "two.rs",
            page("/two", "Two", &page("/two", "Three", "")),
            "`Three` is a second page",
        ),
        (
            "about/-actions.rs",
            action("/contact/send", "Send"),
            "`/contact/send` is not under `/about`",
        ),
        (
            "cover.rs",
            "#[get(\"/cover\")]\npub struct Cover;".to_owned(),
            "nothing in this file answers for `Cover`",
        ),
        (
            "books/$.rs",
            page("/books/{*splat}", "Rest", ""),
            "is all that is left of an address after `/books`",
        ),
        (
            "__root.rs",
            "pub type Context = App;\nasync fn not_found() {}".to_owned(),
            "`not_found` has to be `pub`",
        ),
        (
            "books/-actions.rs",
            action("/books/{id}", "Rate"),
            "`/books/{id}` is `/books/{slug}` in",
        ),
    ] {
        let site = everything();
        site.write(path, &text);
        let said = site.wrong();
        assert!(said.contains(why), "{path}: {said}");
        assert!(
            !site.dir().with_extension("rs").exists(),
            "{path}: no module is written"
        );
    }
}

#[test]
fn the_sites_of_sdo_new_have_the_module_of_their_files() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for example in ["askamastar", "static"] {
        let dir = examples.join(example).join("src/routes");
        let done = run(&dir, Edit::Nothing).unwrap_or_else(|problems| panic!("{problems}"));
        assert_eq!(done.warnings, [""; 0], "{example}");
    }
}

#[test]
fn a_second_page_is_told_of_and_not_moved() {
    let site = everything();
    let two = page("/about", "About", &page("/help", "Help", ""));
    site.write("about.rs", &two);
    let said = site.wrong();
    assert!(said.contains("is a second page"), "{said}");
    assert_eq!(site.read("about.rs"), two);
}

#[test]
fn a_handler_that_is_where_its_page_moves_stays_there() {
    let site = everything();
    site.write(
        "about.rs",
        &page("/", "About", &action("/about/send", "Send")),
    );
    site.run(Edit::Files).expect("nothing is wrong");
    let about = site.read("about.rs");
    assert!(about.contains("get(\"/about\")"), "{about}");
    assert!(about.contains("post(\"/about/send\")"), "{about}");
}

#[test]
fn a_folder_can_follow_its_page_later() {
    let site = everything();
    site.write("about/-actions.rs", &action("/about/send", "Send"));
    site.run(Edit::Files).expect("nothing is wrong");
    site.rename("about.rs", "who.rs");
    site.run(Edit::Files).expect("the folder is as it was");
    site.rename("about/-actions.rs", "who/-actions.rs");
    site.run(Edit::Files).expect("its routes follow");
    let actions = site.read("who/-actions.rs");
    assert!(actions.contains("post(\"/who/send\")"), "{actions}");
}

#[test]
fn a_page_does_not_start_with_the_template_of_one_that_moved_away() {
    let site = everything();
    let draws = "#[view(\"about/page.html\")]\npub struct AboutView;";
    site.write("about.rs", &page("/about", "About", draws));
    site.write("../../templates/about/page.html", "the first");
    site.run(Edit::Files).expect("nothing is wrong");
    site.rename("about.rs", "team.rs");
    site.write("contact.rs", "");
    site.write("../../templates/contact/page.html", "written first");
    site.run(Edit::Files).expect("nothing is wrong");
    site.write("about.rs", "");
    site.run(Edit::Files).expect("nothing is wrong");
    assert!(
        site.read("about.rs")
            .contains("view(\"about/page-2.html\")")
    );
    assert_eq!(site.read("../../templates/about/page.html"), "the first");
    let contact = site.read("contact.rs");
    assert!(contact.contains("view(\"contact/page.html\")"), "{contact}");
}

#[test]
fn what_was_written_before_a_problem_is_told_of() {
    let site = everything();
    site.write("contact.rs", "");
    site.write("about/-actions.rs", &action("/elsewhere", "Send"));
    let problems = site.run(Edit::Files).expect_err("it is wrong");
    let written: Vec<_> = problems.written.iter().map(|(path, _)| path).collect();
    assert_eq!(written.len(), 2, "the page and its template: {written:?}");
}
