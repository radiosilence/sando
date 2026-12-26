//! `[routes]`: the module of an askamastar site's routes, written from its
//! files, as TanStack Router writes its route tree.
//!
//! A file's name is the truth. It gives the address of the page that is in it
//! ([`name`]), what is in it is found by reading it ([`scan`]), and from both
//! comes the module beside the directory ([`tree`]), which is committed. So a
//! file that is added is a page, one that is taken away is gone, and cargo never
//! passes over one that nobody wrote a `mod` for.
//!
//! `sdo dev` and `sdo routes` also change the files of the pages: a new one that
//! is empty gets a page to start from ([`starter`]), and one whose address is
//! not that of its name, as when it was moved, gets that. Nothing else changes
//! more than the module.

mod name;
mod scan;
mod starter;
mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use name::{Kind, Name};
use scan::{Answer, Found, Method, Route};

/// What may be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    /// Nothing: that something would have to be is a problem.
    Nothing,
    /// The module, as before a build.
    Module,
    /// The module and the files of the pages, as somebody works on them.
    Files,
}

/// A file of the directory, and what is in it.
struct File {
    name: Name,
    text: String,
    found: Found,
}

/// What the files came to.
#[derive(Debug, Default)]
pub struct Done {
    /// By address.
    pub routes: Vec<Listed>,
    /// Each file that was written, with its text.
    pub written: Vec<(PathBuf, String)>,
    pub warnings: Vec<String>,
}

/// A route, for a person to read.
#[derive(Debug)]
pub struct Listed {
    pub method: &'static str,
    pub address: String,
    /// From the directory of routes.
    pub file: String,
    /// The page's struct, or the handler.
    pub answer: String,
}

/// Why there is no module of the files as they are.
#[derive(Debug)]
pub struct Problems {
    all: Vec<Problem>,
    /// Whether they are only of files that do not parse and that the module
    /// names already, so that rustc says the same, and better.
    pub are_rustc_s: bool,
    /// Each file that was written before they were found, with its text.
    pub written: Vec<(PathBuf, String)>,
}

#[derive(Debug)]
struct Problem {
    /// The file, as it is named to a person, and the line.
    at: String,
    why: String,
}

impl fmt::Display for Problems {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, Problem { at, why }) in self.all.iter().enumerate() {
            let line = if i > 0 { "\n" } else { "" };
            write!(f, "{line}{at}: {why}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Problems {}

/// The directory, and where its module is.
struct Directory<'a> {
    path: &'a Path,
    /// What the module is of: `routes`.
    name: String,
    module: PathBuf,
}

/// Whether `text` is a module that `sdo` wrote.
pub fn is_written(text: &str) -> bool {
    text.starts_with(tree::WRITTEN)
}

/// Brings the module beside `dir` in line with the files in it, or says what is
/// wrong with them.
pub fn run(dir: &Path, edit: Edit) -> Result<Done, Problems> {
    let mut done = Done::default();
    match bring(dir, edit, &mut done) {
        Ok(()) => Ok(done),
        Err(problems) => Err(Problems {
            written: done.written,
            ..problems
        }),
    }
}

fn bring(dir: &Path, edit: Edit, done: &mut Done) -> Result<(), Problems> {
    let dir = Directory::new(dir)?;
    let current = dir.module()?;
    let named = tree::named(&current);
    let mut files = dir.read(&named, edit, done)?;
    if edit == Edit::Files {
        dir.readdress(&mut files, done)?;
        dir.follow(&mut files, &named, done)?;
    }
    let problems = dir.check(&files, &mut done.warnings);
    if !problems.is_empty() {
        return Err(Problems::from(problems));
    }
    done.routes = list(&files);
    let module = tree::write(&dir.name, &files);
    if !tree::is_same(&module, &current) {
        if edit == Edit::Nothing {
            let why = format!(
                "it is not what `sdo` writes for the files in `{}/`; `sdo routes` does",
                dir.name
            );
            return Err(dir.problem(&dir.module, None, why).into());
        }
        dir.write(&dir.module, module, done)?;
    }
    Ok(())
}

impl<'a> Directory<'a> {
    fn new(path: &'a Path) -> Result<Self, Problems> {
        let name = path.file_name().map(|name| name.to_string_lossy());
        let name = name.unwrap_or_default().into_owned();
        let module = path.with_file_name(format!("{name}{}", name::ENDING));
        let dir = Self { path, name, module };
        if !path.is_dir() {
            let why = "it is not a directory".to_owned();
            return Err(dir.problem(path, None, why).into());
        }
        Ok(dir)
    }

    /// The text of the module as it is, empty where there is none.
    fn module(&self) -> Result<String, Problems> {
        let text = match std::fs::read_to_string(&self.module) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            text => text.map_err(|error| self.failed(&self.module, &error))?,
        };
        if !text.trim().is_empty() && !is_written(&text) {
            let why = format!(
                "`sdo` writes this file from those in `{}/`, and somebody else wrote this one: \
                 move what it has elsewhere, and delete it",
                self.name
            );
            return Err(self.problem(&self.module, None, why).into());
        }
        Ok(text)
    }

    /// Reads every file. `named` are those the module has already.
    fn read(
        &self,
        named: &BTreeSet<String>,
        edit: Edit,
        done: &mut Done,
    ) -> Result<Vec<File>, Problems> {
        let mut paths = Vec::new();
        walk(self.path, "", &mut paths).map_err(|error| self.failed(self.path, &error))?;
        let mut problems = Vec::new();
        let mut unread = 0;
        let mut files = Vec::new();
        let mut empty = Vec::new();
        for path in paths {
            let file = self.path.join(&path);
            let name = match Name::parse(&path) {
                Ok(name) => name,
                Err(why) => {
                    problems.push(self.problem(&file, None, why));
                    continue;
                }
            };
            let text = std::fs::read_to_string(&file).map_err(|e| self.failed(&file, &e))?;
            // One that the module names was written once, and may be about to be
            // again: some editors empty a file before they write it.
            let is_new = text.trim().is_empty() && !named.contains(&path);
            if edit == Edit::Files && is_new && name.kind == Kind::Route {
                empty.push(name);
                continue;
            }
            match scan::read(&text) {
                Ok((found, wrong)) => {
                    let wrong = wrong.into_iter();
                    problems.extend(
                        wrong.map(|wrong| self.problem(&file, Some(wrong.line), wrong.why)),
                    );
                    files.push(File { name, text, found });
                }
                Err(wrong) => {
                    unread += usize::from(named.contains(&path));
                    problems.push(self.problem(&file, Some(wrong.line), wrong.why));
                }
            }
        }
        if !problems.is_empty() {
            return Err(Problems {
                are_rustc_s: unread == problems.len(),
                all: problems,
                written: Vec::new(),
            });
        }
        for name in empty {
            let around = files.iter().find(|file| file.name.kind == Kind::Root);
            let is_drawn = |template: &str| {
                let named = format!("\"{template}\"");
                files.iter().any(|file| file.text.contains(&named))
            };
            let around = around.map(|file| &*file.text);
            let start = starter::write(self.path, &name, around, is_drawn);
            if let Some((template, text)) = start.template {
                self.write(&template, text, done)?;
            }
            let file = self.path.join(&name.path);
            let found = match scan::read(&start.page) {
                Ok((found, _)) => found,
                Err(wrong) => return Err(self.problem(&file, Some(wrong.line), wrong.why).into()),
            };
            self.write_over(&file, "", start.page.clone(), done)?;
            files.push(File {
                name,
                text: start.page,
                found,
            });
        }
        files.sort_by(|a, b| a.name.path.cmp(&b.name.path));
        Ok(files)
    }

    /// Gives each page the address of its file, and what is under that page's
    /// old address in its files the same under the new one.
    fn readdress(&self, files: &mut [File], done: &mut Done) -> Result<(), Problems> {
        let mut moved: Vec<(Vec<String>, String, String, String)> = Vec::new();
        for file in files.iter().filter(|file| file.name.kind == Kind::Route) {
            let is_page = |route: &&Route| route.answer == Answer::Page;
            let mut pages = file.found.routes.iter().filter(is_page);
            // Of two pages, neither is known to be the one that was moved.
            if let (Some(route), None) = (pages.next(), pages.next())
                && route.address != file.name.address
            {
                let mut folder: Vec<_> = file.name.names().map(str::to_owned).collect();
                folder.pop_if(|last| last == "index");
                moved.push((
                    folder,
                    file.name.path.clone(),
                    route.address.clone(),
                    file.name.address.clone(),
                ));
            }
        }
        for (folder, page, from, to) in moved {
            for file in &mut *files {
                let is_page_s = file.name.path == page
                    || file.name.kind == Kind::Beside
                        && file.name.address == to
                        && file.name.names().zip(&folder).all(|(a, b)| a == b)
                        && file.name.module.len() > folder.len();
                if !is_page_s {
                    continue;
                }
                self.move_routes(file, &from, &to, done)?;
            }
        }
        Ok(())
    }

    /// Gives what is in a file that came with its folder after its page had
    /// moved the address of that page. The old one is that of the file which the
    /// module, `named`, still has and which is gone.
    fn follow(
        &self,
        files: &mut [File],
        named: &BTreeSet<String>,
        done: &mut Done,
    ) -> Result<(), Problems> {
        let there: BTreeSet<_> = files.iter().map(|file| file.name.path.clone()).collect();
        let gone: Vec<_> = named.difference(&there).collect();
        for file in files {
            if file.name.kind != Kind::Beside || named.contains(&file.name.path) {
                continue;
            }
            let to = file.name.address.clone();
            let strays: Vec<_> = file
                .found
                .routes
                .iter()
                .filter(|route| under(&route.address, &to).is_none())
                .collect();
            let last = |path: &str| path.rsplit('/').next().map(str::to_owned);
            let from: BTreeSet<_> = gone
                .iter()
                .filter(|path| last(path) == last(&file.name.path))
                .filter_map(|path| Name::parse(path).ok())
                .map(|name| name.address)
                .filter(|from| strays.iter().all(|r| under(&r.address, from).is_some()))
                .collect();
            if let (false, 1, Some(from)) = (strays.is_empty(), from.len(), from.first()) {
                self.move_routes(file, from, &to, done)?;
            }
        }
        Ok(())
    }

    /// Puts what is under `from` in a file under `to`. A handler that is there
    /// already stays as it is.
    fn move_routes(
        &self,
        file: &mut File,
        from: &str,
        to: &str,
        done: &mut Done,
    ) -> Result<(), Problems> {
        let mut text = file.text.clone();
        for route in file.found.routes.iter().rev() {
            let is_there =
                route.answer != Answer::Page && to != "/" && under(&route.address, to).is_some();
            let Some(rest) = under(&route.address, from).filter(|_| !is_there) else {
                continue;
            };
            let address = format!("{}{rest}", to.trim_end_matches('/'));
            let address = if address.is_empty() { "/" } else { &address };
            text.replace_range(route.at.clone(), &format!("{address:?}"));
        }
        if text == file.text {
            return Ok(());
        }
        let path = self.path.join(&file.name.path);
        let (found, _) =
            scan::read(&text).map_err(|wrong| self.problem(&path, Some(wrong.line), wrong.why))?;
        self.write_over(&path, &file.text, text.clone(), done)?;
        file.text = text;
        file.found = found;
        Ok(())
    }

    /// What is wrong with the files together.
    fn check(&self, files: &[File], warnings: &mut Vec<String>) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut wrong = |file: &File, line: Option<usize>, why: String| {
            problems.push(self.problem(&self.path.join(&file.name.path), line, why));
        };
        let mut modules: BTreeMap<Vec<&str>, &File> = BTreeMap::new();
        for file in files {
            let module: Vec<_> = file.name.names().collect();
            let Some(before) = modules.insert(module.clone(), file) else {
                continue;
            };
            let (other, address) = (&before.name.path, &file.name.address);
            let why = if before.name.address == *address {
                format!("`{other}` is named for `{address}` too")
            } else {
                format!(
                    "`{other}` is the module `{}` too. A folder in parentheses is in no address, \
                     so one of them can be in one",
                    module.join("::"),
                )
            };
            wrong(file, None, why);
        }
        let mut taken: BTreeMap<(Method, String), (&File, &Route)> = BTreeMap::new();
        let mut spelt: BTreeMap<String, (&File, &Route)> = BTreeMap::new();
        let has_state = files
            .iter()
            .any(|file| file.name.kind == Kind::Root && file.found.context);
        for file in files {
            if let (false, Some(line)) = (has_state, file.found.layer_state) {
                let why = "`layer` takes the router's state, which `__root.rs` names: \
                           `pub type Context = \u{2026};`"
                    .to_owned();
                wrong(file, Some(line), why);
            }
            for route in &file.found.routes {
                let Some((before, _)) = route.address.split_once("/{*") else {
                    continue;
                };
                let below = format!("{}/{{}}", shape(before));
                let other = files
                    .iter()
                    .flat_map(|file| file.found.routes.iter().map(move |other| (file, other)))
                    .find(|(_, other)| {
                        other.address != route.address
                            && under(&shape(&other.address), &below).is_some()
                    });
                if let Some((other_file, other)) = other {
                    let why = format!(
                        "`{}` is all that is left of an address after `{before}`, and `{}` in `{}` \
                         has a parameter there. axum cannot have both",
                        route.address, other.address, other_file.name.path
                    );
                    wrong(file, Some(route.line), why);
                }
            }
            if let (Kind::Root, Some(line)) = (file.name.kind, file.found.hidden_not_found) {
                let why = "`not_found` has to be `pub`, for the router to name it".to_owned();
                wrong(file, Some(line), why);
            }
            let mut pages = 0;
            for route in &file.found.routes {
                let line = Some(route.line);
                if route.answer == Answer::Page {
                    pages += 1;
                    if let Some(why) = misplaced(file, route, pages) {
                        wrong(file, line, why);
                    }
                } else if under(&route.address, &file.name.address).is_none() {
                    let why = format!(
                        "`{}` is not under `{}`, which this file is named for",
                        route.address, file.name.address
                    );
                    wrong(file, line, why);
                }
                let shape = shape(&route.address);
                let (first, other) = *spelt.entry(shape.clone()).or_insert((file, route));
                if other.address != route.address && other.method != route.method {
                    let why = format!(
                        "`{}` is `{}` in `{}`, and axum takes one name for a parameter, whatever \
                         the method",
                        route.address, other.address, first.name.path
                    );
                    wrong(file, line, why);
                }
                if let Some((other, _)) = taken.insert((route.method, shape), (file, route)) {
                    let why = format!(
                        "`{} {}` is in `{}` too",
                        route.method.name(),
                        route.address,
                        other.name.path
                    );
                    wrong(file, line, why);
                }
            }
            let mut inside = files.iter().filter(|other| {
                let module: Vec<_> = other.name.names().collect();
                let own: Vec<_> = file.name.names().collect();
                module.starts_with(&own)
            });
            if file.name.kind == Kind::Route
                && inside.all(|file| file.found.routes.is_empty() && !file.found.layer)
            {
                let path = shown(&self.path.join(&file.name.path));
                warnings.push(format!(
                    "{path} has no route. The name of a file that is not a page begins with `-`"
                ));
            }
        }
        problems
    }

    /// Writes `text` to a file that `sdo` alone writes, or that is not there.
    fn write(&self, path: &Path, text: String, done: &mut Done) -> Result<(), Problems> {
        let written = match path.parent() {
            Some(parent) => std::fs::create_dir_all(parent),
            None => Ok(()),
        };
        written
            .and_then(|()| std::fs::write(path, &text))
            .map_err(|error| self.failed(path, &error))?;
        done.written.push((path.to_owned(), text));
        Ok(())
    }

    /// Writes `text` over a file that somebody may have open, if it still has
    /// what was read.
    fn write_over(
        &self,
        path: &Path,
        read: &str,
        text: String,
        done: &mut Done,
    ) -> Result<(), Problems> {
        let now = std::fs::read_to_string(path).map_err(|error| self.failed(path, &error))?;
        if now != read && !(read.is_empty() && now.trim().is_empty()) {
            let why = "it was written to as `sdo` was about to".to_owned();
            return Err(self.problem(path, None, why).into());
        }
        self.write(path, text, done)
    }

    fn problem(&self, path: &Path, line: Option<usize>, why: String) -> Problem {
        let path = shown(path);
        let at = match line {
            Some(line) => format!("{path}:{line}"),
            None => path,
        };
        Problem { at, why }
    }

    fn failed(&self, path: &Path, error: &std::io::Error) -> Problems {
        self.problem(path, None, error.to_string()).into()
    }
}

/// `path` from where `sdo` was started, if it is below there.
pub fn shown(path: &Path) -> String {
    let cwd = std::env::current_dir().unwrap_or_default();
    path.strip_prefix(&cwd)
        .unwrap_or(path)
        .display()
        .to_string()
}

impl From<Problem> for Problems {
    fn from(problem: Problem) -> Self {
        vec![problem].into()
    }
}

impl From<Vec<Problem>> for Problems {
    fn from(all: Vec<Problem>) -> Self {
        Self {
            all,
            are_rustc_s: false,
            written: Vec::new(),
        }
    }
}

/// Every file of Rust in `dir`, by its path from the first one.
fn walk(dir: &Path, below: &str, paths: &mut Vec<String>) -> std::io::Result<()> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        // A name that is not Unicode is in no address.
        if let Ok(name) = entry?.file_name().into_string()
            && !name.starts_with('.')
        {
            entries.push(name);
        }
    }
    entries.sort();
    for name in entries {
        let path = dir.join(&name);
        if path.is_dir() {
            walk(&path, &format!("{below}{name}/"), paths)?;
        } else if name.ends_with(name::ENDING) {
            paths.push(format!("{below}{name}"));
        }
    }
    Ok(())
}

/// Why a page cannot be in its file, if it cannot. It is the `nth` in there.
fn misplaced(file: &File, page: &Route, nth: usize) -> Option<String> {
    match file.name.kind {
        Kind::Root => Some(format!(
            "`{}` is a page, and `__root.rs` is around every page: the one at `/` is `index.rs`",
            page.name
        )),
        Kind::Around => Some(format!(
            "`{}` is a page, and this file has no address: it is what the pages in the folder of \
             its name share",
            page.name
        )),
        Kind::Beside => Some(format!(
            "`{}` is a page, and a file whose name begins with `-` has none",
            page.name
        )),
        Kind::Route if nth > 1 => Some(format!(
            "`{}` is a second page, and a file has one",
            page.name
        )),
        Kind::Route if page.address != file.name.address => Some(format!(
            "this file is `{}`, and its page says `{}`; `sdo routes` puts that right",
            file.name.address, page.address
        )),
        Kind::Route => None,
    }
}

/// What is left of `address` after `of`, if it is that or under it.
fn under<'a>(address: &'a str, of: &str) -> Option<&'a str> {
    if of == "/" {
        return Some(if address == "/" { "" } else { address });
    }
    let rest = address.strip_prefix(of)?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

/// An address without the names of its parameters, which tell none from another.
fn shape(address: &str) -> String {
    let segments = address.split('/');
    let shapes: Vec<_> = segments
        .map(|segment| {
            if segment.starts_with('{') {
                "{}"
            } else {
                segment
            }
        })
        .collect();
    shapes.join("/")
}

fn list(files: &[File]) -> Vec<Listed> {
    let mut routes: Vec<_> = files
        .iter()
        .flat_map(|file| file.found.routes.iter().map(move |route| (file, route)))
        .collect();
    routes.sort_by_key(|(_, route)| (&route.address, route.method));
    routes
        .into_iter()
        .map(|(file, route)| Listed {
            method: route.method.name(),
            address: route.address.clone(),
            file: file.name.path.clone(),
            answer: match &route.answer {
                Answer::Page => route.name.clone(),
                Answer::Handler(name) => name.clone(),
            },
        })
        .collect()
}

#[cfg(test)]
mod tests;
