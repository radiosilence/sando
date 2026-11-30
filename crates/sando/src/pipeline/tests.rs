use std::fs;
use std::path::Path;

use super::*;

/// A staging directory holding `files`, as (path, contents).
fn staged(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    for (name, body) in files {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().expect("a parent")).expect("creating a directory");
        fs::write(path, body).expect("writing an asset");
    }
    dir
}

fn published(
    staging: &Path,
    fixed: &[&str],
    origin: Option<&str>,
) -> (tempfile::TempDir, Manifest) {
    let out = tempfile::tempdir().expect("a temporary directory");
    let fixed: Vec<String> = fixed.iter().map(|s| (*s).to_owned()).collect();
    let names = publish(
        staging,
        out.path(),
        Options {
            fixed: &fixed,
            origin,
        },
    )
    .expect("the assets publish");
    (out, names)
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap_or_else(|e| panic!("reading {name}: {e}"))
}

#[test]
fn a_name_carries_the_first_four_bytes_of_its_sha256_before_the_extension() {
    // SHA-256 of the empty string starts e3b0c442.
    assert_eq!(hashed_name("logo.png", b""), "logo.e3b0c442.png");
    assert_eq!(
        hashed_name("archive.tar.gz", b""),
        "archive.tar.e3b0c442.gz"
    );
    assert_eq!(hashed_name("LICENSE", b""), "LICENSE.e3b0c442");
    assert_eq!(
        hashed_name("fonts.v2/mono", b""),
        "fonts.v2/mono.e3b0c442",
        "a dot in a directory is not an extension"
    );
}

#[test]
fn css_references_are_found_in_url_and_import_but_not_comments_or_strings() {
    let css = r#"@import "base.css"; /* url(/gone.png) */ a { content: "url(/text)"; background: URL( '/a.png' ) } b { src: url(/b.woff2?v=1#x) } c { mask: my-url(/no) } d { x: url() }"#;
    let found: Vec<&str> = css_references(css).into_iter().map(|r| &css[r]).collect();
    assert_eq!(found, ["base.css", "/a.png", "/b.woff2?v=1#x"]);
}

#[test]
fn css_with_text_beyond_ascii_is_scanned_without_splitting_a_character() {
    let css = "/* ñ */ a::before { content: \"→\" } b { background: url(/é.png) }";
    let found: Vec<&str> = css_references(css).into_iter().map(|r| &css[r]).collect();
    assert_eq!(found, ["/é.png"]);
}

#[test]
fn json_strings_with_escapes_are_not_references() {
    let json = r#"{"src": "/a.png", "b": "\/b.png", "c": "plain"}"#;
    let found: Vec<&str> = json_references(json)
        .into_iter()
        .map(|r| &json[r])
        .collect();
    assert_eq!(found, ["src", "/a.png", "b", "c", "plain"]);
}

#[test]
fn a_target_is_a_root_path_a_relative_path_or_a_url_on_the_origin() {
    let origin = Some("https://example.com");
    let name = |reference: &str| target(reference, "css/site.css", origin).map(|(name, _)| name);
    assert_eq!(
        name("/fonts/mono.woff2").as_deref(),
        Some("fonts/mono.woff2")
    );
    assert_eq!(name("mono.woff2").as_deref(), Some("css/mono.woff2"));
    assert_eq!(name("../logo.png?v=2").as_deref(), Some("logo.png"));
    assert_eq!(
        name("https://example.com/logo.png").as_deref(),
        Some("logo.png")
    );
    for outside in [
        "https://other.example/logo.png",
        "https://example.com.evil/logo.png",
        "//cdn.example/logo.png",
        "data:image/png;base64,AAAA",
        "#fragment",
        "../../above.png",
        "/dir/",
    ] {
        assert_eq!(name(outside), None, "{outside}");
    }
}

#[test]
fn a_reference_keeps_its_form_and_suffix_and_changes_only_its_file_name() {
    let staging = staged(&[
        ("fonts/mono.woff2", "font"),
        (
            "css/site.css",
            "a{src:url(../fonts/mono.woff2?v=1#x)}b{src:url('/fonts/mono.woff2')}",
        ),
    ]);
    let (out, names) = published(staging.path(), &[], None);
    let font = &names["fonts/mono.woff2"];
    let file = font.rsplit('/').next().expect("a file name");
    assert_eq!(
        read(out.path(), &names["css/site.css"]),
        format!("a{{src:url(../fonts/{file}?v=1#x)}}b{{src:url('/fonts/{file}')}}")
    );
}

#[test]
fn a_stylesheets_name_changes_when_a_font_it_names_changes() {
    let css = "@font-face{src:url(/mono.woff2)}";
    let (_, before) = published(
        staged(&[("mono.woff2", "one"), ("style.css", css)]).path(),
        &[],
        None,
    );
    let (_, after) = published(
        staged(&[("mono.woff2", "two"), ("style.css", css)]).path(),
        &[],
        None,
    );
    assert_ne!(before["mono.woff2"], after["mono.woff2"]);
    assert_ne!(
        before["style.css"], after["style.css"],
        "the stylesheet's hash is taken after its references are rewritten"
    );
}

#[test]
fn a_web_manifest_points_its_icons_at_their_published_names() {
    let manifest = r#"{
  "start_url": "/",
  "display": "standalone",
  "icons": [{"src": "/icon.png", "sizes": "16x16"}, {"src": "https://example.com/big.png"}]
}"#;
    let staging = staged(&[
        ("icon.png", "a"),
        ("big.png", "b"),
        ("manifest.json", manifest),
    ]);
    let (out, names) = published(staging.path(), &[], Some("https://example.com"));
    let expected = manifest
        .replace("/icon.png", &format!("/{}", names["icon.png"]))
        .replace("/big.png", &format!("/{}", names["big.png"]));
    assert_eq!(read(out.path(), &names["manifest.json"]), expected);
}

#[test]
fn a_reference_to_nothing_staged_is_left_as_written() {
    let css =
        "a{background:url(/served-by-the-app.png)}b{background:url(https://cdn.example/x.png)}";
    let (out, names) = published(staged(&[("style.css", css)]).path(), &[], None);
    assert_eq!(read(out.path(), &names["style.css"]), css);
}

#[test]
fn fixed_assets_keep_their_names_and_every_other_name_is_hashed() {
    let staging = staged(&[("robots.txt", "User-agent: *"), ("logo.png", "png")]);
    let (out, names) = published(staging.path(), &["robots.txt"], None);
    assert_eq!(names["robots.txt"], "robots.txt");
    assert_eq!(names["logo.png"], hashed_name("logo.png", b"png"));
    assert!(out.path().join("robots.txt").is_file());
    assert!(
        !out.path().join("logo.png").exists(),
        "a hashed asset is not also published under its source name"
    );
    let written: Manifest = serde_json::from_str(&read(out.path(), crate::manifest::FILE))
        .expect("the manifest is JSON");
    assert_eq!(written, names, "the manifest is written beside the assets");
}

#[test]
fn a_fixed_asset_that_is_not_staged_is_refused() {
    let staging = staged(&[("robots.txt", "")]);
    let out = tempfile::tempdir().expect("a temporary directory");
    let fixed = ["favicon.ico".to_owned()];
    let error = publish(
        staging.path(),
        out.path(),
        Options {
            fixed: &fixed,
            origin: None,
        },
    )
    .expect_err("a missing fixed asset fails");
    assert!(error.to_string().contains("favicon.ico"), "{error}");
}

#[test]
fn stylesheets_that_import_each_other_are_refused_with_the_cycle() {
    let staging = staged(&[
        ("a.css", "@import \"b.css\";"),
        ("b.css", "@import url(a.css);"),
    ]);
    let out = tempfile::tempdir().expect("a temporary directory");
    let error = publish(staging.path(), out.path(), Options::default()).expect_err("a cycle fails");
    assert_eq!(
        error.to_string(),
        "assets name each other in a cycle: a.css -> b.css -> a.css"
    );
}

#[test]
fn an_asset_named_like_the_manifest_is_refused() {
    let staging = staged(&[(crate::manifest::FILE, "{}")]);
    let out = tempfile::tempdir().expect("a temporary directory");
    let fixed = [crate::manifest::FILE.to_owned()];
    let error = publish(
        staging.path(),
        out.path(),
        Options {
            fixed: &fixed,
            origin: None,
        },
    )
    .expect_err("the manifest's name is reserved");
    assert!(error.to_string().contains("the manifest"), "{error}");
}

#[test]
fn publishing_again_leaves_nothing_from_the_previous_run() {
    let out = tempfile::tempdir().expect("a temporary directory");
    let first = staged(&[("a.png", "one")]);
    publish(first.path(), out.path(), Options::default()).expect("the first run");
    let second = staged(&[("b.png", "two")]);
    let names = publish(second.path(), out.path(), Options::default()).expect("the second run");
    let mut files: Vec<_> = fs::read_dir(out.path())
        .expect("listing the output")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .into_string()
                .expect("UTF-8")
        })
        .collect();
    files.sort();
    assert_eq!(
        files,
        [names["b.png"].clone(), crate::manifest::FILE.to_owned()]
    );
}

#[test]
fn republishing_keeps_earlier_names_and_says_whether_anything_changed() {
    let out = tempfile::tempdir().expect("a temporary directory");
    let fixed = vec!["robots.txt".to_owned()];
    let options = Options {
        fixed: &fixed,
        origin: None,
    };
    let staging = staged(&[("style.css", "a {}"), ("robots.txt", "one")]);
    let first = republish(staging.path(), out.path(), options).expect("the first run");
    assert!(first.changed, "publishing into nothing is a change");

    let again = republish(staging.path(), out.path(), options).expect("the same again");
    assert!(!again.changed, "the same assets change nothing");

    fs::write(staging.path().join("style.css"), "b {}").expect("editing the stylesheet");
    let second = republish(staging.path(), out.path(), options).expect("the second run");
    assert!(second.changed, "a new stylesheet is a change");
    assert_ne!(first.manifest["style.css"], second.manifest["style.css"]);
    assert_eq!(
        read(out.path(), &first.manifest["style.css"]),
        "a {}",
        "a page rendered before still finds the stylesheet it links"
    );
    assert_eq!(read(out.path(), &second.manifest["style.css"]), "b {}");
    let manifest: Manifest =
        serde_json::from_str(&read(out.path(), crate::manifest::FILE)).expect("the manifest");
    assert_eq!(manifest, second.manifest);

    fs::write(staging.path().join("robots.txt"), "two").expect("editing a fixed asset");
    let third = republish(staging.path(), out.path(), options).expect("the third run");
    assert!(third.changed, "a fixed asset's new bytes are a change");
    assert_eq!(read(out.path(), "robots.txt"), "two");

    fs::remove_file(staging.path().join("robots.txt")).expect("removing a fixed asset");
    let fixed_none: Vec<String> = Vec::new();
    let fourth = republish(
        staging.path(),
        out.path(),
        Options {
            fixed: &fixed_none,
            origin: None,
        },
    )
    .expect("the fourth run");
    assert!(fourth.changed, "a fixed asset removed is a change");
    assert!(
        !out.path().join("robots.txt").exists(),
        "a removed fixed asset is no longer published"
    );

    fs::write(staging.path().join("robots.txt"), "three").expect("restoring the asset");
    republish(staging.path(), out.path(), options).expect("published fixed again");
    let fifth = republish(
        staging.path(),
        out.path(),
        Options {
            fixed: &fixed_none,
            origin: None,
        },
    )
    .expect("published hashed");
    assert_ne!(fifth.manifest["robots.txt"], "robots.txt");
    assert!(
        !out.path().join("robots.txt").exists(),
        "an asset no longer fixed leaves no copy at its fixed name"
    );
}
