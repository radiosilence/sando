//! Writes Sando.toml's constants for `sando::include_config!()`, and reads the
//! API's schema, which every query is checked against.

fn main() {
    if let Err(error) = sando::build::configure() {
        panic!("{error}");
    }
    let schema = cynic_codegen::register_schema("shop").from_sdl_file("schema.graphql");
    if let Err(error) = schema.and_then(|schema| schema.as_default()) {
        panic!("schema.graphql: {error}");
    }
}
