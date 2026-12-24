//! Watching the site: every directory under its root that git would not
//! ignore, and the staging directory, which steps write to and which sits
//! under the ignored `target/`.
//!
//! Directories are watched one by one rather than recursively, so an ignored
//! tree costs nothing: inotify needs a watch for every directory, and
//! `target/` alone can hold tens of thousands. A directory created later is
//! watched when its creation is seen. On macOS each tree is watched whole
//! instead, and what is in no directory that would be watched is passed over:
//! see [`WHOLE`].
//!
//! Events arrive in bursts (an editor's save is a write, a rename and a
//! metadata change), so they are gathered until the files have been quiet
//! for [`QUIET`], and passed on as one batch of paths. A file that came and
//! went within a burst is not among them, since nothing can read it: `ln -sfn`
//! makes one beside the link, and a step that runs it where it watches would
//! never be done.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context as _;
use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder, gitconfig_excludes_path};
use notify::{EventKind, PathOp, RecommendedWatcher, Watcher as _};
use tokio::sync::mpsc;
use tokio::time::Instant;

/// How long the files must be quiet before a batch is passed on.
const QUIET: Duration = Duration::from_millis(40);
/// The longest a batch waits for quiet, for a tool that writes continuously.
const LONGEST: Duration = Duration::from_millis(300);

/// Whether a tree is watched as one. FSEvents sees all of a tree whatever it is
/// asked, and keeps every directory above each path it is given open, so a
/// repository of a thousand directories, given one by one, came to more open
/// files (10,240) than macOS lets a process have and still start another.
const WHOLE: bool = cfg!(target_os = "macos");

/// Starts watching, returning batches of changed paths, each canonical.
///
/// Each of `roots` is watched as git sees it (the site, and a package the app
/// depends on by path from elsewhere); each of `files` outside them by its
/// directory alone, so naming a file at the top of a repository does not
/// watch the repository; `staging` is watched whole, ignore rules or not;
/// `excluded` (the cargo target directory, `dist/`) is never watched,
/// whatever git says.
pub fn spawn(
    roots: &[PathBuf],
    files: &[PathBuf],
    staging: &Path,
    excluded: Vec<PathBuf>,
) -> anyhow::Result<mpsc::UnboundedReceiver<Vec<PathBuf>>> {
    let (raw, mut events) = mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = raw.send(event);
    })
    .context("starting the file watcher")?;
    let mut rules = Rules::new(roots, staging, excluded);
    let mut watched = HashSet::new();
    let mut dirs = Vec::new();
    // Every file there is, by which one that has gone is known to have been.
    let mut seen: HashSet<PathBuf> = files.iter().cloned().collect();
    for root in roots {
        rules.walk(root, &mut dirs, &mut seen);
    }
    rules.walk(staging, &mut dirs, &mut seen);
    let mut walked: Vec<PathBuf> = roots.to_vec();
    walked.push(staging.to_owned());
    // Named for themselves, where there is no ignore rule to ask.
    let alone: HashSet<PathBuf> = files
        .iter()
        .filter(|file| !walked.iter().any(|root| file.starts_with(root)))
        .cloned()
        .collect();
    dirs.extend(
        files
            .iter()
            .filter_map(|file| file.parent())
            .filter(|dir| !walked.iter().any(|root| dir.starts_with(root)))
            .map(Path::to_owned),
    );
    dirs.sort();
    dirs.dedup();
    if WHOLE {
        let trees = walked.iter().cloned().map(PathOp::watch_recursive);
        watcher
            .update_paths(trees.collect())
            .map_err(|error| anyhow::anyhow!("watching {error:?}"))?;
    }
    add(&mut watcher, &mut watched, &walked, dirs)?;

    let (batches, receiver) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut warned = false;
        while let Some(first) = events.recv().await {
            let mut paths = BTreeSet::new();
            if !collect(first, &watched, &seen, &mut paths, &mut warned) {
                continue;
            }
            let deadline = Instant::now() + LONGEST;
            let mut quiet = Instant::now() + QUIET;
            // The clock is read each time round, since a build writing to an
            // ignored directory of a tree watched whole always has another.
            while Instant::now() < quiet.min(deadline)
                && let Ok(Some(event)) =
                    tokio::time::timeout_at(quiet.min(deadline), events.recv()).await
            {
                if collect(event, &watched, &seen, &mut paths, &mut warned) {
                    quiet = Instant::now() + QUIET;
                }
            }
            let mut found = Vec::new();
            let mut changed = Vec::new();
            for path in paths {
                if path.is_dir() {
                    // Beside a file watched on its own, nothing more is.
                    if rules.ignored(&path, true)
                        || !walked.iter().any(|root| path.starts_with(root))
                    {
                        continue;
                    }
                    // Watched afresh even if it was before: a directory
                    // removed and made again (a branch switched and back) is
                    // a new directory to inotify, which dropped the old watch.
                    rules.walk(&path, &mut found, &mut seen);
                } else if watched.contains(&path) {
                    let gone: Vec<_> = watched
                        .iter()
                        .filter(|dir| dir.starts_with(&path))
                        .cloned()
                        .collect();
                    for dir in gone {
                        watched.remove(&dir);
                        let _ = watcher.unwatch(&dir);
                    }
                    if rules.ignored(&path, true) {
                        continue;
                    }
                } else if path.exists() {
                    if !alone.contains(&path) && rules.ignored(&path, false) {
                        continue;
                    }
                    seen.insert(path.clone());
                } else if !seen.remove(&path)
                    || (!alone.contains(&path) && rules.ignored(&path, false))
                {
                    continue;
                }
                changed.push(path);
            }
            if let Err(error) = add(&mut watcher, &mut watched, &walked, found) {
                crate::status::warn(format_args!("{error:#}"));
            }
            if !changed.is_empty() && batches.send(changed).is_err() {
                break;
            }
        }
    });
    Ok(receiver)
}

/// Watches `dirs`, but for those in one of `trees` that is watched whole.
fn add(
    watcher: &mut RecommendedWatcher,
    watched: &mut HashSet<PathBuf>,
    trees: &[PathBuf],
    mut dirs: Vec<PathBuf>,
) -> anyhow::Result<()> {
    watched.extend(dirs.iter().cloned());
    dirs.retain(|dir| !WHOLE || !trees.iter().any(|tree| dir.starts_with(tree)));
    if dirs.is_empty() {
        return Ok(());
    }
    watcher
        .update_paths(dirs.into_iter().map(PathOp::watch_non_recursive).collect())
        .map_err(|error| anyhow::anyhow!("watching {error:?}"))
}

/// Adds the paths of `event` that are one of the directories `watched` or are
/// in one, and returns whether there were any.
///
/// When the system says that it dropped events, any file `seen` may have
/// changed and any directory have a new one, so all of them are added: those
/// below the path it names, which may be above a tree, or every one if it names
/// none, as inotify does.
fn collect(
    event: notify::Result<notify::Event>,
    watched: &HashSet<PathBuf>,
    seen: &HashSet<PathBuf>,
    paths: &mut BTreeSet<PathBuf>,
    warned: &mut bool,
) -> bool {
    match event {
        Ok(event) if event.need_rescan() => {
            let below = |path: &&PathBuf| {
                event.paths.is_empty() || event.paths.iter().any(|top| path.starts_with(top))
            };
            let mut found = watched.iter().chain(seen).filter(below).cloned().peekable();
            let any = found.peek().is_some();
            paths.extend(found);
            any
        }
        Ok(event) if !matches!(event.kind, EventKind::Access(_)) => {
            let near = |path: &PathBuf| {
                watched.contains(path) || path.parent().is_some_and(|dir| watched.contains(dir))
            };
            let mut found = event.paths.into_iter().filter(near).peekable();
            let any = found.peek().is_some();
            paths.extend(found);
            any
        }
        Ok(_) => false,
        Err(error) => {
            if !*warned {
                *warned = true;
                crate::status::warn(format_args!("the file watcher reported: {error}"));
            }
            false
        }
    }
}

/// What is not watched: git's ignore rules, hidden files and editors'
/// temporary files, and the excluded directories; but never the staging
/// directory.
pub struct Rules {
    roots: Vec<PathBuf>,
    staging: PathBuf,
    excluded: Vec<PathBuf>,
    /// Each directory's `.gitignore`, by directory.
    nested: BTreeMap<PathBuf, Gitignore>,
    /// Each repository's `info/exclude` and the user's global excludes file,
    /// by the repository's top directory, which apply below everything
    /// nested does.
    repositories: BTreeMap<PathBuf, Gitignore>,
}

impl Rules {
    pub fn new(roots: &[PathBuf], staging: &Path, excluded: Vec<PathBuf>) -> Self {
        let mut rules = Self {
            roots: roots.to_vec(),
            staging: staging.to_owned(),
            excluded,
            nested: BTreeMap::new(),
            repositories: BTreeMap::new(),
        };
        for root in roots {
            // The repository may start above the root, and its ignore files
            // there apply below it.
            let Some(top) = root.ancestors().find(|dir| dir.join(".git").exists()) else {
                continue;
            };
            for dir in root
                .ancestors()
                .skip(1)
                .take_while(|dir| dir.starts_with(top))
            {
                rules.load(dir);
            }
            if rules.repositories.contains_key(top) {
                continue;
            }
            let mut builder = GitignoreBuilder::new(top);
            if let Some(exclude) = info_exclude(top) {
                builder.add(exclude);
            }
            if let Some(global) = gitconfig_excludes_path() {
                builder.add(global);
            }
            if let Ok(matcher) = builder.build() {
                rules.repositories.insert(top.to_owned(), matcher);
            }
        }
        rules
    }

    fn load(&mut self, dir: &Path) {
        let file = dir.join(".gitignore");
        if file.is_file() {
            self.nested.insert(dir.to_owned(), Gitignore::new(&file).0);
        }
    }

    /// Every directory from `dir` down that is not ignored, and the files in
    /// them, loading the ignore files found on the way.
    fn walk(&mut self, dir: &Path, out: &mut Vec<PathBuf>, files: &mut HashSet<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        self.load(dir);
        out.push(dir.to_owned());
        for entry in entries.flatten() {
            let path = entry.path();
            // A symbolic link is not followed: it leads out of the site, or
            // back into it.
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                files.insert(path);
            } else if !self.ignored(&path, true) {
                self.walk(&path, out, files);
            }
        }
    }

    pub fn ignored(&self, path: &Path, is_dir: bool) -> bool {
        if path.starts_with(&self.staging) {
            return false;
        }
        if self.excluded.iter().any(|dir| path.starts_with(dir)) {
            return true;
        }
        let Some(relative) = self
            .roots
            .iter()
            .filter_map(|root| path.strip_prefix(root).ok())
            .min_by_key(|relative| relative.components().count())
        else {
            return true;
        };
        if relative
            .components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        {
            return true;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        // Vim's swap files and its write test, and backups ending in `~`.
        if name.ends_with('~') || name.ends_with(".swp") || name.ends_with(".swx") || name == "4913"
        {
            return true;
        }
        for dir in path.ancestors().skip(1) {
            if let Some(matcher) = self.nested.get(dir) {
                match matcher.matched_path_or_any_parents(path, is_dir) {
                    Match::Ignore(_) => return true,
                    Match::Whitelist(_) => return false,
                    Match::None => {}
                }
            }
        }
        self.repositories
            .iter()
            .filter(|(top, _)| path.starts_with(top))
            .any(|(_, matcher)| {
                matches!(
                    matcher.matched_path_or_any_parents(path, is_dir),
                    Match::Ignore(_)
                )
            })
    }
}

/// The repository's `info/exclude`, for a `.git` directory or for a
/// worktree's `.git` file, whose `gitdir` holds a `commondir`.
fn info_exclude(top: &Path) -> Option<PathBuf> {
    let git = top.join(".git");
    let common = if git.is_dir() {
        git
    } else {
        let text = std::fs::read_to_string(&git).ok()?;
        let gitdir = top.join(text.strip_prefix("gitdir:")?.trim());
        match std::fs::read_to_string(gitdir.join("commondir")) {
            Ok(common) => gitdir.join(common.trim()),
            Err(_) => gitdir,
        }
    };
    let exclude = common.join("info/exclude");
    exclude.is_file().then_some(exclude)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path();
        std::fs::create_dir(root.join(".git")).expect("a repository");
        for path in [
            "src",
            "target/sando/dev/assets",
            "node_modules/x",
            "content/drafts",
        ] {
            std::fs::create_dir_all(root.join(path)).expect("creating a directory");
        }
        std::fs::write(root.join(".gitignore"), "target\nnode_modules\n*.log\n")
            .expect("writing .gitignore");
        std::fs::write(root.join("content/.gitignore"), "drafts/\n").expect("writing .gitignore");
        dir
    }

    #[test]
    fn git_ignores_hidden_files_and_editor_files_are_not_watched_but_staging_is() {
        let dir = site();
        let root = dir.path();
        let staging = root.join("target/sando/dev/assets");
        let mut rules = Rules::new(&[root.to_owned()], &staging, vec![root.join("dist")]);
        let mut dirs = Vec::new();
        rules.walk(root, &mut dirs, &mut HashSet::new());

        assert!(dirs.contains(&root.join("src")));
        assert!(!dirs.iter().any(|d| d.starts_with(root.join("target"))));
        assert!(
            !dirs
                .iter()
                .any(|d| d.starts_with(root.join("node_modules")))
        );
        assert!(!dirs.contains(&root.join("content/drafts")), "{dirs:?}");
        assert!(!dirs.iter().any(|d| d.starts_with(root.join(".git"))));

        assert!(!rules.ignored(&root.join("src/main.rs"), false));
        assert!(rules.ignored(&root.join("server.log"), false));
        assert!(rules.ignored(&root.join("src/.main.rs.swp"), false));
        assert!(rules.ignored(&root.join("src/main.rs~"), false));
        assert!(rules.ignored(&root.join("dist/index.html"), false));
        assert!(!rules.ignored(&staging.join("style.css"), false));
    }

    /// Everything that has changed, once `path` is among it.
    async fn until(
        batches: &mut mpsc::UnboundedReceiver<Vec<PathBuf>>,
        path: &Path,
    ) -> BTreeSet<PathBuf> {
        let mut changed = BTreeSet::new();
        while !changed.contains(path) {
            let batch = tokio::time::timeout(Duration::from_secs(10), batches.recv()).await;
            changed.extend(batch.expect("a change").expect("the watcher"));
        }
        changed
    }

    #[tokio::test]
    async fn a_file_that_comes_and_goes_is_no_change_but_one_that_goes_is() {
        let dir = site();
        let root = dir.path().canonicalize().expect("the site");
        let [old, new, passing] = ["old.rs", "new.rs", "passing"].map(|f| root.join("src").join(f));
        std::fs::write(&old, "").expect("a file");
        let staging = root.join("target/sando/dev/assets");
        let mut batches =
            spawn(std::slice::from_ref(&root), &[], &staging, Vec::new()).expect("a watcher");

        std::fs::write(&passing, "").expect("a file");
        std::fs::remove_file(&passing).expect("its removal");
        std::fs::write(&new, "").expect("a file");
        let changed = until(&mut batches, &new).await;
        assert!(!changed.contains(&passing), "{changed:?}");

        std::fs::remove_file(&old).expect("its removal");
        until(&mut batches, &old).await;
        std::fs::remove_file(&new).expect("its removal");
        until(&mut batches, &new).await;
    }

    #[tokio::test]
    async fn an_ignored_directory_written_to_without_end_holds_no_change_back() {
        let dir = site();
        let root = dir.path().canonicalize().expect("the site");
        let staging = root.join("target/sando/dev/assets");
        let mut batches =
            spawn(std::slice::from_ref(&root), &[], &staging, Vec::new()).expect("a watcher");
        let busy = root.join("target/debug");
        std::fs::create_dir(&busy).expect("a directory");
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = std::thread::spawn({
            let (busy, done) = (busy.clone(), done.clone());
            move || {
                for n in 0.. {
                    if done.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    std::fs::write(busy.join(format!("{}", n % 50)), "").expect("a file");
                }
            }
        });

        // In a directory made since, too.
        let made = root.join("src/pages");
        std::fs::create_dir(&made).expect("a directory");
        let mut changed = until(&mut batches, &made).await;
        let page = made.join("index.rs");
        std::fs::write(&page, "").expect("a file");
        changed.extend(until(&mut batches, &page).await);
        std::fs::write(staging.join("style.css"), "").expect("a file");
        changed.extend(until(&mut batches, &staging.join("style.css")).await);

        done.store(true, std::sync::atomic::Ordering::Relaxed);
        writer.join().expect("the writer");
        assert!(
            !changed.iter().any(|path| path.starts_with(&busy)),
            "{changed:?}"
        );
    }

    #[test]
    fn events_that_were_dropped_may_have_been_about_anything() {
        let [site, src, file, other] =
            ["/w/site", "/w/site/src", "/w/site/src/main.rs", "/other"].map(PathBuf::from);
        let watched = HashSet::from([site.clone(), src.clone(), other.clone()]);
        let seen = HashSet::from([file.clone()]);
        let added = |tops: &[&str]| {
            let dropped =
                notify::Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
            let dropped = tops
                .iter()
                .fold(dropped, |event, top| event.add_path(top.into()));
            let mut paths = BTreeSet::new();
            let any = collect(Ok(dropped), &watched, &seen, &mut paths, &mut false);
            assert_eq!(any, !paths.is_empty());
            paths
        };
        assert_eq!(added(&["/w/site/src"]), [src.clone(), file.clone()].into());
        assert_eq!(
            added(&["/w"]),
            [site.clone(), src.clone(), file.clone()].into()
        );
        assert_eq!(added(&[]), [site, src, file, other].into());
        assert!(added(&["/elsewhere"]).is_empty());
    }

    #[tokio::test]
    async fn a_program_can_be_started_while_a_large_repository_is_watched() {
        let dir = site();
        let root = dir.path().canonicalize().expect("the site");
        let deep = root.join("a/b/c/d/e/f/g/h");
        for n in 0..1_300 {
            std::fs::create_dir_all(deep.join(n.to_string())).expect("a directory");
        }
        let staging = root.join("target/sando/dev/assets");
        let mut batches =
            spawn(std::slice::from_ref(&root), &[], &staging, Vec::new()).expect("a watcher");

        let ran = std::process::Command::new("true").output();
        assert!(ran.expect("a program started").status.success());
        let file = deep.join("1299/file");
        std::fs::write(&file, "").expect("a file");
        until(&mut batches, &file).await;
    }

    #[tokio::test]
    async fn a_file_named_outside_the_site_is_watched_and_its_neighbours_are_not() {
        let (dir, elsewhere) = (site(), tempfile::tempdir().expect("a directory"));
        let root = dir.path().canonicalize().expect("the site");
        let elsewhere = elsewhere.path().canonicalize().expect("the directory");
        let [named, beside] = ["named.md", "beside.md"].map(|file| elsewhere.join(file));
        std::fs::write(&named, "").expect("a file");
        let staging = root.join("target/sando/dev/assets");
        let files = std::slice::from_ref(&named);
        let mut batches =
            spawn(std::slice::from_ref(&root), files, &staging, Vec::new()).expect("a watcher");

        std::fs::write(&beside, "").expect("a file");
        std::fs::write(&named, "edited").expect("an edit");
        let changed = until(&mut batches, &named).await;
        assert!(!changed.contains(&beside), "{changed:?}");
    }
}
