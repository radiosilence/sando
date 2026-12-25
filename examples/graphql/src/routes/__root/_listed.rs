//! A book in a list, on whichever page the list is.

use askamastar::{Address as _, view};

use super::super::authors::slug::Author;
use super::super::books::slug::Book;
use crate::api::{Pence, schema};

/// What a list asks for of each of its books, and how it shows it.
#[derive(cynic::QueryFragment)]
#[cynic(graphql_type = "Book")]
#[view("__root/_listed.html")]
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
