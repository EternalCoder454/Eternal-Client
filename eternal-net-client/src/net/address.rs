//! A server's address as typed, and vanilla's rules for reading one
//! (`ServerAddress.parseString`, over Guava's `HostAndPort.fromString`).

use std::fmt;

/// `ServerAddress`'s default port.
pub const DEFAULT_PORT: u16 = 25565;

/// A host and port, not yet resolved.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ServerAddr {
    pub host: String,
    pub port: u16,
}

impl ServerAddr {
    /// `host`, `host:port`, `[v6]` or `[v6]:port`; the port defaults to
    /// 25565. A host with more than one colon and no brackets is all host.
    /// `None` where vanilla falls back to its invalid address: an empty host,
    /// a port that isn't a number in range, or misplaced brackets.
    pub fn parse(input: &str) -> Option<Self> {
        // Eternal: pasted addresses carry spaces, a newline, a scheme or a
        // trailing slash (`https://play.example.net/`); each failed only at
        // the connect, with "Malformed label".
        let input = input.trim();
        let input = input.split_once("://").map_or(input, |(_, rest)| rest);
        let input = input.trim_end_matches('/');
        let (host, port) = match input.strip_prefix('[') {
            Some(rest) => {
                let (host, after) = rest.rsplit_once(']')?;
                // Guava takes the brackets for an IPv6 literal's.
                if !host.contains(':') {
                    return None;
                }
                match after.strip_prefix(':') {
                    // Digits only here; a bare `host:port` may carry a sign.
                    Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => (host, port),
                    Some(_) => return None,
                    None if after.is_empty() => (host, ""),
                    None => return None,
                }
            }
            None => match input.split_once(':') {
                Some((host, port)) if !port.contains(':') => (host, port),
                _ => (input, ""),
            },
        };
        let port = match port {
            "" => DEFAULT_PORT,
            // `Ints.tryParse` takes a minus sign but no plus, then the value
            // has to be a port.
            port if port.starts_with('+') => return None,
            port => u16::try_from(port.parse::<i32>().ok()?).ok()?,
        };
        if host.is_empty() {
            return None;
        }
        // Vanilla `ServerAddress.parseString` (`IDN.toASCII`): a name in
        // another script is looked up as punycode.
        let host = if host.is_ascii() {
            host.to_owned()
        } else {
            let ascii = hickory_resolver::proto::rr::Name::from_utf8(host)
                .ok()?
                .to_ascii();
            ascii.strip_suffix('.').unwrap_or(&ascii).to_owned()
        };
        Some(Self { host, port })
    }
}

impl fmt::Display for ServerAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.host, self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Option<(String, u16)> {
        ServerAddr::parse(input).map(|addr| (addr.host, addr.port))
    }

    fn addr(host: &str, port: u16) -> Option<(String, u16)> {
        Some((host.to_owned(), port))
    }

    #[test]
    fn pasted_addresses_are_cleaned_and_other_scripts_become_punycode() {
        let a = ServerAddr::parse("  https://Play.Example.net/\n").unwrap();
        assert_eq!((a.host.as_str(), a.port), ("Play.Example.net", 25565));
        let a = ServerAddr::parse("пример.рф:25570").unwrap();
        assert_eq!((a.host.as_str(), a.port), ("xn--e1afmkfd.xn--p1ai", 25570));
        assert!(ServerAddr::parse("host:99999").is_none());
        assert_eq!(ServerAddr::parse("::1").unwrap().host, "::1");
    }

    #[test]
    fn the_port_defaults_to_25565() {
        assert_eq!(parse("play.example.org"), addr("play.example.org", 25565));
        assert_eq!(parse("play.example.org:"), addr("play.example.org", 25565));
        assert_eq!(
            parse("play.example.org:25570"),
            addr("play.example.org", 25570)
        );
        assert_eq!(parse("127.0.0.1:1"), addr("127.0.0.1", 1));
        assert_eq!(parse("host:-0"), addr("host", 0));
    }

    #[test]
    fn ipv6_takes_brackets_to_carry_a_port() {
        assert_eq!(parse("[::1]"), addr("::1", 25565));
        assert_eq!(parse("[::1]:25570"), addr("::1", 25570));
        // Without brackets the colons are the host's.
        assert_eq!(parse("::1"), addr("::1", 25565));
        assert_eq!(parse("2001:db8::1"), addr("2001:db8::1", 25565));
    }

    #[test]
    fn what_vanilla_calls_invalid_is_none() {
        for input in [
            "",
            ":25565",
            "host:port",
            "host:65536",
            "host:99999999999",
            "host:-1",
            "host:+25565",
            "host: 25565",
            "[::1",
            "[::1]25565",
            "[host]:25565",
            "[::1]:port",
            "[::1]:-0",
        ] {
            assert_eq!(parse(input), None, "{input:?}");
        }
    }

    #[test]
    fn it_displays_as_host_and_port() {
        let addr = ServerAddr::parse("play.example.org").unwrap();
        assert_eq!(addr.to_string(), "play.example.org:25565");
    }
}
