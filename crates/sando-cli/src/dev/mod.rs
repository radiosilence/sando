//! `sdo dev`: the app built and run behind a proxy that holds the port, and
//! every change brought into the open pages in place.
//!
//! A change is sorted by what it touches. An asset is republished; a file a
//! step watches runs the step; anything else in the app's packages is built
//! with cargo, and the result started beside the running instance, which the
//! proxy then swaps for it. When cargo compiled nothing, the change was to a
//! file the app reads as it runs (Typst, Markdown, a catalogue), and the same
//! binary is started again. A template edit that changes only literal text is
//! also shown at once, before the build finishes ([`literal`]). A change to the
//! files of `[routes]` has their module written before that build.
//!
//! Each of these ends by telling every page to fetch itself again and morph
//! the result into what is on screen (`client.js`).

mod cargo;
mod instance;
mod literal;
mod page;
mod proxy;
mod watch;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{File, TryLockError};
use std::io::Write as _;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, bail};
use globset::{Glob, GlobSet, GlobSetBuilder};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use sando::config::{Launch, Project};
use sando::pipeline::republish;
use serde::Deserialize;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::app::probe_addr;
use crate::listen::Listen;
use crate::routes::{self, Edit};
use crate::{assets, status};
use instance::Instance;
use proxy::Shared;

/// Something that went wrong, as a page shows it over itself.
#[derive(Debug, Clone)]
pub struct Failure {
    pub title: String,
    pub detail: String,
}

/// A session's own directory, in the site's: its assets and its lock.
const DIR: &str = "target/sando/dev";

pub fn run(project: Project, listen: Listen) -> anyhow::Result<ExitCode> {
    // Held until the session ends, and taken before the port, or a second
    // session would be offered another one.
    let mut lock = lock(&project.root)?;
    let Some(listener) = listen.bind(project.config.dev.addr)? else {
        return Ok(ExitCode::FAILURE);
    };
    let shown = probe_addr(listener.local_addr().context("reading the address")?);
    write!(lock, "{shown}").context("writing the session's address")?;
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?
        .block_on(session(project, listener, shown))
}

/// The site's lock, which holds the address of the session that has it. Two
/// sessions would clear and write the same directories.
fn lock(root: &Path) -> anyhow::Result<File> {
    let dir = root.join(DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join("lock");
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    if let Err(TryLockError::WouldBlock) = file.try_lock() {
        let addr = std::fs::read_to_string(&path).unwrap_or_default();
        if addr.is_empty() {
            bail!("`sdo dev` is already running for this site");
        }
        bail!("`sdo dev` is already running for this site, on http://{addr}");
    }
    // Any other error is a file system without locks, where nothing guards
    // against a second session.
    file.set_len(0)
        .with_context(|| format!("clearing {}", path.display()))?;
    Ok(file)
}

async fn session(
    project: Project,
    listener: TcpListener,
    shown: SocketAddr,
) -> anyhow::Result<ExitCode> {
    listener
        .set_nonblocking(true)
        .context("preparing the listener")?;
    let listener = tokio::net::TcpListener::from_std(listener).context("preparing the listener")?;
    let project = Arc::new(project);
    let layout = Arc::new(Layout::read(&project).await?);
    if layout.public.exists() {
        std::fs::remove_dir_all(&layout.public)
            .with_context(|| format!("clearing {}", layout.public.display()))?;
    }
    prepare(&project, &layout).await?;
    let watching = Watching::start(&project, &layout)?;
    let changes = watch::spawn(
        &layout.roots,
        &layout.files,
        &layout.staging,
        layout.excluded.clone(),
    )?;
    let shared = Arc::new(Shared::new());
    let server = axum::serve(listener, proxy::router(Arc::clone(&shared)));
    status::say(
        "Building",
        format_args!("the app, to serve on http://{shown}"),
    );

    let mut session = Session {
        project,
        layout,
        shared,
        shown,
        current: None,
        basis: None,
        dirty: true,
        restart: true,
        rerouted: true,
        written: HashMap::new(),
        busy: false,
        replacing: false,
        stopping: None,
        abandon: None,
        reload: false,
        running: HashSet::new(),
        pending: HashSet::new(),
        groups: instance::Groups::default(),
        step_groups: instance::Groups::default(),
        watching,
        changes,
    };
    let outcome = tokio::select! {
        served = server.into_future() => served.context("serving").map(|()| Signal::SIGTERM),
        done = session.run() => done,
    };
    // The signal that ended the session is the first the app gets, as under
    // `sdo serve`; one that ended for another reason is asked to stop.
    session
        .shutdown(*outcome.as_ref().unwrap_or(&Signal::SIGTERM))
        .await;
    outcome.map(|_| ExitCode::SUCCESS)
}

/// Stages the assets, running each step's `build` command, and publishes
/// them, as at the start of a session or after `Sando.toml` changes.
async fn prepare(project: &Arc<Project>, layout: &Arc<Layout>) -> anyhow::Result<()> {
    let (project, layout) = (Arc::clone(project), Arc::clone(layout));
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        assets::stage(&project, &layout.staging)?;
        republish(&layout.staging, &layout.public, assets::options(&project))?;
        Ok(())
    })
    .await
    .context("publishing the assets")?
}

/// Where the site's files are, and what a change to each means.
struct Layout {
    root: PathBuf,
    /// `Sando.toml`, which sdo reads again when it changes.
    config: PathBuf,
    /// What is watched: the site, or the cargo workspace around it, and any
    /// package the app depends on by path from outside those.
    roots: Vec<PathBuf>,
    /// `[assets].dir`.
    assets: Option<PathBuf>,
    /// `[routes].dir`.
    routes: Option<PathBuf>,
    staging: PathBuf,
    public: PathBuf,
    /// The app's package as cargo tells it from others, when cargo builds it.
    package: Option<String>,
    /// The directories the app is built from or reads as it runs: its cargo
    /// package, the packages that depends on by path, and the site's own.
    app: Vec<PathBuf>,
    /// Files outside those that the build reads.
    files: Vec<PathBuf>,
    /// askama's template directories, for literal edits.
    templates: Vec<PathBuf>,
    /// Never watched: build output.
    excluded: Vec<PathBuf>,
    /// Each step that names the files it reads (`on`), by index.
    steps: Vec<(usize, GlobSet)>,
}

/// `cargo metadata`, read leniently.
#[derive(Deserialize)]
struct Metadata {
    packages: Vec<MetadataPackage>,
    workspace_root: PathBuf,
    target_directory: PathBuf,
}

#[derive(Deserialize)]
struct MetadataPackage {
    name: String,
    id: String,
    /// Where a package comes from; none for one on disk.
    source: Option<String>,
    manifest_path: PathBuf,
    #[serde(default)]
    dependencies: Vec<MetadataDependency>,
}

#[derive(Deserialize)]
struct MetadataDependency {
    /// Set for a dependency by path.
    path: Option<PathBuf>,
    /// `dev`, `build`, or none for a normal dependency.
    kind: Option<String>,
}

/// The package graph: every package, path dependencies outside the workspace
/// and theirs included, which takes resolving it from the lockfile without
/// the network; or, when that cannot be done, the workspace's packages.
async fn metadata(root: &Path) -> anyhow::Result<Metadata> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    for args in [
        &["metadata", "--format-version", "1", "--offline"][..],
        &["metadata", "--format-version", "1", "--no-deps"][..],
    ] {
        let output = tokio::process::Command::new(&cargo)
            .args(args)
            .current_dir(root)
            .stderr(Stdio::null())
            .output()
            .await
            .context("running cargo metadata")?;
        if output.status.success() {
            return serde_json::from_slice(&output.stdout).context("reading cargo metadata");
        }
    }
    bail!(
        "cargo metadata failed; run it in {} to see why",
        root.display()
    )
}

/// The parts of `askama.toml` that decide where templates are and whether
/// they use askama's default delimiters.
#[derive(Deserialize, Default)]
#[serde(default)]
struct AskamaToml {
    general: AskamaGeneral,
    syntax: Vec<toml::Table>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AskamaGeneral {
    dirs: Option<Vec<String>>,
    default_syntax: Option<String>,
}

impl Layout {
    async fn read(project: &Project) -> anyhow::Result<Self> {
        let canonical = |path: &Path| {
            std::fs::canonicalize(path).with_context(|| format!("resolving {}", path.display()))
        };
        let root = canonical(&project.root)?;
        let dev = root.join(DIR);
        let (staging, public) = (dev.join("assets"), dev.join("public"));
        std::fs::create_dir_all(&staging)
            .with_context(|| format!("creating {}", staging.display()))?;
        let assets = match &project.config.assets {
            Some(assets) => Some(canonical(&root.join(&assets.dir))?),
            None => None,
        };
        let routes = match &project.config.routes {
            Some(routes) => Some(canonical(&root.join(&routes.dir))?),
            None => None,
        };
        // sandō's own directories are under the site's `target/`, whichever
        // directory cargo builds into.
        let mut excluded = vec![root.join("target"), root.join("dist")];
        let mut files = vec![project.file.clone()];
        let mut watch = root.clone();
        let (package, mut app) = match &project.launch {
            Launch::Cargo { package, .. } => {
                let metadata = metadata(&root).await?;
                let workspace = canonical(&metadata.workspace_root)?;
                files.push(workspace.join("Cargo.toml"));
                files.push(workspace.join("Cargo.lock"));
                if root.starts_with(&workspace) {
                    watch.clone_from(&workspace);
                }
                if let Ok(target) = canonical(&metadata.target_directory) {
                    excluded.push(target);
                }
                // The package and what it depends on by path, transitively;
                // another package in the workspace is not the site's.
                let dir =
                    |p: &MetadataPackage| p.manifest_path.parent().and_then(|d| canonical(d).ok());
                let packages: BTreeMap<PathBuf, &MetadataPackage> = metadata
                    .packages
                    .iter()
                    .filter_map(|p| Some((dir(p)?, p)))
                    .collect();
                let (own, start) = metadata
                    .packages
                    .iter()
                    .find(|p| p.name == *package && p.source.is_none())
                    .and_then(|own| Some((own, dir(own)?)))
                    .with_context(|| format!("cargo metadata lists no package {package}"))?;
                let mut app = vec![start.clone()];
                let mut queue = vec![start];
                while let Some(current) = queue.pop() {
                    let Some(found) = packages.get(&current) else {
                        continue;
                    };
                    for dependency in &found.dependencies {
                        if dependency.kind.as_deref() == Some("dev") {
                            continue;
                        }
                        if let Some(path) =
                            dependency.path.as_deref().and_then(|p| canonical(p).ok())
                            && !app.contains(&path)
                        {
                            app.push(path.clone());
                            queue.push(path);
                        }
                    }
                }
                // What sits beside Sando.toml (catalogues, content an
                // `[ext]` table names) is the site's, wherever its package is.
                if !app.iter().any(|dir| root.starts_with(dir)) {
                    app.push(root.clone());
                }
                // Its id with its name in place of its version, which can change
                // while this runs. A directory alone is taken for the name.
                let at = own.id.split('#').next().unwrap_or(&own.id);
                (Some(format!("{at}#{package}")), app)
            }
            Launch::Command { .. } => (None, vec![root.clone()]),
        };
        for path in &project.config.dev.watch {
            let path =
                canonical(&root.join(path)).with_context(|| format!("[dev].watch: {path:?}"))?;
            if path.is_dir() {
                if !app.iter().any(|dir| path.starts_with(dir)) {
                    app.push(path);
                }
            } else {
                files.push(path);
            }
        }
        let mut roots = vec![watch];
        for dir in &app {
            if !roots.iter().any(|root| dir.starts_with(root)) {
                roots.push(dir.clone());
            }
        }
        let files: Vec<_> = files
            .iter()
            .map(|f| canonical(f).unwrap_or_else(|_| f.clone()))
            .collect();
        let config = files[0].clone();

        let mut templates = Vec::new();
        let mut custom_syntax = false;
        for dir in &app {
            let config: AskamaToml = std::fs::read_to_string(dir.join("askama.toml"))
                .ok()
                .and_then(|text| toml::from_str(&text).ok())
                .unwrap_or_default();
            custom_syntax |= !config.syntax.is_empty() || config.general.default_syntax.is_some();
            let dirs = config
                .general
                .dirs
                .unwrap_or_else(|| vec!["templates".into()]);
            templates.extend(dirs.iter().filter_map(|d| canonical(&dir.join(d)).ok()));
        }
        // Another syntax's delimiters would be read as literal text.
        if custom_syntax {
            templates.clear();
        }

        let mut steps = Vec::new();
        for (index, step) in project.config.steps.iter().enumerate() {
            if step.on.is_empty() {
                continue;
            }
            let mut globs = GlobSetBuilder::new();
            for pattern in &step.on {
                globs
                    .add(Glob::new(pattern).with_context(|| {
                        format!("steps[{index}].on: {pattern:?} is not a glob")
                    })?);
            }
            steps.push((index, globs.build().context("compiling a step's globs")?));
        }

        Ok(Self {
            root,
            config,
            roots,
            assets,
            routes,
            staging,
            public,
            package,
            app,
            files,
            templates,
            excluded,
            steps,
        })
    }

    fn is_app(&self, path: &Path) -> bool {
        self.files.iter().any(|f| f == path) || self.app.iter().any(|d| path.starts_with(d))
    }

    fn is_template(&self, path: &Path) -> bool {
        self.templates.iter().any(|d| path.starts_with(d))
    }

    /// The templates as they are now.
    fn snapshot(&self) -> Snapshot {
        let mut out = BTreeMap::new();
        for dir in &self.templates {
            read_tree(dir, &mut out);
        }
        out
    }

    /// The literal edits from `basis` to the templates now.
    fn patches(&self, basis: &Snapshot) -> Vec<literal::Patch> {
        let mut patches = Vec::new();
        for (path, old) in basis {
            let Ok(new) = std::fs::read_to_string(path) else {
                continue;
            };
            if new != *old
                && let Some(found) = literal::diff(old, &new)
            {
                patches.extend(found);
            }
        }
        patches
    }
}

/// Template files and their text.
type Snapshot = BTreeMap<PathBuf, String>;

fn read_tree(dir: &Path, out: &mut Snapshot) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            read_tree(&path, out);
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            out.insert(path, text);
        }
    }
}

/// Whether `path` is one of the files `written`, with that text, or a directory
/// of nothing else. It stops at the first that is not, since the directory may be
/// a whole repository.
fn is_as_written(path: &Path, written: &HashMap<PathBuf, String>) -> bool {
    if !written.keys().any(|file| file.starts_with(path)) {
        return false;
    }
    if let Some(text) = written.get(path) {
        return std::fs::read_to_string(path).is_ok_and(|now| now == *text);
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return false;
    };
    let mut entries = entries.flatten().peekable();
    entries.peek().is_some() && entries.all(|entry| is_as_written(&entry.path(), written))
}

/// What a job spawned by the session reports.
enum Done {
    Built {
        result: Result<cargo::Built, Failure>,
        snapshot: Snapshot,
        started: Instant,
        restart: bool,
    },
    Started {
        result: Result<Instance, Failure>,
        snapshot: Snapshot,
        compiled: bool,
        started: Instant,
    },
    Step(String),
}

struct Session {
    project: Arc<Project>,
    layout: Arc<Layout>,
    shared: Arc<Shared>,
    /// The address as printed.
    shown: SocketAddr,
    current: Option<Instance>,
    /// The templates the current instance was built from.
    basis: Option<Snapshot>,
    /// Whether a change since the last build started needs another.
    dirty: bool,
    /// Whether one of those changes is the app's rather than a step's, so
    /// that the app is restarted even when cargo compiles nothing.
    restart: bool,
    /// Whether the files of the routes changed since their module was written.
    rerouted: bool,
    /// Each file that `sdo` wrote before a build, with its text, by which a
    /// change that was its own is told from another.
    written: HashMap<PathBuf, String>,
    /// Whether a build or a start is under way.
    busy: bool,
    /// Whether the instance starting replaces one stopped for it, or for one
    /// given up on since.
    replacing: bool,
    /// Stops what one that crashed left behind.
    stopping: Option<tokio::task::JoinHandle<()>>,
    /// Set to give up on the instance starting.
    abandon: Option<tokio::sync::watch::Sender<bool>>,
    /// Whether `Sando.toml` changed and is to be read again.
    reload: bool,
    /// Steps running, and those changed again meanwhile, by name: an index
    /// would point at another step once `Sando.toml` is read again.
    running: HashSet<String>,
    pending: HashSet<String>,
    /// Every instance's process group not yet stopped, for shutdown.
    groups: instance::Groups,
    /// The process group of every step's `dev` command still running.
    step_groups: instance::Groups,
    /// The steps' `watch` commands.
    watching: Watching,
    /// The watcher's batches of changed paths.
    changes: mpsc::UnboundedReceiver<Vec<PathBuf>>,
}

impl Session {
    async fn run(&mut self) -> anyhow::Result<Signal> {
        let mut interrupt = signal(SignalKind::interrupt()).context("handling SIGINT")?;
        let mut terminate = signal(SignalKind::terminate()).context("handling SIGTERM")?;
        let mut hangup = signal(SignalKind::hangup()).context("handling SIGHUP")?;
        let mut quit = signal(SignalKind::quit()).context("handling SIGQUIT")?;
        let (jobs, mut done) = mpsc::unbounded_channel();
        loop {
            if self.dirty && !self.busy {
                self.build(&jobs);
            }
            let exited = self.current.as_ref().map(Instance::exited);
            let exited = async move {
                match exited {
                    Some(mut exited) => {
                        let _ = exited.wait_for(Option::is_some).await;
                        exited.borrow().clone().unwrap_or_default()
                    }
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                batch = self.changes.recv() => match batch {
                    Some(paths) => self.changed(&paths, &jobs),
                    None => bail!("the file watcher stopped"),
                },
                Some(finished) = done.recv() => self.finished(finished, &jobs),
                how = exited => self.crashed(&how).await,
                _ = interrupt.recv() => return Ok(Signal::SIGINT),
                _ = terminate.recv() => return Ok(Signal::SIGTERM),
                _ = hangup.recv() => return Ok(Signal::SIGHUP),
                _ = quit.recv() => return Ok(Signal::SIGQUIT),
            }
            if self.reload {
                self.reload = false;
                self.reread().await;
            }
        }
    }

    /// Reads `Sando.toml` again and starts what it describes afresh: the
    /// layout, the staged and published assets, and the steps' `watch`
    /// commands. The app is rebuilt anyway, since its build script reads the
    /// file. A configuration that does not load is shown as a failure, and
    /// the last good one stays in use.
    async fn reread(&mut self) {
        let project = match Project::load(&self.project.file) {
            Ok(project) => Arc::new(project),
            Err(error) => {
                return self.misconfigured(format!("{error}"));
            }
        };
        let layout = match Layout::read(&project).await {
            Ok(layout) => Arc::new(layout),
            Err(error) => return self.misconfigured(format!("{error:#}")),
        };
        self.watching.stop().await;
        match prepare(&project, &layout).await {
            Ok(()) => self.shared.assets_published(),
            Err(error) => {
                let failure = Failure {
                    title: format!("{error:#}"),
                    detail: String::new(),
                };
                status::error(&failure.title);
                self.shared.assets_failed(failure);
            }
        }
        match Watching::start(&project, &layout) {
            Ok(watching) => self.watching = watching,
            Err(error) => self.misconfigured(format!("{error:#}")),
        }
        if (
            &layout.roots,
            &layout.files,
            &layout.staging,
            &layout.excluded,
        ) != (
            &self.layout.roots,
            &self.layout.files,
            &self.layout.staging,
            &self.layout.excluded,
        ) {
            match watch::spawn(
                &layout.roots,
                &layout.files,
                &layout.staging,
                layout.excluded.clone(),
            ) {
                Ok(changes) => self.changes = changes,
                Err(error) => self.misconfigured(format!("{error:#}")),
            }
        }
        self.project = project;
        self.layout = layout;
        self.rerouted = true;
        self.shared.config_read();
        status::say("Reloaded", "Sando.toml");
    }

    fn misconfigured(&self, title: String) {
        status::error(&title);
        self.shared.config_failed(Failure {
            title,
            detail: String::new(),
        });
    }

    fn build(&mut self, jobs: &mpsc::UnboundedSender<Done>) {
        self.dirty = false;
        let restart = std::mem::take(&mut self.restart);
        // An app cargo does not build cannot say whether it compiled
        // anything, so a change only steps read does not reach it at all.
        if !restart
            && self.current.is_some()
            && matches!(self.project.launch, Launch::Command { .. })
        {
            status::say("Kept", "the app running: only a step's files changed");
            return;
        }
        if std::mem::take(&mut self.rerouted) && !self.reroute() {
            // They are wrong until they are written, whatever changes next.
            self.rerouted = true;
            self.restart = restart;
            return;
        }
        self.busy = true;
        self.shared.building();
        let snapshot = self.layout.snapshot();
        let (project, jobs) = (Arc::clone(&self.project), jobs.clone());
        let started = Instant::now();
        // cargo's own lines are progress through the first build; after it,
        // sdo's say the same in one, and cargo's show only on a failure.
        let loud = self.current.is_none();
        let package = self.layout.package.clone();
        tokio::spawn(async move {
            let result = cargo::build(&project, package.as_deref(), loud).await;
            let _ = jobs.send(Done::Built {
                result,
                snapshot,
                started,
                restart,
            });
        });
    }

    /// Brings the module of the routes in line with their files, and returns
    /// whether there is something to build.
    fn reroute(&mut self) -> bool {
        let Some(dir) = &self.layout.routes else {
            return true;
        };
        let mut done = routes::run(dir, Edit::Files);
        let written = match &mut done {
            Ok(done) => std::mem::take(&mut done.written),
            Err(problems) => std::mem::take(&mut problems.written),
        };
        for (path, text) in written {
            status::say("Wrote", routes::shown(&path));
            self.written.insert(path, text);
        }
        match done {
            Ok(done) => {
                done.warnings.iter().for_each(status::warn);
                true
            }
            Err(problems) if problems.are_rustc_s => true,
            Err(problems) => {
                let failure = Failure {
                    title: "The routes do not make a router".to_owned(),
                    detail: problems.to_string(),
                };
                status::error(format_args!("{}\n{}", failure.title, failure.detail));
                self.shared.failed(failure);
                false
            }
        }
    }

    /// Whether what is at `path` is all as `sdo` wrote it, so that the build it
    /// was written for has it.
    fn is_own(&mut self, path: &Path) -> bool {
        if is_as_written(path, &self.written) {
            return true;
        }
        self.written.retain(|file, _| !file.starts_with(path));
        false
    }

    fn finished(&mut self, done: Done, jobs: &mpsc::UnboundedSender<Done>) {
        match done {
            Done::Built {
                result,
                snapshot,
                started,
                restart,
            } => {
                self.busy = false;
                // Something changed during the build, so another follows at
                // once, and this one is not worth starting.
                if self.dirty {
                    // What it compiled is in place, so the next build finds
                    // nothing to compile; it must start the result anyway.
                    self.restart |= restart || result.as_ref().is_ok_and(|built| built.compiled);
                    return;
                }
                match result {
                    Err(failure) => {
                        status::error(&failure.title);
                        self.shared.failed(failure);
                    }
                    // Only a step's input changed, and the step has it.
                    Ok(built) if !built.compiled && !restart && self.current.is_some() => {
                        status::say("Kept", "the app running: only a step's files changed");
                        self.shared.idle();
                    }
                    Ok(built) => {
                        self.busy = true;
                        let (project, layout) =
                            (Arc::clone(&self.project), Arc::clone(&self.layout));
                        let (jobs, groups) = (jobs.clone(), self.groups.clone());
                        // An app that cannot run beside itself is stopped
                        // before the new one starts.
                        let (previous, stopping) = if project.config.dev.overlap {
                            (None, None)
                        } else {
                            (self.current.take(), self.stopping.take())
                        };
                        if previous.is_some() {
                            self.shared.swapping();
                            self.basis = None;
                        }
                        self.replacing |= previous.is_some();
                        let (abandon, abandoned) = tokio::sync::watch::channel(false);
                        self.abandon = Some(abandon);
                        tokio::spawn(async move {
                            if let Some(previous) = previous {
                                previous.stop(Signal::SIGINT).await;
                            }
                            if let Some(stopping) = stopping {
                                let _ = stopping.await;
                            }
                            let label = match &project.launch {
                                Launch::Cargo { package, bin, .. } => {
                                    bin.as_deref().unwrap_or(package)
                                }
                                Launch::Command { .. } => "app",
                            };
                            let result = Instance::start(
                                &project.root,
                                &built.program,
                                &layout.public,
                                &project.config.app.ready,
                                label,
                                groups,
                                &abandoned,
                            )
                            .await;
                            let _ = jobs.send(Done::Started {
                                result,
                                snapshot,
                                compiled: built.compiled,
                                started,
                            });
                        });
                    }
                }
            }
            Done::Started {
                result,
                snapshot,
                compiled,
                started,
            } => {
                self.busy = false;
                let abandoned = self.abandon.take().is_some_and(|abandon| *abandon.borrow());
                match result {
                    // The build that follows is what the pages wait for.
                    Err(_) if abandoned => {}
                    Err(failure) => {
                        self.replacing = false;
                        status::error(&failure.title);
                        self.shared.failed(failure);
                    }
                    Ok(instance) => {
                        self.shared.set_upstream(Some(instance.addr));
                        let previous = self.current.replace(instance);
                        self.shared.set_patches(self.layout.patches(&snapshot));
                        self.basis = Some(snapshot);
                        self.shared.serving();
                        let took = started.elapsed().as_secs_f64();
                        if previous.is_some() || std::mem::take(&mut self.replacing) {
                            let what = if compiled { "Rebuilt" } else { "Restarted" };
                            status::say(what, format_args!("in {took:.2}s"));
                        } else {
                            status::say(
                                "Serving",
                                format_args!("http://{} (ready in {took:.2}s)", self.shown),
                            );
                        }
                        if let Some(previous) = previous {
                            tokio::spawn(previous.stop(Signal::SIGINT));
                        }
                    }
                }
            }
            Done::Step(name) => {
                self.running.remove(&name);
                if self.pending.remove(&name) {
                    self.step(&name, jobs);
                }
            }
        }
    }

    fn changed(&mut self, paths: &[PathBuf], jobs: &mpsc::UnboundedSender<Done>) {
        let layout = Arc::clone(&self.layout);
        let paths: Vec<_> = paths.iter().filter(|path| !self.is_own(path)).collect();
        let mut publish = false;
        let mut app = Vec::new();
        let mut template = false;
        let mut steps = BTreeSet::new();
        let mut claimed_only = true;
        for path in paths {
            let mut claimed = false;
            if let Ok(relative) = path.strip_prefix(&layout.root) {
                for (index, globs) in &layout.steps {
                    if globs.is_match(relative) {
                        claimed = true;
                        if let Some(step) = self.project.config.steps.get(*index)
                            && step.dev.is_some()
                        {
                            steps.insert(step.name.clone());
                        }
                    }
                }
            }
            if *path == layout.config {
                self.reload = true;
            }
            if let Some(routes) = &layout.routes {
                // A folder that was moved here is named for all that is in it.
                self.rerouted |= path.starts_with(routes)
                    || routes.starts_with(path)
                    || path.with_extension("") == *routes;
            }
            if path.starts_with(&layout.staging) {
                publish = true;
                continue;
            }
            if let Some(source) = &layout.assets
                && path.starts_with(source)
            {
                if let Err(error) = assets::sync(source, &layout.staging, path) {
                    status::error(format_args!("{error:#}"));
                }
                publish = true;
                continue;
            }
            if layout.is_app(path) {
                app.push(path);
                template |= layout.is_template(path);
                claimed_only &= claimed;
            }
        }
        if let Some(first) = app.first() {
            // The site itself when what changed in it was not said, and all of
            // it was looked through.
            let shown = match first.strip_prefix(&layout.root) {
                Ok(at) if at.as_os_str().is_empty() => Path::new("."),
                Ok(at) => at,
                Err(_) => first,
            };
            match app.len() {
                1 => status::say("Changed", shown.display()),
                n => status::say(
                    "Changed",
                    format_args!("{} and {} more", shown.display(), n - 1),
                ),
            }
            self.dirty = true;
            self.restart |= !claimed_only;
            // With nothing serving, a fix does not wait for an instance that
            // may never answer.
            if !claimed_only
                && self.current.is_none()
                && let Some(abandon) = &self.abandon
            {
                abandon.send_replace(true);
            }
        }
        if publish {
            match republish(
                &layout.staging,
                &layout.public,
                assets::options(&self.project),
            ) {
                Ok(done) => {
                    self.shared.assets_published();
                    if done.changed {
                        status::say("Published", "changed assets");
                        self.shared.changed();
                    }
                }
                Err(error) => {
                    let failure = Failure {
                        title: format!("Publishing the assets failed: {error}"),
                        detail: String::new(),
                    };
                    status::error(&failure.title);
                    self.shared.assets_failed(failure);
                }
            }
        }
        for name in steps {
            self.step(&name, jobs);
        }
        if template && let Some(basis) = &self.basis {
            let patches = layout.patches(basis);
            let count = patches.len();
            if self.shared.set_patches(patches) {
                if count > 0 {
                    status::say(
                        "Patched",
                        format_args!(
                            "{}, shown until the rebuild",
                            status::plural(count, "literal edit", "literal edits")
                        ),
                    );
                }
                self.shared.changed();
            }
        }
    }

    /// Runs a step's `dev` command, or runs it again once it finishes. A
    /// step `Sando.toml` no longer has is not run.
    fn step(&mut self, name: &str, jobs: &mpsc::UnboundedSender<Done>) {
        if !self.running.insert(name.to_owned()) {
            self.pending.insert(name.to_owned());
            return;
        }
        let written = self
            .project
            .config
            .steps
            .iter()
            .find(|step| step.name == name)
            .and_then(|step| step.dev.clone());
        let command = written
            .as_deref()
            .map(|c| assets::step_command(c, &self.layout.staging));
        let (Some(written), Some(Ok(command))) = (written.as_deref(), command) else {
            self.running.remove(name);
            return;
        };
        status::say("Running", format_args!("{name}: {written}"));
        let name = name.to_owned();
        let mut shell = tokio::process::Command::new("sh");
        shell
            .arg("-c")
            .arg(&command)
            .current_dir(&self.layout.root)
            .env("SANDO_ASSETS", &self.layout.staging)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (jobs, groups) = (jobs.clone(), self.step_groups.clone());
        tokio::spawn(async move {
            let ended = match groups.spawn(&mut shell) {
                Ok((mut child, group)) => {
                    if let Some(stdout) = child.stdout.take() {
                        tokio::spawn(label(stdout, name.clone()));
                    }
                    if let Some(stderr) = child.stderr.take() {
                        tokio::spawn(label(stderr, name.clone()));
                    }
                    let status = child.wait().await;
                    groups.remove(group);
                    status
                }
                Err(error) => Err(error),
            };
            match ended {
                Ok(status) if status.success() => {}
                Ok(status) => status::error(format_args!("step {name} failed ({status})")),
                Err(error) => status::error(format_args!("step {name} did not start: {error}")),
            }
            let _ = jobs.send(Done::Step(name));
        });
    }

    async fn crashed(&mut self, how: &str) {
        let Some(mut instance) = self.current.take() else {
            return;
        };
        self.shared.set_upstream(None);
        self.shared.set_patches(Vec::new());
        self.basis = None;
        let failure = Failure {
            title: format!("The app exited ({how})"),
            detail: instance.last_words().await,
        };
        status::error(&failure.title);
        self.shared.failed(failure);
        self.stopping = Some(tokio::spawn(instance.stop(Signal::SIGINT)));
    }

    async fn shutdown(&mut self, signal: Signal) {
        let app = async {
            if let Some(instance) = self.current.take() {
                instance.stop(signal).await;
            }
            // Instances still starting, or still being stopped.
            self.groups.stop().await;
        };
        tokio::join!(app, self.step_groups.stop(), self.watching.stop());
    }
}

/// The steps that watch on their own, running for the whole session. Each
/// gets a pipe for stdin that is never written: a tool such as Tailwind's
/// watch mode exits when its stdin closes, so it ends with `sdo` even when
/// `sdo` is killed.
struct Watching(Vec<Watched>);

struct Watched {
    group: Pid,
    _stdin: std::process::ChildStdin,
    /// Set once nothing is left of the group, since its ID can then be taken by
    /// another.
    gone: Arc<AtomicBool>,
}

impl Watching {
    /// Starts every step's `watch` command, or none: those already started
    /// are stopped if a later one cannot be.
    fn start(project: &Project, layout: &Layout) -> anyhow::Result<Self> {
        let mut started = Self(Vec::new());
        for step in &project.config.steps {
            let Some(command) = &step.watch else {
                continue;
            };
            if let Err(error) = started.add(&step.name, command, layout) {
                for group in started.left() {
                    let _ = killpg(group, Signal::SIGTERM);
                }
                return Err(error);
            }
        }
        Ok(started)
    }

    fn add(&mut self, name: &str, written: &str, layout: &Layout) -> anyhow::Result<()> {
        let command = assets::step_command(written, &layout.staging)?;
        status::say("Watching", format_args!("{name}: {written}"));
        let mut child = std::process::Command::new("sh");
        std::os::unix::process::CommandExt::process_group(&mut child, 0);
        let mut child = child
            .arg("-c")
            .arg(&command)
            .current_dir(&layout.root)
            .env("SANDO_ASSETS", &layout.staging)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting step {name}"))?;
        for output in [
            child
                .stdout
                .take()
                .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
            child
                .stderr
                .take()
                .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let name = name.to_owned();
            std::thread::spawn(move || {
                use std::io::BufRead as _;
                let mut reader = std::io::BufReader::new(output);
                let mut line = Vec::new();
                while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                    status::labelled(&name, &String::from_utf8_lossy(&line));
                    line.clear();
                }
            });
        }
        let pid = Pid::from_raw(i32::try_from(child.id()).context("the step's process id")?);
        let Some(stdin) = child.stdin.take() else {
            let _ = killpg(pid, Signal::SIGTERM);
            anyhow::bail!("step {name} started without a stdin");
        };
        let name = name.to_owned();
        let gone = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&gone);
        std::thread::spawn(move || {
            let status = child.wait();
            ended.store(killpg(pid, None).is_err(), Ordering::Relaxed);
            if let Ok(status) = status
                && !status.success()
            {
                status::warn(format_args!("step {name} stopped ({status})"));
            }
        });
        self.0.push(Watched {
            group: pid,
            _stdin: stdin,
            gone,
        });
        Ok(())
    }

    /// Closes their stdins, and returns the groups that are still there.
    fn left(&mut self) -> Vec<Pid> {
        let left = self.0.drain(..);
        left.filter(|watched| !watched.gone.load(Ordering::Relaxed))
            .map(|watched| watched.group)
            .collect()
    }

    /// Returns once they are gone, since the same command may be started next
    /// and want the same port.
    async fn stop(&mut self) {
        instance::stop(&self.left()).await;
    }
}

/// Copies a step's output to sdo's stderr, each line labelled with its name.
async fn label(from: impl tokio::io::AsyncRead + Unpin, name: String) {
    use tokio::io::AsyncBufReadExt as _;
    let mut reader = tokio::io::BufReader::new(from);
    let mut line = Vec::new();
    while reader
        .read_until(b'\n', &mut line)
        .await
        .is_ok_and(|n| n > 0)
    {
        status::labelled(&name, &String::from_utf8_lossy(&line));
        line.clear();
    }
}

/// `text` without ANSI escape sequences, for showing in a page.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        if chars.peek() == Some(&'[') {
            chars.next();
            for d in chars.by_ref() {
                if ('@'..='~').contains(&d) {
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_sdo_wrote_is_told_from_anything_else() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let (new, page) = (dir.path().join("new"), dir.path().join("new/page.html"));
        std::fs::create_dir(&new).expect("a folder");
        std::fs::write(&page, "as written").expect("a file");
        let written = HashMap::from([(page.clone(), "as written".to_owned())]);
        assert!(is_as_written(&page, &written));
        assert!(is_as_written(&new, &written));
        assert!(!is_as_written(&page, &HashMap::new()));

        let other = dir.path().join("other.rs");
        std::fs::write(&other, "").expect("a file");
        assert!(!is_as_written(&other, &written));
        assert!(!is_as_written(dir.path(), &written));
        std::fs::write(&page, "as edited").expect("a file");
        assert!(!is_as_written(&page, &written));
    }

    #[test]
    fn escape_sequences_are_removed_for_the_page() {
        assert_eq!(
            plain("\x1b[1m\x1b[38;5;9merror\x1b[0m: expected `;`"),
            "error: expected `;`"
        );
    }
}
