//! Route paths such as `/guilds/{guild}/members/{member}`, for Tempcord HTTP. A crate of its
//! own, with no dependencies, so the `#[route]` macro checks paths at compile time with the same
//! code that matches them.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Named(String),
}

/// A compiled route path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    pattern: String,
    segments: Vec<Segment>,
}

impl Path {
    /// # Errors
    ///
    /// What's wrong with the path, in words.
    pub fn parse(pattern: &str) -> Result<Self, String> {
        if !pattern.starts_with('/') {
            return Err(format!("`{pattern}` must start with `/`."));
        }

        let mut segments = Vec::new();
        for part in split(pattern) {
            if let Some(name) = part.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')) {
                let valid = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if !valid {
                    return Err(format!("`{{{name}}}` in `{pattern}` must be named like a Rust variable."));
                }
                if segments.contains(&Segment::Named(name.to_owned())) {
                    return Err(format!("`{pattern}` names `{{{name}}}` twice."));
                }
                segments.push(Segment::Named(name.to_owned()));
            } else if part.contains(['{', '}']) {
                return Err(format!(
                    "`{part}` in `{pattern}` mixes text and a segment; a named segment is a whole part of the path, such as `/{{id}}`."
                ));
            } else {
                segments.push(Segment::Literal(part.to_owned()));
            }
        }

        Ok(Self { pattern: pattern.to_owned(), segments })
    }

    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// The named segments, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.segments.iter().filter_map(|segment| match segment {
            Segment::Named(name) => Some(name.as_str()),
            Segment::Literal(_) => None,
        })
    }

    /// Fewer named segments first, so a literal path wins over one that would also match it.
    pub fn specificity(&self) -> (usize, usize) {
        let named = self.names().count();
        (named, usize::MAX - self.segments.len())
    }

    /// The named segments' values when `path` matches. A segment never spans a slash, and a
    /// trailing slash makes no difference.
    pub fn matches(&self, path: &str) -> Option<HashMap<String, String>> {
        let parts: Vec<&str> = split(path).collect();
        if parts.len() != self.segments.len() {
            return None;
        }

        let mut values = HashMap::new();
        for (segment, part) in self.segments.iter().zip(parts) {
            match segment {
                Segment::Literal(literal) if literal == part => {}
                Segment::Named(name) if !part.is_empty() => {
                    values.insert(name.clone(), decode(part));
                }
                _ => return None,
            }
        }
        Some(values)
    }
}

fn split(path: &str) -> impl Iterator<Item = &str> {
    path.trim_matches('/').split('/').filter(|part| !part.is_empty())
}

/// Percent-decoding, with `+` left alone (it means a space only in query strings).
pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = text.get(i + 1..i + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::Path;

    #[test]
    fn named_segments_match_one_part_each() {
        let path = Path::parse("/guilds/{guild}/members/{member}").unwrap();
        let values = path.matches("/guilds/1/members/2/").unwrap();
        assert_eq!((values["guild"].as_str(), values["member"].as_str()), ("1", "2"));
        assert!(path.matches("/guilds/1/members").is_none());
        assert!(Path::parse("/guilds/{guild}").unwrap().matches("/guilds/1/members").is_none());
        assert_eq!(Path::parse("/u/{name}").unwrap().matches("/u/J%C3%B6rg").unwrap()["name"], "Jörg");
    }

    #[test]
    fn bad_paths_say_what_is_wrong() {
        assert!(Path::parse("health").unwrap_err().contains("start with"));
        assert!(Path::parse("/a/{1x}").unwrap_err().contains("named like"));
        assert!(Path::parse("/a/{id}/{id}").unwrap_err().contains("twice"));
        assert!(Path::parse("/file.{ext}").unwrap_err().contains("mixes"));
        assert!(Path::parse("/").unwrap().matches("/").is_some());
    }
}
