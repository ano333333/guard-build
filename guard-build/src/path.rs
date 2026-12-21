//! Module and item paths as the analysis spells them: `crate::a::b` for a local module or
//! definition, `::std::fs` for an external path. Paths stay `&str` because the public API
//! and every map key use strings; these helpers keep their conventions in one place.

/// Whether the path names something outside the crate (`::std::fs`).
pub(crate) fn is_external(path: &str) -> bool {
    path.starts_with("::")
}

/// Whether `path` is `root` or lies in its subtree, comparing whole segments.
pub(crate) fn within(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|tail| tail.starts_with("::"))
}

/// The path without its last segment, or None for a single segment such as `crate`.
pub(crate) fn parent(path: &str) -> Option<&str> {
    path.rsplit_once("::").map(|(parent, _)| parent)
}

/// The path itself, then each parent up to its first segment.
pub(crate) fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |p| parent(p))
}

/// The longest of `roots` whose subtree contains `path`: the innermost module defining
/// an item, or the narrowest group containing an external path.
pub(crate) fn innermost<'a, S: AsRef<str> + 'a>(
    roots: impl IntoIterator<Item = &'a S>,
    path: &str,
) -> Option<&'a S> {
    roots
        .into_iter()
        .filter(|root| within(path, root.as_ref()))
        .max_by_key(|root| root.as_ref().len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtrees_compare_whole_segments() {
        assert!(within("crate::a", "crate::a"));
        assert!(within("crate::a::b", "crate::a"));
        assert!(!within("crate::ab", "crate::a"));
        assert!(!within("crate", "crate::a"));
    }

    #[test]
    fn ancestors_walk_up_to_the_first_segment() {
        assert_eq!(
            ancestors("crate::a::b").collect::<Vec<_>>(),
            ["crate::a::b", "crate::a", "crate"]
        );
        assert_eq!(parent("crate"), None);
        assert_eq!(parent("::std::fs"), Some("::std"));
    }

    #[test]
    fn innermost_prefers_the_deepest_root() {
        let modules = ["crate", "crate::a", "crate::a::b", "crate::ab"].map(String::from);
        assert_eq!(
            innermost(&modules, "crate::a::b::f").map(String::as_str),
            Some("crate::a::b")
        );
        assert_eq!(
            innermost(&modules, "crate::abc").map(String::as_str),
            Some("crate")
        );
        assert_eq!(innermost(&modules, "::std"), None);
    }
}
