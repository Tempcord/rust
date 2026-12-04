use std::collections::HashMap;
use std::fmt::Display;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Literal(String),
    Placeholder(String),
}

/// A custom ID pattern such as `tournament.accept.{team}`.
///
/// Discord hands back exactly the string a component was built with, so state a handler needs
/// travels inside the ID. The attribute macros compile each pattern and also generate a
/// builder, so `accept::id(42)` makes `tournament.accept.42`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomId {
    pattern: String,
    parts: Vec<Part>,
}

impl CustomId {
    /// # Errors
    ///
    /// When braces don't pair up, a placeholder is empty, or two placeholders touch, which
    /// would make the ID impossible to split.
    pub fn compile(pattern: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        let mut rest = pattern;

        while let Some(start) = rest.find('{') {
            if start > 0 {
                parts.push(Part::Literal(rest[..start].to_owned()));
            }
            let end = rest[start..]
                .find('}')
                .ok_or_else(|| format!("`{pattern}` opens a `{{` it never closes"))?
                + start;
            let name = &rest[start + 1..end];
            if name.is_empty() || name.contains('{') {
                return Err(format!("`{pattern}` has an empty or nested placeholder"));
            }
            if matches!(parts.last(), Some(Part::Placeholder(_))) {
                return Err(format!("`{pattern}` has two placeholders with nothing between them"));
            }
            parts.push(Part::Placeholder(name.to_owned()));
            rest = &rest[end + 1..];
        }

        if rest.contains('}') {
            return Err(format!("`{pattern}` closes a `}}` it never opened"));
        }
        if !rest.is_empty() {
            parts.push(Part::Literal(rest.to_owned()));
        }

        Ok(Self {
            pattern: pattern.to_owned(),
            parts,
        })
    }

    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    pub fn is_literal(&self) -> bool {
        self.parts.iter().all(|part| matches!(part, Part::Literal(_)))
    }

    pub fn placeholders(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|part| match part {
            Part::Placeholder(name) => Some(name.as_str()),
            Part::Literal(_) => None,
        })
    }

    /// The placeholders' values when `id` matches, or `None`.
    pub fn matches(&self, id: &str) -> Option<HashMap<String, String>> {
        let mut values = HashMap::new();
        let mut rest = id;
        let mut parts = self.parts.iter().peekable();

        while let Some(part) = parts.next() {
            match part {
                Part::Literal(literal) => rest = rest.strip_prefix(literal.as_str())?,
                Part::Placeholder(name) => {
                    let end = match parts.peek() {
                        Some(Part::Literal(next)) => rest.find(next.as_str())?,
                        _ => rest.len(),
                    };
                    if end == 0 {
                        return None;
                    }
                    values.insert(name.clone(), rest[..end].to_owned());
                    rest = &rest[end..];
                }
            }
        }

        rest.is_empty().then_some(values)
    }

    /// Fill in the placeholders.
    ///
    /// # Panics
    ///
    /// When a placeholder has no value: the generated builders always pass every one.
    pub fn build(&self, values: &[(&str, &dyn Display)]) -> String {
        self.parts
            .iter()
            .map(|part| match part {
                Part::Literal(literal) => literal.clone(),
                Part::Placeholder(name) => values
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.to_string())
                    .unwrap_or_else(|| panic!("no value for `{{{name}}}` in `{}`", self.pattern)),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::CustomId;

    #[test]
    fn placeholders_carry_state_through_the_id() {
        let id = CustomId::compile("tournament.accept.{team}").unwrap();

        assert_eq!(id.build(&[("team", &42)]), "tournament.accept.42");
        assert_eq!(id.matches("tournament.accept.42").unwrap()["team"], "42");
        assert_eq!(id.matches("tournament.reject.42"), None);
        assert_eq!(id.matches("tournament.accept."), None);
    }

    #[test]
    fn placeholders_split_on_the_literal_between_them() {
        let id = CustomId::compile("ban.{member}.{days}d").unwrap();
        let values = id.matches("ban.123.7d").unwrap();

        assert_eq!(values["member"], "123");
        assert_eq!(values["days"], "7");
    }

    #[test]
    fn malformed_patterns_are_refused() {
        assert!(CustomId::compile("a.{b").is_err());
        assert!(CustomId::compile("a.{}").is_err());
        assert!(CustomId::compile("a.{b}{c}").is_err());
        assert!(CustomId::compile("a.b}").is_err());
    }
}
