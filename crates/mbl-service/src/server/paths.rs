//! Filesystem path rules for library roots and the admin folder browser.

use std::path::Path;

pub use mbl_core::folders::{DirEntry, DirListing};
pub(crate) use mbl_core::folders::{canonical_root, list_dirs};

/// True if one path equals or contains the other (component-wise).
pub(crate) fn overlaps(a: &str, b: &str) -> bool {
    let (a, b) = (normalize(a), normalize(b));
    Path::new(&a).starts_with(&b) || Path::new(&b).starts_with(&a)
}

fn normalize(p: &str) -> String {
    if cfg!(windows) { p.to_lowercase() } else { p.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_is_component_wise() {
        assert!(overlaps("/media/movies", "/media/movies"));
        assert!(overlaps("/media", "/media/movies"));
        assert!(overlaps("/media/movies/hd", "/media/movies"));
        assert!(!overlaps("/media/movies", "/media/movies2"));
        assert!(!overlaps("/media/tv", "/media/movies"));
    }
}
