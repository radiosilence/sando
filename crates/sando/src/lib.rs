//! The library half of sando, a toolchain for server-rendered sites.
//!
//! `sdo` builds an app, runs it and crawls it, and expects nothing of it but
//! HTTP and two environment variables. This crate is the optional help for a
//! Rust app on the other side of that contract:
//!
//! - [`build::configure`] (feature `build`), called from `build.rs`, reads
//!   `Sando.toml` and writes its values as constants, which
//!   [`include_config!`] brings into the app. A template that names a locale
//!   field that does not exist then fails to compile.
//! - [`listener`] (feature `listener`, on by default) binds where `sdo` says.
//! - [`Assets`] (feature `assets`) gives templates the published name of
//!   each asset and serves them.
//! - [`pipeline`] (feature `pipeline`) is the hashing and rewriting `sdo`
//!   publishes assets with.
//!
//! The types below are what the generated constants are made of. They carry
//! no dependencies, so an app pays for nothing it does not call.

#[cfg(feature = "assets")]
mod assets;
#[cfg(feature = "build")]
pub mod build;
#[cfg(feature = "config")]
pub mod config;
#[cfg(feature = "listener")]
mod listener;
#[cfg(any(feature = "assets", feature = "pipeline"))]
pub mod manifest;
#[cfg(feature = "pipeline")]
pub mod pipeline;

#[cfg(feature = "assets")]
pub use assets::{AssetService, Assets, AssetsError, Body as AssetBody, HOUR, IMMUTABLE};

#[cfg(feature = "listener")]
pub use listener::{ListenerError, listener};

/// One of the site's locales, as `[i18n]` lists it, with its names from CLDR
/// or from `[i18n.overrides]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Locale {
    /// The BCP 47 code as written in `Sando.toml`: `en-GB`.
    pub code: &'static str,
    /// The language's name in that language: `Deutsch` for `de-DE`.
    pub name: &'static str,
    /// The region's name in that language, when the code names one:
    /// `Deutschland` for `de-DE`.
    pub place: Option<&'static str>,
    pub direction: Direction,
    /// What the locale's URLs start with: empty for a locale served at `/`,
    /// otherwise `/` and its code (`/de-DE`). A page's path is this followed
    /// by the path within the locale, so `/` becomes `{prefix}/`.
    pub prefix: &'static str,
}

impl Locale {
    /// The path of `path` (which starts with `/`) in this locale:
    /// `/cv` becomes `/de-DE/cv`.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.prefix)
    }
}

/// Which way a locale's script runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "config", derive(serde::Deserialize))]
#[cfg_attr(feature = "config", serde(rename_all = "lowercase"))]
pub enum Direction {
    Ltr,
    Rtl,
}

impl Direction {
    /// The value of HTML's `dir` attribute.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }
}

impl std::fmt::Display for Direction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a catalogue entry flagged `fuzzy` does, from `[i18n].fuzzy`.
///
/// A merge carries an old translation onto a changed message and flags it,
/// so a fuzzy entry usually translates a sentence that no longer exists.
/// `msgfmt` drops it, and [`Fuzzy::Skip`] is the default for that reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "config", derive(serde::Deserialize))]
#[cfg_attr(feature = "config", serde(rename_all = "lowercase"))]
pub enum Fuzzy {
    /// Ignore the translation and show the source text.
    #[default]
    Skip,
    /// Show the translation anyway.
    Serve,
}

/// Includes the constants [`build::configure`] wrote from `Sando.toml`.
///
/// Always:
///
/// - `ENTRIES: &[&str]`, `[prerender].entries` with `{locale}` expanded.
///
/// When `Sando.toml` sets them, and absent otherwise, so code that needs one
/// fails to compile against a configuration without it:
///
/// - `ORIGIN: &str`, from `[site].origin`.
/// - `SOURCE: &str`, `LOCALES: &[sando::Locale]` (in the order listed, the
///   source among them) and `FUZZY: sando::Fuzzy`, from `[i18n]`.
#[macro_export]
macro_rules! include_config {
    () => {
        include!(concat!(env!("OUT_DIR"), "/sando.rs"));
    };
}
