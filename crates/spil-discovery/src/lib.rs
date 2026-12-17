//! DNS-SD advertisement and discovery of Spil hubs.

use std::{
    collections::BTreeMap,
    fmt,
    net::SocketAddr,
    time::{Duration, Instant},
};

use mdns_sd::{
    IfKind, RecvTimeoutError, ResolvedService, ScopedIp, ServiceDaemon, ServiceEvent, ServiceInfo,
};

const SERVICE: &str = "_spil._tcp.local.";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid Spil service")]
    InvalidService,
    #[error(transparent)]
    Mdns(#[from] mdns_sd::Error),
}

struct Daemon(ServiceDaemon);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

/// Keep this handle alive for the lifetime of the listener.
#[must_use]
pub struct Advertisement {
    daemon: Daemon,
    fullname: String,
}

impl fmt::Debug for Advertisement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Advertisement")
            .field("fullname", &self.fullname)
            .finish_non_exhaustive()
    }
}

impl Drop for Advertisement {
    fn drop(&mut self) {
        if let Ok(status) = self.daemon.0.unregister(&self.fullname) {
            let _ = status.recv_timeout(Duration::from_millis(500));
        }
    }
}

/// An unauthenticated hint. Verify the fingerprint independently before pairing.
#[derive(Debug, PartialEq, Eq)]
pub struct Hub {
    pub hub_id: String,
    pub version: String,
    pub fingerprint: String,
    pub addresses: Vec<SocketAddr>,
}

fn valid_txt(id: &str, version: &str, fingerprint: &str) -> bool {
    [id, version].iter().all(|s| {
        (1..=63).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b))
    }) && fingerprint.len() == 64
        && fingerprint
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn service(
    addr: SocketAddr,
    hub_id: &str,
    version: &str,
    fingerprint: &str,
) -> Result<(ServiceInfo, IfKind), Error> {
    if addr.port() == 0 || !valid_txt(hub_id, version, fingerprint) {
        return Err(Error::InvalidService);
    }
    let properties = [
        ("hub_id", hub_id),
        ("version", version),
        ("fingerprint", fingerprint),
    ];
    let ip = addr.ip();
    let mut info = ServiceInfo::new(
        SERVICE,
        hub_id,
        "spil.local.",
        if ip.is_unspecified() {
            &[][..]
        } else {
            std::slice::from_ref(&ip)
        },
        addr.port(),
        &properties[..],
    )?;
    let interface = if ip.is_unspecified() {
        info = info.enable_addr_auto();
        if ip.is_ipv4() {
            IfKind::IPv4
        } else {
            IfKind::IPv6
        }
    } else {
        IfKind::Addr(ip)
    };
    info.set_interfaces(vec![interface.clone()]);
    Ok((info, interface))
}

/// Advertise on the bound interface, or the bound IP family for wildcard listeners.
pub fn advertise(
    addr: SocketAddr,
    hub_id: &str,
    version: &str,
    fingerprint: &str,
) -> Result<Advertisement, Error> {
    let (info, interface) = service(addr, hub_id, version, fingerprint)?;
    let daemon = Daemon(ServiceDaemon::new()?);
    daemon.0.disable_interface(IfKind::All)?;
    daemon.0.enable_interface(interface)?;
    let fullname = info.get_fullname().to_owned();
    daemon.0.register(info)?;
    Ok(Advertisement { daemon, fullname })
}

fn resolve(info: &ResolvedService) -> Option<Hub> {
    let hub_id = info.get_property_val_str("hub_id")?;
    let version = info.get_property_val_str("version")?;
    let fingerprint = info.get_property_val_str("fingerprint")?;
    if info.get_port() == 0 || !valid_txt(hub_id, version, fingerprint) {
        return None;
    }
    let mut addresses = Vec::new();
    for scoped in info.get_addresses() {
        let ip = scoped.to_ip_addr();
        if ip.is_multicast() || ip.is_unspecified() {
            continue;
        }
        let mut addr = SocketAddr::new(ip, info.get_port());
        if let (ScopedIp::V6(v6), SocketAddr::V6(socket)) = (scoped, &mut addr)
            && v6.addr().is_unicast_link_local()
        {
            socket.set_scope_id(v6.scope_id().index);
        }
        addresses.push(addr);
    }
    addresses.sort_unstable();
    addresses.dedup();
    (!addresses.is_empty()).then(|| Hub {
        hub_id: hub_id.into(),
        version: version.into(),
        fingerprint: fingerprint.into(),
        addresses,
    })
}

/// Block for at most `duration` waiting for DNS-SD responses.
pub fn browse(duration: Duration) -> Result<Vec<Hub>, Error> {
    let daemon = Daemon(ServiceDaemon::new()?);
    let events = daemon.0.browse(SERVICE)?;
    let start = Instant::now();
    let mut hubs = BTreeMap::new();
    while let Some(remaining) = duration.checked_sub(start.elapsed()) {
        match events.recv_timeout(remaining) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let name = info.get_fullname();
                hubs.remove(name);
                if let Some(hub) = resolve(&info) {
                    hubs.insert(name.to_owned(), hub);
                }
            }
            Ok(ServiceEvent::ServiceRemoved(_, name)) => {
                hubs.remove(&name);
            }
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => {
                return Err(mdns_sd::Error::DaemonShutdown.into());
            }
        }
    }
    Ok(hubs.into_values().collect())
}

#[cfg(test)]
mod tests;
