//! Pictures with every other line of a whole one.

/// Which lines of the whole picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The first, the third and so on.
    Upper,
    Lower,
}
