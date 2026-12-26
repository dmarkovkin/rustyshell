//! The ports a bookmark forwards, as `ssh` takes them with `-L`, `-R` and `-D`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// A port here leads to one the server reaches.
    Local,
    /// A port on the server leads to one reached from here.
    Remote,
    /// A port here is a SOCKS proxy that goes out from the server.
    Dynamic,
}

impl Direction {
    pub const ALL: [Self; 3] = [Self::Local, Self::Remote, Self::Dynamic];

    /// The option of `ssh`.
    pub fn option(self) -> &'static str {
        match self {
            Self::Local => "-L",
            Self::Remote => "-R",
            Self::Dynamic => "-D",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "To the server  -L",
            Self::Remote => "From the server  -R",
            Self::Dynamic => "SOCKS proxy  -D",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Local => "A port on this computer leads to a service the server reaches.",
            Self::Remote => "A port on the server leads to a service this computer reaches.",
            Self::Dynamic => "Programs here that use the proxy go out from the server.",
        }
    }

    pub fn example(self) -> &'static str {
        match self {
            Self::Local => "8080, 8080:80 or 5432:db.internal:5432",
            Self::Remote => "9000, 9000:3000 or 9000:192.168.0.10:80",
            Self::Dynamic => "1080",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Forward {
    pub direction: Direction,
    /// The address that listens. Without one, only the machine itself can connect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<String>,
    pub port: u16,
    /// Where it leads. A proxy has no such place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<(String, u16)>,
}

const LOCALHOST: &str = "localhost";

/// Splits at colons outside brackets, which hold addresses of IPv6.
fn split(input: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut rest = input;
    loop {
        if let Some(inner) = rest.strip_prefix('[') {
            let (address, after) = inner.split_once(']')?;
            parts.push(address);
            match after.strip_prefix(':') {
                Some(after) => rest = after,
                None => return after.is_empty().then_some(parts),
            }
        } else {
            match rest.split_once(':') {
                Some((part, after)) => {
                    parts.push(part);
                    rest = after;
                }
                None => {
                    parts.push(rest);
                    return Some(parts);
                }
            }
        }
    }
}

fn port(text: &str) -> Option<u16> {
    text.parse().ok().filter(|port| *port != 0)
}

fn host(text: &str) -> Option<String> {
    let allowed = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '.' | '-' | '_' | ':' | '%');
    (!text.is_empty() && !text.starts_with('-') && text.chars().all(allowed)).then(|| text.to_owned())
}

fn bracketed(host: &str) -> String {
    if host.contains(':') { format!("[{host}]") } else { host.to_owned() }
}

impl Forward {
    /// Reads what `ssh` takes, and the port alone or two ports for what is on `localhost`.
    pub fn parse(direction: Direction, input: &str) -> Result<Self, String> {
        let bind = |text: &str| if text == "*" { Some(text.to_owned()) } else { host(text) };
        let parts = split(input.trim()).unwrap_or_default();
        let read = || -> Option<Self> {
            let (bind, port, target) = match (direction, parts.as_slice()) {
                (Direction::Dynamic, [listen]) => (None, port(listen)?, None),
                (Direction::Dynamic, [address, listen]) => (Some(bind(address)?), port(listen)?, None),
                (Direction::Dynamic, _) => return None,
                (_, [listen]) => (None, port(listen)?, Some((LOCALHOST.to_owned(), port(listen)?))),
                (_, [listen, to]) => (None, port(listen)?, Some((LOCALHOST.to_owned(), port(to)?))),
                (_, [listen, name, to]) => (None, port(listen)?, Some((host(name)?, port(to)?))),
                (_, [address, listen, name, to]) => (Some(bind(address)?), port(listen)?, Some((host(name)?, port(to)?))),
                _ => return None,
            };
            Some(Self { direction, bind, port, target })
        };
        match read() {
            Some(forward) => Ok(forward),
            None if direction == Direction::Dynamic => Err("Use a port, or address:port.".to_owned()),
            None => Err("Use port, port:port, port:host:port or address:port:host:port.".to_owned()),
        }
    }

    /// The value of its option of `ssh`.
    pub fn value(&self) -> String {
        let listen = match &self.bind {
            Some(bind) => format!("{}:{}", bracketed(bind), self.port),
            None => self.port.to_string(),
        };
        match &self.target {
            Some((host, port)) => format!("{listen}:{}:{port}", bracketed(host)),
            None => listen,
        }
    }

    pub fn arguments(&self) -> [String; 2] {
        [self.direction.option().to_owned(), self.value()]
    }

    /// Whether both would listen at the same place.
    pub fn same_place(&self, other: &Self) -> bool {
        let on_server = |forward: &Self| forward.direction == Direction::Remote;
        on_server(self) == on_server(other) && self.port == other.port && self.bind == other.bind
    }

    /// Where it listens, as one would type it.
    pub fn listens(&self) -> String {
        let host = self.bind.as_deref().map_or_else(|| LOCALHOST.to_owned(), bracketed);
        format!("{host}:{}", self.port)
    }

    /// Where it leads, in words.
    pub fn leads(&self) -> String {
        match &self.target {
            Some((host, port)) => format!("{}:{port}", bracketed(host)),
            None => "anywhere".to_owned(),
        }
    }

    /// The address a browser here opens, for a port here that leads to a service.
    pub fn address(&self) -> Option<String> {
        let (Direction::Local, Some((_, target))) = (self.direction, &self.target) else { return None };
        let host = match self.bind.as_deref() {
            // It listens everywhere, so also here.
            None | Some("*" | "0.0.0.0" | "::") => LOCALHOST.to_owned(),
            Some(bind) => bracketed(bind),
        };
        let scheme = if matches!(target, 443 | 8443) { "https" } else { "http" };
        Some(format!("{scheme}://{host}:{}", self.port))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(direction: Direction, input: &str) -> Forward {
        Forward::parse(direction, input).expect(input)
    }

    #[test]
    fn short_and_full_forms_become_what_ssh_takes() {
        use Direction::{Dynamic, Local, Remote};
        for (direction, input, value) in [
            (Local, "8080", "8080:localhost:8080"),
            (Local, " 8080:80 ", "8080:localhost:80"),
            (Local, "5432:db.internal:5433", "5432:db.internal:5433"),
            (Remote, "*:9000:127.0.0.1:3000", "*:9000:127.0.0.1:3000"),
            (Local, "[::1]:8080:[fe80::1]:80", "[::1]:8080:[fe80::1]:80"),
            (Dynamic, "1080", "1080"),
            (Dynamic, "127.0.0.1:1080", "127.0.0.1:1080"),
        ] {
            let forward = read(direction, input);
            assert_eq!(forward.arguments(), [direction.option().to_owned(), value.to_owned()], "{input}");
            assert_eq!(read(direction, &forward.value()), forward, "{input}");
        }
    }

    #[test]
    fn what_is_no_port_is_refused() {
        for input in ["", "0", "70000", "a", "80:", ":80", "80:a b:80", "80:-x:80", "1:2:3:4:5", "[::1:80", "[::1]80", "80:$(x):80"] {
            assert!(Forward::parse(Direction::Local, input).is_err(), "{input}");
        }
        assert!(Forward::parse(Direction::Dynamic, "1080:host:80").is_err());
    }

    #[test]
    fn a_local_port_opens_in_a_browser() {
        let address = |input: &str| read(Direction::Local, input).address();
        assert_eq!(address("8080:80").as_deref(), Some("http://localhost:8080"));
        assert_eq!(address("0.0.0.0:8080:web:443").as_deref(), Some("https://localhost:8080"));
        assert_eq!(address("[::1]:8080:web:80").as_deref(), Some("http://[::1]:8080"));
        assert_eq!(read(Direction::Remote, "8080").address(), None);
        assert_eq!(read(Direction::Dynamic, "1080").address(), None);
    }

    #[test]
    fn one_port_can_listen_here_and_there() {
        let local = read(Direction::Local, "8080:80");
        assert!(local.same_place(&read(Direction::Dynamic, "8080")));
        assert!(local.same_place(&read(Direction::Local, "8080:other:81")));
        assert!(!local.same_place(&read(Direction::Remote, "8080")));
    }
}
