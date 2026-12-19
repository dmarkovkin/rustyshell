//! Addresses a workspace's sandbox may not reach, written as `ADDRESS[/BITS] [PROTOCOL[:PORTS]]`:
//! `203.0.113.7`, `10.0.0.0/8`, `192.168.0.0/16 tcp:5432`, `2001:db8::/32`, or ports alone, as
//! `tcp:25` or `udp:1000-2000`. The protocol is `tcp`, `udp` or `any`.
//!
//! Windows sandboxes enforce them: a blocked destination is refused whatever else allows it.

use std::fmt;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Tcp,
    Udp,
    Any,
}

impl Protocol {
    fn name(self) -> &'static str {
        match self {
            Protocol::Tcp => "tcp",
            Protocol::Udp => "udp",
            Protocol::Any => "any",
        }
    }
}

/// One blocked destination: an address block, ports, or both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Block {
    /// The first address of the block and the bits that stay fixed; any address when `None`.
    pub network: Option<(IpAddr, u8)>,
    /// The protocol and the ports, first and last; every protocol and port when `None`.
    pub ports: Option<(Protocol, Option<(u16, u16)>)>,
}

const FORM: &str = "Write an address or block, then a protocol and ports if you like: 203.0.113.7, 10.0.0.0/8, \
                    10.0.0.0/8 tcp:5432, or tcp:25 alone.";

fn protocol(name: &str) -> Option<Protocol> {
    match name.to_ascii_lowercase().as_str() {
        "tcp" => Some(Protocol::Tcp),
        "udp" => Some(Protocol::Udp),
        "any" => Some(Protocol::Any),
        _ => None,
    }
}

fn ports(text: &str) -> Result<(u16, u16), String> {
    let number = |text: &str| text.trim().parse::<u16>().ok().filter(|port| *port > 0).ok_or(format!("{text} is no port: ports run from 1 to 65535."));
    let (first, last) = match text.split_once('-') {
        Some((first, last)) => (number(first)?, number(last)?),
        None => {
            let port = number(text)?;
            (port, port)
        }
    };
    if first > last {
        return Err(format!("{text} runs backwards: write the lower port first."));
    }
    Ok((first, last))
}

fn network(text: &str) -> Result<(IpAddr, u8), String> {
    let (address, bits) = match text.split_once('/') {
        Some((address, bits)) => (address, Some(bits)),
        None => (text, None),
    };
    let address: IpAddr = address.parse().map_err(|_| format!("{text} is no IP address. Names such as example.com cannot be blocked, only addresses."))?;
    let width = if address.is_ipv4() { 32 } else { 128 };
    let bits = match bits {
        Some(bits) => bits.parse::<u8>().ok().filter(|bits| *bits <= width).ok_or(format!("{text}: the bits after / run from 0 to {width}."))?,
        None => width,
    };
    let first = first_address(address, bits);
    if first != address {
        return Err(format!("{text} is not the start of its block; did you mean {first}/{bits}?"));
    }
    Ok((address, bits))
}

fn first_address(address: IpAddr, bits: u8) -> IpAddr {
    match address {
        IpAddr::V4(address) => {
            let mask = u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0);
            IpAddr::V4((u32::from(address) & mask).into())
        }
        IpAddr::V6(address) => {
            let mask = u128::MAX.checked_shl(128 - u32::from(bits)).unwrap_or(0);
            IpAddr::V6((u128::from(address) & mask).into())
        }
    }
}

impl Block {
    pub fn parse(input: &str) -> Result<Self, String> {
        let mut block = Block { network: None, ports: None };
        let words: Vec<&str> = input.split_whitespace().collect();
        if words.is_empty() || words.len() > 2 {
            return Err(FORM.to_owned());
        }
        for word in words {
            let (name, range) = word.split_once(':').map_or((word, None), |(name, range)| (name, Some(range)));
            match protocol(name) {
                Some(_) if block.ports.is_some() => return Err(FORM.to_owned()),
                Some(protocol) => block.ports = Some((protocol, range.map(ports).transpose()?)),
                None if block.network.is_some() || block.ports.is_some() => return Err(FORM.to_owned()),
                None => block.network = Some(network(word)?),
            }
        }
        if matches!(block.ports, Some((Protocol::Any, None))) {
            block.ports = None;
        }
        Ok(block)
    }
}

impl fmt::Display for Block {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut words = Vec::new();
        if let Some((address, bits)) = self.network {
            let width = if address.is_ipv4() { 32 } else { 128 };
            words.push(if bits == width { address.to_string() } else { format!("{address}/{bits}") });
        }
        match self.ports {
            Some((protocol, Some((first, last)))) if first == last => words.push(format!("{}:{first}", protocol.name())),
            Some((protocol, Some((first, last)))) => words.push(format!("{}:{first}-{last}", protocol.name())),
            Some((protocol, None)) => words.push(protocol.name().to_owned()),
            None => {}
        }
        formatter.write_str(&words.join(" "))
    }
}

impl TryFrom<String> for Block {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Block::parse(&text)
    }
}

impl From<Block> for String {
    fn from(block: Block) -> Self {
        block.to_string()
    }
}

#[cfg(test)]
#[path = "network_rules_tests.rs"]
mod tests;
