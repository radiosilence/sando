use std::fs;
use std::path::Path;

use super::*;

/// A site in a temporary directory: `Sando.toml` with `text`, and an empty
/// catalogue for each of `catalogues` under `locales/<code>/messages.po`.
fn site(text: &str, catalogues: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    fs::write(dir.path().join(FILE), text).expect("writing Sando.toml");
    for code in catalogues {
        let catalogue = dir.path().join("locales").join(code);
        fs::create_dir_all(&catalogue).expect("creating a catalogue directory");
        fs::write(catalogue.join("messages.po"), "").expect("writing a catalogue");
    }
    dir
}

fn load(dir: &Path) -> Result<Project, String> {
    Project::discover(dir).map_err(|e| e.to_string())
}

const I18N: &str = r#"
[app]
package = "hello"

[i18n]
source = "en-GB"
catalogues = "locales/{locale}/messages.po"
locales = ["en-GB", "de-DE", "ar-EG"]

[prerender]
entries = ["/{locale}/", "/{locale}/cv", "/robots.txt"]
"#;

#[test]
fn an_unknown_key_is_refused_with_its_path() {
    let dir = site("[app]\npackage = \"hello\"\npakage = \"typo\"\n", &[]);
    let error = load(dir.path()).expect_err("an unknown key fails");
    assert!(
        error.contains("app.pakage: unknown field `pakage`"),
        "the error names the key's path: {error}"
    );
    assert!(
        error.contains("line 3"),
        "the error names the line: {error}"
    );
}

#[test]
fn an_unknown_table_is_refused() {
    let dir = site(
        "[app]\npackage = \"hello\"\n\n[sitee]\norigin = \"https://example.com\"\n",
        &[],
    );
    let error = load(dir.path()).expect_err("an unknown table fails");
    assert!(
        error.contains("unknown field `sitee`"),
        "the error names the table: {error}"
    );
}

#[test]
fn both_spellings_in_one_directory_are_refused() {
    let dir = site("[app]\npackage = \"hello\"\n", &[]);
    fs::write(dir.path().join(FILE_LOWER), "").expect("writing sando.toml");
    // A case-insensitive file system holds only one of them.
    let names = fs::read_dir(dir.path()).expect("listing").count();
    if names < 2 {
        eprintln!("skipped: this file system folds case");
        return;
    }
    let error = load(dir.path()).expect_err("two configurations fail");
    assert!(
        error.contains("keep one"),
        "the error says to keep one: {error}"
    );
}

#[test]
fn discovery_walks_up_to_the_nearest_configuration() {
    let dir = site("[app]\npackage = \"hello\"\n", &[]);
    let nested = dir.path().join("src/deep");
    fs::create_dir_all(&nested).expect("creating a nested directory");
    let project = load(&nested).expect("the configuration above is found");
    assert_eq!(
        project.root,
        dir.path(),
        "paths are relative to the configuration's directory"
    );
}

#[test]
fn a_symbolic_link_to_the_configuration_is_found() {
    let real = tempfile::tempdir().expect("a temporary directory");
    fs::write(
        real.path().join("shared.toml"),
        "[app]\npackage = \"hello\"\n",
    )
    .expect("writing the configuration");
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::os::unix::fs::symlink(real.path().join("shared.toml"), dir.path().join(FILE))
        .expect("linking Sando.toml");
    let project = load(dir.path()).expect("the link is followed");
    assert_eq!(project.file, dir.path().join(FILE));
}

#[test]
fn an_unreadable_path_names_its_cause() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let error = Project::load(&dir.path().join(FILE))
        .expect_err("there is no file")
        .to_string();
    assert!(error.starts_with("reading "), "{error}");
    assert!(
        error.contains("No such file or directory"),
        "the I/O error is in the message: {error}"
    );
}

#[test]
fn site_origin_is_a_scheme_host_and_port_only() {
    for origin in [
        "https://example.com",
        "http://localhost:3000",
        "https://[::1]:8443",
        "https://[::1]",
    ] {
        let dir = site(
            &format!("[site]\norigin = \"{origin}\"\n\n[app]\npackage = \"hello\"\n"),
            &[],
        );
        load(dir.path()).unwrap_or_else(|e| panic!("{origin} is an origin: {e}"));
    }
    for origin in [
        "https://",
        "https://:3000",
        "https://example.com/",
        "https://example.com/blog",
        "https://example.com?x=1",
        "https://example.com#top",
        "https://user@example.com",
        "https://example.com:",
        "https://example.com:http",
        "ftp://example.com",
    ] {
        let dir = site(
            &format!("[site]\norigin = \"{origin}\"\n\n[app]\npackage = \"hello\"\n"),
            &[],
        );
        let error = load(dir.path()).expect_err(origin);
        assert!(error.contains("site.origin"), "{origin}: {error}");
    }
}

#[test]
fn the_lower_case_name_is_accepted() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    fs::write(dir.path().join(FILE_LOWER), "[app]\npackage = \"hello\"\n")
        .expect("writing sando.toml");
    load(dir.path()).expect("sando.toml is read");
}

#[test]
fn the_source_locale_is_served_at_the_root_under_except_source() {
    let dir = site(I18N, &["en-GB", "de-DE", "ar-EG"]);
    let project = load(dir.path()).expect("valid");
    let prefixes: Vec<_> = project.locales.iter().map(|l| l.prefix.as_str()).collect();
    assert_eq!(prefixes, ["", "/de-DE", "/ar-EG"]);
    assert_eq!(
        project.entries,
        [
            "/",
            "/de-DE/",
            "/ar-EG/",
            "/cv",
            "/de-DE/cv",
            "/ar-EG/cv",
            "/robots.txt"
        ],
        "each entry expands over the locales, the source's without a prefix",
    );
}

#[test]
fn every_locale_is_prefixed_under_all() {
    let text = I18N.replace("source = \"en-GB\"", "source = \"en-GB\"\nprefix = \"all\"");
    let dir = site(&text, &["en-GB", "de-DE", "ar-EG"]);
    let project = load(dir.path()).expect("valid");
    assert_eq!(project.entries[..3], ["/en-GB/", "/de-DE/", "/ar-EG/"]);
}

#[test]
fn names_and_direction_come_from_cldr() {
    let dir = site(I18N, &["en-GB", "de-DE", "ar-EG"]);
    let project = load(dir.path()).expect("valid");
    let german = &project.locales[1];
    assert_eq!(
        (german.name.as_str(), german.place.as_deref()),
        ("Deutsch", Some("Deutschland"))
    );
    assert_eq!(german.direction, Direction::Ltr);
    let arabic = &project.locales[2];
    assert_eq!(
        (arabic.name.as_str(), arabic.place.as_deref()),
        ("العربية", Some("مصر"))
    );
    assert_eq!(arabic.direction, Direction::Rtl);
}

#[test]
fn a_locale_without_a_region_has_no_place() {
    let text = I18N.replace(r#""ar-EG"]"#, r#""ar-EG", "fr"]"#);
    let dir = site(&text, &["en-GB", "de-DE", "ar-EG", "fr"]);
    let project = load(dir.path()).expect("valid");
    assert_eq!(project.locales[3].place, None);
}

#[test]
fn a_locale_cldr_lacks_asks_for_an_override() {
    let text = I18N.replace(r#""ar-EG"]"#, r#""ar-EG", "dv-MV"]"#);
    let dir = site(&text, &["en-GB", "de-DE", "ar-EG", "dv-MV"]);
    let error = load(dir.path()).expect_err("Divehi's name is not in the compiled data");
    assert!(
        error.contains(r#"[i18n.overrides."dv-MV"]"#),
        "the error says where to name it: {error}"
    );

    let text =
        format!("{text}\n[i18n.overrides.\"dv-MV\"]\nname = \"Divehi\"\nplace = \"Maldives\"\n");
    fs::write(dir.path().join(FILE), text).expect("rewriting Sando.toml");
    let project = load(dir.path()).expect("the override supplies the names");
    let divehi = &project.locales[3];
    assert_eq!(
        (divehi.name.as_str(), divehi.place.as_deref()),
        ("Divehi", Some("Maldives"))
    );
    assert_eq!(
        divehi.direction,
        Direction::Rtl,
        "direction still comes from CLDR"
    );
}

#[test]
fn a_listed_locale_without_a_catalogue_is_refused() {
    let dir = site(I18N, &["en-GB", "de-DE"]);
    let error = load(dir.path()).expect_err("ar-EG has no catalogue");
    assert!(error.contains(r#""ar-EG" has no catalogue"#), "{error}");
}

#[test]
fn a_catalogue_for_an_unlisted_locale_is_refused() {
    let dir = site(I18N, &["en-GB", "de-DE", "ar-EG", "fr-FR"]);
    fs::write(dir.path().join("locales/.DS_Store"), "").expect("writing a hidden file");
    let error = load(dir.path()).expect_err("fr-FR is not listed");
    assert!(
        error.contains("fr-FR"),
        "the error names the catalogue: {error}"
    );
}

#[test]
fn files_beside_the_catalogues_are_not_catalogues() {
    let dir = site(I18N, &["en-GB", "de-DE", "ar-EG"]);
    fs::write(dir.path().join("locales/messages.pot"), "").expect("writing a template");
    fs::write(dir.path().join("locales/README.md"), "").expect("writing a README");
    fs::create_dir_all(dir.path().join("locales/fr-FR")).expect("creating an empty directory");
    load(dir.path()).expect("only a directory holding messages.po is a catalogue");
}

#[test]
fn catalogues_at_the_root_are_checked_and_watched_without_the_root() {
    let text = I18N.replace("locales/{locale}/messages.po", "{locale}/messages.po");
    let dir = site(&text, &[]);
    for code in ["en-GB", "de-DE", "ar-EG"] {
        fs::create_dir_all(dir.path().join(code)).expect("creating a catalogue directory");
        fs::write(dir.path().join(code).join("messages.po"), "").expect("writing a catalogue");
    }
    fs::create_dir_all(dir.path().join("target/release")).expect("creating target/");
    fs::create_dir_all(dir.path().join("src")).expect("creating src/");
    let project = load(dir.path()).expect("target/ and src/ are not catalogues");
    assert_eq!(
        project.watched(),
        ["en-GB", "de-DE", "ar-EG"].map(|code| dir.path().join(code).join("messages.po")),
        "each catalogue is watched, and the root is not"
    );

    fs::create_dir_all(dir.path().join("fr-FR")).expect("creating a catalogue directory");
    fs::write(dir.path().join("fr-FR/messages.po"), "").expect("writing a catalogue");
    let error = load(dir.path()).expect_err("fr-FR is not listed");
    assert!(error.contains("fr-FR"), "{error}");
}

#[test]
fn a_catalogue_directory_below_the_root_is_watched() {
    let dir = site(I18N, &["en-GB", "de-DE", "ar-EG"]);
    let project = load(dir.path()).expect("valid");
    let watched = project.watched();
    assert_eq!(watched.len(), 4, "{watched:?}");
    assert_eq!(watched[0], dir.path().join("locales/en-GB/messages.po"));
    assert_eq!(
        watched[3],
        dir.path().join("locales"),
        "the listing directory, for added catalogues"
    );
}

#[test]
fn a_locale_code_must_be_canonical() {
    let text = I18N.replace(r#""de-DE""#, r#""de-de""#);
    let dir = site(&text, &["en-GB", "de-de", "ar-EG"]);
    let error = load(dir.path()).expect_err("de-de is not canonical");
    assert!(error.contains(r#"written "de-DE""#), "{error}");
}

#[test]
fn an_unknown_placeholder_is_refused() {
    let text = "[app]\npackage = \"hello\"\n\n[[steps]]\nname = \"css\"\nbuild = \"tailwindcss -o {asset}/style.css\"\n";
    let dir = site(text, &[]);
    let error = load(dir.path()).expect_err("{asset} is a typo");
    assert!(error.contains("steps[0].build: `{asset}`"), "{error}");
}

#[test]
fn shell_braces_are_not_placeholders() {
    let text = "[app]\npackage = \"hello\"\n\n[[steps]]\nname = \"x\"\nbuild = \"find {assets} -exec touch {} \\\\; && echo ${HOME}\"\n";
    let dir = site(text, &[]);
    load(dir.path()).expect("{} and ${HOME} are the shell's");
}

#[test]
fn awk_programs_and_shell_variables_are_not_placeholders() {
    let text = r#"[app]
command = "awk '{print}' log && echo ${out} ${assets} ${locale}"
"#;
    let dir = site(text, &[]);
    load(dir.path()).expect("{print} and ${...} are the shell's");
}

#[test]
fn a_near_miss_of_a_placeholder_suggests_it() {
    let text = I18N.replace("/{locale}/cv", "/{locales}/cv");
    let dir = site(&text, &["en-GB", "de-DE", "ar-EG"]);
    let error = load(dir.path()).expect_err("{locales} is a typo");
    assert!(error.contains("did you mean `{locale}`?"), "{error}");
}

#[test]
fn a_placeholder_where_the_key_does_not_take_it_is_refused() {
    let dir = site("[app]\ncommand = \"serve --root {assets}\"\n", &[]);
    let error = load(dir.path()).expect_err("app.command takes no placeholders");
    assert!(error.contains("app.command: `{assets}`"), "{error}");
    assert!(error.contains("takes none"), "{error}");
}

#[test]
fn substitution_leaves_shell_variables_alone() {
    assert_eq!(
        substitute("cp {assets}/a ${assets}/b", "assets", "'/x'"),
        "cp '/x'/a ${assets}/b"
    );
}

#[test]
fn a_locale_entry_needs_i18n() {
    let dir = site(
        "[app]\npackage = \"hello\"\n\n[prerender]\nentries = [\"/{locale}/\"]\n",
        &[],
    );
    let error = load(dir.path()).expect_err("nothing to expand over");
    assert!(error.contains("no [i18n]"), "{error}");
}

#[test]
fn the_app_is_a_package_or_a_command() {
    let dir = site("[app]\nready = \"/healthz\"\n", &[]);
    let error = load(dir.path()).expect_err("neither");
    assert!(error.contains("set `package`"), "{error}");

    let dir = site(
        "[app]\ncommand = \"node server.js\"\nbuild = \"npm run build\"\n",
        &[],
    );
    let project = load(dir.path()).expect("a server in any language");
    assert_eq!(
        project.launch,
        Launch::Command {
            command: "node server.js".into(),
            build: Some("npm run build".into()),
        }
    );
}

#[test]
fn arguments_are_for_a_package() {
    let dir = site("[app]\npackage = \"hello\"\nargs = [\"--headless\"]\n", &[]);
    let project = load(dir.path()).expect("a package with arguments");
    assert_eq!(
        project.launch,
        Launch::Cargo {
            package: "hello".into(),
            bin: None,
            args: vec!["--headless".into()],
        }
    );

    let dir = site("[app]\ncommand = \"./serve\"\nargs = [\"-v\"]\n", &[]);
    let error = load(dir.path()).expect_err("a command has its own arguments");
    assert!(error.contains("app.args"), "{error}");
}

#[test]
fn instances_overlap_unless_the_site_says_not() {
    let dir = site("[app]\npackage = \"hello\"\n", &[]);
    assert!(load(dir.path()).expect("no [dev]").config.dev.overlap);

    let dir = site("[app]\npackage = \"hello\"\n\n[dev]\nwatch = []\n", &[]);
    assert!(
        load(dir.path())
            .expect("a [dev] without it")
            .config
            .dev
            .overlap
    );

    let dir = site(
        "[app]\npackage = \"hello\"\n\n[dev]\noverlap = false\n",
        &[],
    );
    assert!(!load(dir.path()).expect("turned off").config.dev.overlap);
}

#[test]
fn ext_is_passed_through_and_read_by_the_app() {
    #[derive(Debug, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Cv {
        source: String,
    }
    let dir = site(
        "[app]\npackage = \"hello\"\n\n[ext.cv]\nsource = \"cv.typ\"\nfnots = \"fonts\"\n",
        &[],
    );
    let project = load(dir.path()).expect("sando does not read [ext.*]");
    let error = project
        .ext::<Cv>("cv")
        .expect_err("the app's type refuses the typo")
        .to_string();
    assert!(
        error.contains("ext.cv.fnots: unknown field `fnots`"),
        "{error}"
    );

    let dir = site(
        "[app]\npackage = \"hello\"\n\n[ext.cv]\nsource = \"cv.typ\"\n",
        &[],
    );
    let cv: Cv = load(dir.path())
        .expect("valid")
        .ext("cv")
        .expect("the table reads");
    assert_eq!(cv.source, "cv.typ");
}

#[test]
fn a_step_declares_what_it_reads_with_a_dev_or_watch_command() {
    let watching = "[app]\npackage = \"hello\"\n\n[[steps]]\nname = \"css\"\nwatch = \"tailwindcss --watch\"\non = [\"styles/**\"]\n";
    let dir = site(watching, &[]);
    load(dir.path()).expect("a watch step may name its inputs");

    let neither = "[app]\npackage = \"hello\"\n\n[[steps]]\nname = \"css\"\nbuild = \"tailwindcss\"\non = [\"styles/**\"]\n";
    let dir = site(neither, &[]);
    let error = load(dir.path()).expect_err("`on` with only a build command is refused");
    assert!(error.contains("steps[0].on"), "{error}");
}

#[test]
fn the_page_for_what_is_not_there_is_expanded_as_an_entry_is() {
    let text = format!("{I18N}not_found = \"/{{locale}}/404\"\nheaders = true\n");
    let dir = site(&text, &["en-GB", "de-DE", "ar-EG"]);
    let project = load(dir.path()).expect("the configuration loads");
    assert_eq!(project.not_found, ["/404", "/de-DE/404", "/ar-EG/404"]);

    let dir = site(
        "[app]\npackage = \"hello\"\n\n[prerender]\nnot_found = \"404\"\n",
        &[],
    );
    let error = load(dir.path()).expect_err("not a path");
    assert!(error.contains("prerender.not_found: \"404\""), "{error}");
}

#[test]
fn only_what_cargo_builds_carries_its_assets() {
    let build = |app: &str, kind: &str| {
        let dir = site(&format!("[app]\n{app}\n\n[build]\nas = \"{kind}\"\n"), &[]);
        load(dir.path()).map(|project| project.config.build.kind)
    };
    let package = "package = \"hello\"";
    assert_eq!(build(package, "binary"), Ok(BuildAs::Binary));
    assert_eq!(build(package, "worker"), Ok(BuildAs::Worker));
    let command = "command = \"./server\"";
    assert_eq!(build(command, "pages"), Ok(BuildAs::Pages));
    let error = build(command, "binary").expect_err("nothing for the assets to be built into");
    assert!(
        error.contains("build.as") && error.contains("app.package"),
        "{error}"
    );
}
