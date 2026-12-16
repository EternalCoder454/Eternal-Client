//! Java `.properties` files, as OptiFine's resource-pack formats write them:
//! `key=value` or `key: value` lines, `#` and `!` comments, `\` line
//! continuations and `\` escapes.

/// The file's entries in order; a later duplicate key wins in [`get`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Properties {
    entries: Vec<(String, String)>,
}

impl Properties {
    pub fn parse(text: &str) -> Self {
        let mut entries = Vec::new();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let mut logical = line.trim_start().to_owned();
            if logical.is_empty() || logical.starts_with('#') || logical.starts_with('!') {
                continue;
            }
            // A line ending in an odd number of backslashes continues.
            while ends_in_continuation(&logical) {
                logical.pop();
                match lines.next() {
                    Some(next) => logical.push_str(next.trim_start()),
                    None => break,
                }
            }
            let (key, value) = split_entry(&logical);
            entries.push((unescape(key.trim_end()), unescape(value.trim())));
        }
        Self { entries }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

fn ends_in_continuation(line: &str) -> bool {
    line.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

/// Splits at the first unescaped `=`, `:` or whitespace.
fn split_entry(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'=' | b':' => return (&line[..i], &line[i + 1..]),
            b' ' | b'\t' => {
                let rest = line[i..].trim_start();
                let rest = rest
                    .strip_prefix('=')
                    .or_else(|| rest.strip_prefix(':'))
                    .unwrap_or(rest);
                return (&line[..i], rest);
            }
            _ => i += 1,
        }
    }
    (line, "")
}

fn unescape(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(c);
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// OptiFine's integer range list: `1 3-5 8-`, `-5` meaning up to 5 and a
/// negative bound written in parentheses, `(-64)-0`.
pub fn parse_ranges(value: &str) -> Vec<(i64, i64)> {
    value
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .filter_map(parse_range)
        .collect()
}

fn parse_range(s: &str) -> Option<(i64, i64)> {
    let num = |t: &str| -> Option<i64> {
        let t = t.trim().trim_start_matches('(').trim_end_matches(')');
        t.parse::<f64>().ok().map(|f| f as i64)
    };
    // A leading `-` with no left number: "-5" is 0..=5? OptiFine reads it
    // as "up to 5"; a parenthesised negative is a number.
    if let Some(rest) = s.strip_prefix('-') {
        return Some((i64::MIN, num(rest)?));
    }
    // Find the separating dash, skipping one inside parentheses.
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '-' if depth == 0 => {
                let lo = num(&s[..i])?;
                let hi = &s[i + 1..];
                let hi = if hi.is_empty() { i64::MAX } else { num(hi)? };
                return Some((lo, hi));
            }
            _ => {}
        }
    }
    let n = num(s)?;
    Some((n, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_separators_comments_and_continuations() {
        let p = Properties::parse(
            "# comment\n! also\ntextures.1=2 3\nweights.1 : 5 5\nname.2 = regex:Dinnerbone|Grumm\n\
             biomes.3=plains \\\n   forest\nkey\\=with=eq\n",
        );
        assert_eq!(p.get("textures.1"), Some("2 3"));
        assert_eq!(p.get("weights.1"), Some("5 5"));
        assert_eq!(p.get("name.2"), Some("regex:Dinnerbone|Grumm"));
        assert_eq!(p.get("biomes.3"), Some("plains forest"));
        assert_eq!(p.get("key=with"), Some("eq"));
        assert_eq!(p.get("missing"), None);
    }

    #[test]
    fn later_keys_win_and_unicode_escapes_decode() {
        let p = Properties::parse("a=1\na=2\nb=caf\\u00e9\n");
        assert_eq!(p.get("a"), Some("2"));
        assert_eq!(p.get("b"), Some("café"));
    }

    #[test]
    fn ranges() {
        assert_eq!(
            parse_ranges("1 3-5 8- -2 (-64)-0"),
            vec![(1, 1), (3, 5), (8, i64::MAX), (i64::MIN, 2), (-64, 0)]
        );
        assert_eq!(
            parse_ranges("50%-100%".replace('%', "").as_str()),
            vec![(50, 100)]
        );
    }
}
