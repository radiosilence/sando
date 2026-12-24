//! `sdo new` as a script runs it. `mise run new` builds what it writes.

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn sdo(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sdo"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .expect("running sdo")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_site_is_written_that_sdo_accepts() {
    let dir = tempfile::tempdir().expect("a directory");
    for args in [
        &["new", "shop", "--template=askamastar", "--deploy=binary"][..],
        &[
            "new",
            "shops",
            "--template=askamastar",
            "--deploy=binary",
            "--state=redis",
        ],
        &[
            "new",
            "shop-image",
            "--template=askamastar",
            "--deploy=container",
            "--state=redis",
        ],
        &[
            "new",
            "worker-shop",
            "--template=askamastar",
            "--deploy=workers",
        ],
        &[
            "new",
            "shop-on-the-kit",
            "--template=askamastar",
            "--deploy=workers",
            "--look=koan",
        ],
        &["new", "page", "--template=minimal", "--deploy=container"],
        &[
            "new",
            "page-on-the-kit",
            "--template=minimal",
            "--deploy=binary",
            "--look=koan",
        ],
        &[
            "new",
            "pages",
            "--template",
            "static",
            "--deploy",
            "workers",
            "--locales",
            "en-GB,fr-FR,ar-EG",
        ],
    ] {
        let made = sdo(dir.path(), args);
        assert!(made.status.success(), "{}", stderr(&made));
        let site = dir.path().join(args[1]);
        assert!(site.join(".git").is_dir(), "{args:?} makes a repository");
        let check = sdo(&site, &["check"]);
        assert!(check.status.success(), "{}", stderr(&check));
        let check = String::from_utf8_lossy(&check.stdout).into_owned();
        assert!(
            check.contains(&format!("app: cargo package {}", args[1])),
            "{check}"
        );
    }
    let french = fs::read_to_string(dir.path().join("pages/locales/fr-FR/messages.po"));
    let french = french.expect("a language the example lacks has a catalogue");
    assert!(french.contains("msgid \"Hello\"\nmsgstr \"\""), "{french}");
    assert!(!dir.path().join("pages/locales/de-DE").exists());
}

#[test]
fn a_flag_that_is_missing_or_wrong_is_named_and_nothing_is_written() {
    let dir = tempfile::tempdir().expect("a directory");
    for (args, says) in [
        (&["new"][..], "sdo new DIR"),
        (&["new", "site"], "--template is needed"),
        (
            &["new", "site", "--template", "static"],
            "--deploy is needed",
        ),
        (
            &[
                "new",
                "site",
                "--template",
                "askamastar",
                "--deploy",
                "files",
            ],
            "which takes binary",
        ),
        (
            &[
                "new",
                "site",
                "--template=askamastar",
                "--deploy=workers",
                "--state=redis",
            ],
            "--state is for",
        ),
        (
            &[
                "new",
                "site",
                "--template=askamastar",
                "--deploy=binary",
                "--locales=en-GB",
            ],
            "--locales is for",
        ),
        (
            &[
                "new",
                "site",
                "--template",
                "static",
                "--deploy",
                "files",
                "--locales",
                "en-gb",
            ],
            "en-GB",
        ),
        (
            &["new", "my.site", "--template=askamastar", "--deploy=binary"],
            "--name",
        ),
    ] {
        let refused = sdo(dir.path(), args);
        assert!(!refused.status.success(), "{args:?} is refused");
        assert!(stderr(&refused).contains(says), "{}", stderr(&refused));
    }
    let left = fs::read_dir(dir.path()).expect("the directory").count();
    assert_eq!(left, 0);
}

#[test]
fn a_directory_with_something_in_it_is_left_alone() {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("notes.txt"), "mine").expect("a file");
    let refused = sdo(
        dir.path(),
        &["new", ".", "--template", "askamastar", "--name", "site"],
    );
    assert!(
        stderr(&refused).contains("not empty"),
        "{}",
        stderr(&refused)
    );
    let left = fs::read_dir(dir.path()).expect("the directory").count();
    assert_eq!(left, 1);
}
