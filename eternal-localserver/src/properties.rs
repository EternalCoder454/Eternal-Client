//! `server.properties`: read, change a few keys, write back with every other
//! line (and comment) as it was.

/// A `key=value` file kept line by line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties {
    lines: Vec<String>,
}

impl Properties {
    pub fn parse(text: &str) -> Self {
        Self {
            lines: text.lines().map(str::to_owned).collect(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().find_map(|l| {
            let (k, v) = split(l)?;
            (k == key).then_some(v)
        })
    }

    /// Sets `key`, in place if it's there, else appended.
    pub fn set(&mut self, key: &str, value: &str) {
        let line = format!("{key}={}", value.replace('\n', " "));
        match self
            .lines
            .iter_mut()
            .find(|l| split(l).is_some_and(|(k, _)| k == key))
        {
            Some(l) => *l = line,
            None => self.lines.push(line),
        }
    }

    /// Every `key=value` pair, in file order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.lines.iter().filter_map(|l| split(l))
    }

    pub fn to_text(&self) -> String {
        let mut s = self.lines.join("\n");
        s.push('\n');
        s
    }
}

fn split(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('!') {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    Some((k.trim(), v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_comments_and_order() {
        let mut p = Properties::parse("#Minecraft server properties\nmotd=A\nserver-port=25565\n");
        assert_eq!(p.get("server-port"), Some("25565"));
        p.set("server-port", "41234");
        p.set("online-mode", "false");
        assert_eq!(
            p.to_text(),
            "#Minecraft server properties\nmotd=A\nserver-port=41234\nonline-mode=false\n"
        );
        assert_eq!(p.entries().count(), 3);
    }
}
