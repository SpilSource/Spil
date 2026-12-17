use super::*;

const FP: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn service_is_limited_to_the_bound_address_and_round_trips() {
    for endpoint in ["192.0.2.1:8000", "[2001:db8::1]:7420"] {
        let addr = endpoint.parse::<SocketAddr>().unwrap();
        let result = service(addr, "hub-id", "1.0", FP);
        assert!(result.is_ok());
        let (info, interface) = result.unwrap();
        assert!(matches!(interface, IfKind::Addr(ip) if ip == addr.ip()));
        assert!(!info.is_addr_auto());
        assert_eq!(info.get_type(), "_spil._tcp.local.");
        assert_eq!(info.get_hostname(), "spil.local.");
        assert_eq!(info.get_property_val_str("hub_id"), Some("hub-id"));
        assert_eq!(info.get_property_val_str("version"), Some("1.0"));
        assert_eq!(info.get_property_val_str("fingerprint"), Some(FP));
        assert_eq!(
            resolve(&info.as_resolved_service()),
            Some(Hub {
                hub_id: "hub-id".into(),
                version: "1.0".into(),
                fingerprint: FP.into(),
                addresses: vec![addr],
            })
        );
    }
}

#[test]
fn wildcard_binds_only_auto_select_the_bound_family() {
    for endpoint in ["0.0.0.0:7420", "[::]:7420"] {
        let addr = endpoint.parse::<SocketAddr>().unwrap();
        let result = service(addr, "hub", "1", FP);
        assert!(result.is_ok());
        let (info, interface) = result.unwrap();
        assert!(matches!(
            (addr, interface),
            (SocketAddr::V4(_), IfKind::IPv4) | (SocketAddr::V6(_), IfKind::IPv6)
        ));
        assert!(info.get_addresses().is_empty());
        assert!(info.is_addr_auto());
    }
}

#[test]
fn browse_filters_malformed_records_before_display() {
    let record = |id, version, fingerprint| {
        let txt = [
            ("hub_id", id),
            ("version", version),
            ("fingerprint", fingerprint),
        ];
        ServiceInfo::new(
            "_spil._tcp.local.",
            "hub",
            "spil.local.",
            "192.0.2.1",
            7420,
            &txt[..],
        )
        .unwrap()
        .as_resolved_service()
    };
    assert!(resolve(&record("hub", "1", FP)).is_some());
    for bad in [
        record("", "1", FP),
        record("hub\nfake", "1", FP),
        record("hub", "\u{1b}[2J", FP),
        record("hub", "1", "abc"),
        record("hub", "1", &"G".repeat(64)),
    ] {
        assert!(resolve(&bad).is_none());
    }
}

#[test]
#[ignore = "requires multicast on loopback"]
fn live_loopback_advertisement_and_browse() {
    let addr = "127.0.0.1:7420".parse().unwrap();
    let registration = advertise(addr, "test-loopback", "1", FP);
    assert!(registration.is_ok());
    let hubs = browse(Duration::from_secs(3)).unwrap();
    assert!(
        hubs.iter()
            .any(|hub| hub.fingerprint == FP && hub.addresses == [addr])
    );
    drop(registration);
    let hubs = browse(Duration::from_secs(2)).unwrap();
    assert!(!hubs.iter().any(|hub| hub.fingerprint == FP));
}
