//! What the shop has.

use async_graphql::SimpleObject;

#[derive(Clone, Copy, SimpleObject)]
#[graphql(complex)]
pub struct Book {
    /// What it goes by in an address.
    pub slug: &'static str,
    pub title: &'static str,
    /// When it was first published.
    pub year: i32,
    /// In pence.
    pub price: i32,
    pub about: &'static str,
    #[graphql(skip)]
    pub author: &'static str,
}

impl Book {
    /// Who wrote it.
    pub fn by(&self) -> Author {
        let mut authors = AUTHORS.iter();
        let by = authors.find(|author| author.slug == self.author);
        *by.expect("every book's author is one of the authors")
    }
}

#[derive(Clone, Copy, SimpleObject)]
#[graphql(complex)]
pub struct Author {
    /// What they go by in an address.
    pub slug: &'static str,
    pub name: &'static str,
    pub about: &'static str,
}

/// The one that came in last first.
pub const BOOKS: [Book; 10] = [
    Book {
        slug: "the-moonstone",
        title: "The Moonstone",
        year: 1868,
        price: 899,
        about: "A yellow diamond is stolen on the night that it is given, and those who were in \
                the house tell what each of them knows.",
        author: "wilkie-collins",
    },
    Book {
        slug: "villette",
        title: "Villette",
        year: 1853,
        price: 999,
        about: "Lucy Snowe leaves England with nothing and finds work at a girls' school in a \
                foreign town.",
        author: "charlotte-bronte",
    },
    Book {
        slug: "the-last-man",
        title: "The Last Man",
        year: 1826,
        price: 1099,
        about: "A plague empties the world at the end of the twenty-first century, and the one \
                man who is left writes it down.",
        author: "mary-shelley",
    },
    Book {
        slug: "middlemarch",
        title: "Middlemarch",
        year: 1871,
        price: 1250,
        about: "Dorothea Brooke wants to do some good in the world, and marries the wrong man \
                for it.",
        author: "george-eliot",
    },
    Book {
        slug: "far-from-the-madding-crowd",
        title: "Far from the Madding Crowd",
        year: 1874,
        price: 799,
        about: "Bathsheba Everdene inherits a farm, runs it herself, and is courted by a \
                shepherd, a farmer and a sergeant.",
        author: "thomas-hardy",
    },
    Book {
        slug: "the-woman-in-white",
        title: "The Woman in White",
        year: 1860,
        price: 999,
        about: "Late at night, on the road to London, a drawing master is stopped by a woman \
                dressed in white.",
        author: "wilkie-collins",
    },
    Book {
        slug: "frankenstein",
        title: "Frankenstein",
        year: 1818,
        price: 650,
        about: "A student makes a living creature, and will have nothing to do with it.",
        author: "mary-shelley",
    },
    Book {
        slug: "jane-eyre",
        title: "Jane Eyre",
        year: 1847,
        price: 850,
        about: "A governess comes to Thornfield Hall, where nobody will say what is on the \
                third floor.",
        author: "charlotte-bronte",
    },
    Book {
        slug: "silas-marner",
        title: "Silas Marner",
        year: 1861,
        price: 599,
        about: "A weaver whose gold has been stolen finds a child asleep at his hearth.",
        author: "george-eliot",
    },
    Book {
        slug: "tess-of-the-d-urbervilles",
        title: "Tess of the d'Urbervilles",
        year: 1891,
        price: 899,
        about: "A carter hears that his family was once a great one, and sends his daughter to \
                claim kin.",
        author: "thomas-hardy",
    },
];

pub const AUTHORS: [Author; 5] = [
    Author {
        slug: "charlotte-bronte",
        name: "Charlotte Brontë",
        about: "Born in Yorkshire in 1816. Her first novels came out under the name of Currer \
                Bell.",
    },
    Author {
        slug: "george-eliot",
        name: "George Eliot",
        about: "The name that Mary Ann Evans, born in Warwickshire in 1819, wrote her novels \
                under.",
    },
    Author {
        slug: "mary-shelley",
        name: "Mary Shelley",
        about: "Born in London in 1797. She began Frankenstein at eighteen, by Lake Geneva.",
    },
    Author {
        slug: "thomas-hardy",
        name: "Thomas Hardy",
        about: "Born in Dorset in 1840. He was an architect first, and gave up novels for \
                poetry.",
    },
    Author {
        slug: "wilkie-collins",
        name: "Wilkie Collins",
        about: "Born in London in 1824. Most of his novels came out a part at a time, in \
                magazines.",
    },
];
