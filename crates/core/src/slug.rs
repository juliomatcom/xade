//! File name slugs.

/// Longest slug a file name takes.
const MAX_SLUG_LEN: usize = 40;

/// The ASCII alphanumeric words of an already lower-cased text.
pub(crate) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
}

/// `name` as lower-case words joined by hyphens, or `fallback` when it has none.
pub(crate) fn slug(name: &str, fallback: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let mut slug = words(&lower).collect::<Vec<_>>().join("-");
    slug.truncate(MAX_SLUG_LEN);
    match slug.trim_end_matches('-') {
        "" => fallback.to_string(),
        trimmed => trimmed.to_string(),
    }
}
