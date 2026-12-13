//! LAN IPv4 discovery with std only.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use crate::RemoteError;

/// A private, routable-on-LAN address: `10/8`, `172.16/12` or `192.168/16`.
pub fn is_lan(ip: Ipv4Addr) -> bool {
    ip.is_private() && !ip.is_loopback() && !ip.is_link_local()
}

/// The private IPv4 of the interface that routes to the outside world. Connecting a UDP
/// socket to a TEST-NET-1 address sends no packet; the OS only picks the route.
pub fn primary_lan_ipv4() -> Result<Ipv4Addr, RemoteError> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket
        .connect((Ipv4Addr::new(192, 0, 2, 1), 80))
        .map_err(|_| RemoteError::NoLan)?;
    match socket.local_addr()?.ip() {
        IpAddr::V4(ip) if is_lan(ip) => Ok(ip),
        _ => Err(RemoteError::NoLan),
    }
}

/// Private IPv4 addresses to advertise, primary first (`1..=3`). Std cannot enumerate
/// interfaces, so this is the primary address alone.
pub fn local_lan_ipv4s() -> Result<Vec<Ipv4Addr>, RemoteError> {
    Ok(vec![primary_lan_ipv4()?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_lan_addresses() {
        assert!(is_lan(Ipv4Addr::new(192, 168, 1, 2)));
        assert!(is_lan(Ipv4Addr::new(10, 1, 2, 3)));
        assert!(is_lan(Ipv4Addr::new(172, 16, 0, 1)));
        assert!(!is_lan(Ipv4Addr::new(172, 32, 0, 1)));
        assert!(!is_lan(Ipv4Addr::LOCALHOST));
        assert!(!is_lan(Ipv4Addr::new(169, 254, 1, 1)));
        assert!(!is_lan(Ipv4Addr::new(8, 8, 8, 8)));
    }

    #[test]
    fn primary_is_lan_or_clean_error() {
        match primary_lan_ipv4() {
            Ok(ip) => assert!(is_lan(ip)),
            Err(e) => assert!(matches!(e, RemoteError::NoLan | RemoteError::Io(_))),
        }
    }
}
