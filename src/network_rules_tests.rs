use super::{Block, Protocol};

fn shown(input: &str) -> String {
    Block::parse(input).unwrap_or_else(|error| panic!("{input}: {error}")).to_string()
}

#[test]
fn reads_addresses_blocks_and_ports() {
    assert_eq!(shown("203.0.113.7"), "203.0.113.7");
    assert_eq!(shown("203.0.113.7/32"), "203.0.113.7");
    assert_eq!(shown("10.0.0.0/8"), "10.0.0.0/8");
    assert_eq!(shown("  192.168.0.0/16   TCP:5432 "), "192.168.0.0/16 tcp:5432");
    assert_eq!(shown("2001:db8::/32 udp:53"), "2001:db8::/32 udp:53");
    assert_eq!(shown("::1"), "::1");
    assert_eq!(shown("tcp:25"), "tcp:25");
    assert_eq!(shown("udp:1000-2000"), "udp:1000-2000");
    assert_eq!(shown("1.2.3.4 tcp"), "1.2.3.4 tcp");
    assert_eq!(shown("1.2.3.4 any"), "1.2.3.4", "any protocol on any port is the address alone");
    assert_eq!(shown("0.0.0.0/0 any:443"), "0.0.0.0/0 any:443");
    let block = Block::parse("10.0.0.0/8 tcp:80-81").expect("block");
    assert_eq!(block.network, Some(("10.0.0.0".parse().expect("address"), 8)));
    assert_eq!(block.ports, Some((Protocol::Tcp, Some((80, 81)))));
}

#[test]
fn says_what_is_wrong() {
    let error = |input: &str| Block::parse(input).expect_err(input);
    assert!(error("example.com").contains("cannot be blocked"));
    assert!(error("10.1.2.3/8").contains("did you mean 10.0.0.0/8?"));
    assert!(error("10.0.0.0/33").contains("from 0 to 32"));
    assert!(error("tcp:0").contains("from 1 to 65535"));
    assert!(error("tcp:70000").contains("from 1 to 65535"));
    assert!(error("tcp:90-80").contains("backwards"));
    for input in ["", "1.2.3.4 5.6.7.8", "tcp udp", "tcp:25 1.2.3.4", "1.2.3.4 tcp:25 extra", "icmp"] {
        assert!(Block::parse(input).is_err(), "{input:?}");
    }
}

#[test]
fn is_saved_as_written_out() {
    let blocks = vec![Block::parse("10.0.0.0/8 tcp:22").expect("block"), Block::parse("udp:53").expect("block")];
    let saved = serde_json::to_string(&blocks).expect("json");
    assert_eq!(saved, r#"["10.0.0.0/8 tcp:22","udp:53"]"#);
    assert_eq!(serde_json::from_str::<Vec<Block>>(&saved).expect("json"), blocks);
    assert!(serde_json::from_str::<Vec<Block>>(r#"["nonsense"]"#).is_err());
}
