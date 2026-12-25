//! A book in a list, on whichever page the list is.

use askamastar::{Address as _, view};

use crate::api::{Pence, schema};
use crate::routes::authors::_slug::Author;
use crate::routes::books::_slug::Book;

/// What a list asks for of each of its books, and how it shows it.
#[derive(cynic::QueryFragment)]
#[cynic(graphql_type = "Book")]
#[view("-listed.html")]
pub struct Listed {
    slug: String,
    title: String,
    year: i32,
    price: Pence,
    author: By,
}

#[derive(cynic::QueryFragment)]
#[cynic(graphql_type = "Author")]
struct By {
    slug: String,
    name: String,
}
