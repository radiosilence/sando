//! `sdo upgrade` end to end, on a repository of two workspaces and against a
//! registry of its own: a directory that cargo takes for crates.io, with
//! releases that are a line of Rust each.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::process::{Command, Output};

use tempfile::TempDir;

/// A release: its name, its version, its dependencies and its code.
type Release<'a> = (&'a str, &'a str, &'a str, &'a str);

const OLD: [Release; 4] = [
    ("sando", "0.12.0", "", ""),
    ("askama_datastar", "0.3.3", "", "pub struct Html;"),
    (
        "askamastar",
        "0.7.0",
        "askama_datastar = \"0.3.3\"",
        "pub fn page() -> askama_datastar::Html { askama_datastar::Html }",
    ),
    (
        "koan-kit-web",
        "0.31.0",
        "askama_datastar = \"0.3.3\"",
        "pub fn button() -> askama_datastar::Html { askama_datastar::Html }",
    ),
];

const MANIFEST: &str = r#"[package]
name = "site"
edition = "2024"

[dependencies]
# The pages.
askamastar   = "0.7.0" # typed addresses
koan-kit-web = "0.31.0"
"#;

const MISE: &str = "[tools]\n\"github:radiosilence/sando\" = \"latest\"\n";

struct Repository {
    dir: TempDir,
}

impl Repository {
    /// One that was locked when there was only [`OLD`], and `new` came after.
    fn new(new: &[Release]) -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let made = Self { dir };
        let registry = made.dir.path().join("registry");
        made.write(
            "home/config.toml",
            &format!(
                "[source.crates-io]\nreplace-with = \"own\"\n[source.own]\ndirectory = {:?}\n",
                registry.display().to_string()
            ),
        );
        // `cargo info` asks no directory, so this answers in its place.
        made.write(
            "home/cargo",
            &format!(
                "#!/bin/sh\n[ \"$1 $3\" = \"info --color=never\" ] && exec cat \"$CARGO_HOME/latest/$4\"\nexec {:?} \"$@\"\n",
                env!("CARGO")
            ),
        );
        fs::set_permissions(
            made.dir.path().join("home/cargo"),
            Permissions::from_mode(0o755),
        )
        .expect("making it executable");
        made.release(&OLD);
        made.write("site/Cargo.toml", MANIFEST);
        made.write("site/mise.toml", MISE);
        made.write(
            "site/src/lib.rs",
            "pub fn both() {\n    drop([askamastar::page(), koan_kit_web::button()]);\n}\n",
        );
        made.write("site/src/routes/index/-more.rs", "");
        made.write(
            "site/src/routes.rs",
            "//! Written by `sdo` from the files in `routes/`, some time ago.\n",
        );
        made.write(
            "site/changelog.d/unreleased/added/1-site.md",
            "- **A site.**\n",
        );
        made.write(
            "site/docs/Cargo.toml",
            "[package]\nname = \"docs\"\nedition = \"2024\"\n\n[workspace]\n\n\
             [dependencies]\naskama_datastar = \"0.3\"\nsite = { path = \"..\" }\n",
        );
        made.write("site/docs/src/lib.rs", "");
        for workspace in ["site", "site/docs"] {
            let output = made
                .command(env!("CARGO"))
                .arg("generate-lockfile")
                .current_dir(made.dir.path().join(workspace))
                .output()
                .expect("running cargo");
            assert!(output.status.success(), "{output:?}");
        }
        made.git("init --quiet");
        made.commit();
        made.release(new);
        made
    }

    fn release(&self, releases: &[Release]) {
        for (name, version, dependencies, code) in releases {
            let dir = format!("registry/{name}-{version}");
            self.write(
                &format!("home/latest/{name}"),
                &format!("{name}\nversion: {version}\n"),
            );
            self.write(
                &format!("{dir}/Cargo.toml"),
                &format!(
                    "[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2024\"\n\n\
                     [dependencies]\n{dependencies}\n"
                ),
            );
            self.write(&format!("{dir}/src/lib.rs"), code);
            self.write(&format!("{dir}/.cargo-checksum.json"), "{\"files\":{}}");
        }
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.dir.path().join(path);
        fs::create_dir_all(path.parent().expect("a directory")).expect("making a directory");
        fs::write(path, text).expect("writing a file");
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.dir.path().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    /// Every file of the repository but what cargo built.
    fn everything(&self) -> Vec<(String, String)> {
        let mut all = Vec::new();
        let mut dirs = vec!["site".to_owned()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(self.dir.path().join(&dir)).expect("a directory") {
                let entry = entry.expect("an entry");
                let path = format!("{dir}/{}", entry.file_name().to_string_lossy());
                if entry.file_name() == ".git" {
                    continue;
                }
                if entry.path().is_dir() {
                    dirs.push(path);
                } else {
                    all.push((path.clone(), self.read(&path)));
                }
            }
        }
        all.sort();
        all
    }

    fn git(&self, args: &str) {
        let status = self.command("git").args(args.split(' ')).status();
        assert!(status.expect("running git").success(), "git {args}");
    }

    fn commit(&self) {
        self.git("add .");
        self.git(
            "-c user.name=site -c user.email=site@localhost -c commit.gpgSign=false \
             -c core.hooksPath=/dev/null commit --quiet --message=site",
        );
    }

    /// A command whose cargo has this registry and no other.
    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env("CARGO_HOME", self.dir.path().join("home"))
            .env("CARGO", self.dir.path().join("home/cargo"))
            .env("CARGO_TARGET_DIR", self.dir.path().join("target"))
            .current_dir(self.dir.path().join("site"));
        command
    }

    fn upgrade(&self, args: &[&str]) -> Output {
        let output = self
            .command(env!("CARGO_BIN_EXE_sdo"))
            .arg("upgrade")
            .args(args)
            .output()
            .expect("running sdo");
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        output
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

const DATASTAR: Release = ("askama_datastar", "0.3.4", "", "pub struct Html;");
const KIT: Release = (
    "koan-kit-web",
    "0.31.2",
    "askama_datastar = \"0.3.3\"",
    "pub fn button() -> askama_datastar::Html { askama_datastar::Html }",
);

#[test]
fn everything_is_moved_together_and_then_there_is_nothing_to_do() {
    let askamastar = (
        "askamastar",
        "0.9.0",
        "askama_datastar = \"0.3.4\"",
        "pub fn page() -> askama_datastar::Html { askama_datastar::Html }",
    );
    let made = Repository::new(&[DATASTAR, askamastar, KIT]);

    let before = made.everything();
    let check = made.upgrade(&["--check"]);
    assert_eq!(check.status.code(), Some(3));
    assert_eq!(
        stdout(&check),
        "Cargo.lock: askama_datastar 0.3.3 -> 0.3.4\n\
         Cargo.lock: askamastar 0.7.0 -> 0.9.0\n\
         Cargo.lock: koan-kit-web 0.31.0 -> 0.31.2\n\
         docs/Cargo.lock: askama_datastar 0.3.3 -> 0.3.4\n\
         docs/Cargo.lock: askamastar 0.7.0 -> 0.9.0\n\
         docs/Cargo.lock: koan-kit-web 0.31.0 -> 0.31.2\n"
    );
    assert_eq!(made.everything(), before, "--check changes nothing");

    let upgraded = made.upgrade(&[]);
    assert!(upgraded.status.success());
    let said = stderr(&upgraded);
    let moved = "askamastar 0.7.0 -> 0.9.0, https://github.com/radiosilence/askamastar/releases";
    assert!(said.contains(moved), "{said}");
    assert_eq!(
        made.read("site/Cargo.toml"),
        MANIFEST.replace("0.7.0", "0.9.0"),
        "the kit's requirement admits its latest"
    );
    assert_eq!(made.read("site/mise.toml"), MISE);
    assert_eq!(
        made.read("site/changelog.d/unreleased/internal/askamastar-0.9.0.md"),
        "- **askamastar 0.9.0, askama_datastar 0.3.4, koan-kit-web 0.31.2.** \
         From 0.7.0, 0.3.3, 0.31.0.\n"
    );
    for lock in ["site/Cargo.lock", "site/docs/Cargo.lock"] {
        let lock = made.read(lock);
        assert!(lock.contains("0.9.0") && !lock.contains("0.7.0"), "{lock}");
    }
    assert!(!made.read("site/src/routes.rs").contains("some time ago"));

    made.commit();
    let after = made.everything();
    for args in [&["--check"][..], &[]] {
        let again = made.upgrade(args);
        assert!(again.status.success());
        assert_eq!(stdout(&again), "");
    }
    assert_eq!(made.everything(), after);
}

#[test]
fn two_versions_of_askama_datastar_are_refused_and_nothing_is_changed() {
    let datastar = ("askama_datastar", "0.4.0", "", "pub struct Html;");
    let askamastar = ("askamastar", "0.9.0", "askama_datastar = \"0.4.0\"", "");
    let made = Repository::new(&[datastar, askamastar, KIT]);

    let before = made.everything();
    let refused = made.upgrade(&[]);
    assert_eq!(refused.status.code(), Some(1));
    let said = stderr(&refused);
    assert!(
        said.contains(
            "Cargo.lock would still have askama_datastar@0.3.3, for koan-kit-web v0.31.2"
        ),
        "{said}"
    );
    assert_eq!(made.everything(), before);

    made.git("rm --quiet --cached Cargo.lock docs/Cargo.lock");
    let untold = made.upgrade(&["--check"]);
    assert_eq!(
        untold.status.code(),
        Some(1),
        "no lockfile says what it has"
    );
}

#[test]
fn what_does_not_compile_is_left_with_what_the_changelogs_say() {
    let askamastar = ("askamastar", "0.9.0", "askama_datastar = \"0.3.4\"", "");
    let made = Repository::new(&[DATASTAR, askamastar]);

    let failed = made.upgrade(&[]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(made.read("site/Cargo.toml").contains("0.9.0"));
    let said = stderr(&failed);
    assert!(
        said.contains("Cargo.toml does not compile with the latest releases"),
        "{said}"
    );
    assert!(
        said.contains("askamastar/releases") && !said.contains("koan-kit-web/"),
        "{said}"
    );

    // It is at the latest now, and compiles no better.
    let before = made.everything();
    let again = made.upgrade(&[]);
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr(&again).contains("not committed"));
    assert_eq!(made.everything(), before);
}
