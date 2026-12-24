//! Writes Sando.toml's constants for `sando::include_config!()`.

fn main() {
    if let Err(error) = sando::build::configure() {
        panic!("{error}");
    }
}
