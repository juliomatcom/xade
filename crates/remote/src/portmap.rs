//! Asks the home router to forward the relay's UDP port (UPnP IGD first, then NAT-PMP), so a
//! phone whose mobile address or port changed can still reach the computer. Everything here is
//! best effort: a router without either protocol (or with them off) just yields `None`.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::task::JoinHandle;
use tokio::time::timeout;

/// How long the router keeps a mapping; renewed at half of it.
const LEASE: Duration = Duration::from_secs(3600);
/// How long discovery may take in all (it runs beside the STUN query).
const DISCOVER_WAIT: Duration = Duration::from_secs(2);
const HTTP_WAIT: Duration = Duration::from_secs(3);
/// Largest router reply read (descriptions are a few KiB).
const HTTP_MAX: usize = 64 * 1024;
const NATPMP_PORT: u16 = 5351;
const DESCRIPTION: &str = "Xade Remote Relay";

/// A router-side forward of `external` to this computer's UDP port. Renewed while alive;
/// dropping it stops the renewal and asks the router to remove the mapping.
pub struct Lease {
    proto: Proto,
    external: SocketAddrV4,
    renew: JoinHandle<()>,
}

#[derive(Clone, Debug, PartialEq)]
enum Proto {
    Upnp(Upnp),
    NatPmp {
        gateway: SocketAddrV4,
        internal_port: u16,
        /// The port the router granted (may differ from the one asked for).
        external_port: u16,
        /// The lifetime the router granted, clamped to `MIN_LEASE..=LEASE`.
        lease_secs: u32,
    },
}

/// Shortest lease renewed: a router granting less is renewed this often anyway.
const MIN_LEASE: u32 = 60;
/// How long a new mapping waits for an old one's removal to land first.
const REMOVAL_WAIT: Duration = Duration::from_millis(500);

/// Removals spawned by dropped leases. A new mapping waits for them, so a late
/// `DeletePortMapping` of a port just mapped again (Regenerate, Stop then Start with a fixed
/// port) cannot wipe the new forward.
static REMOVALS: std::sync::Mutex<Vec<JoinHandle<()>>> = std::sync::Mutex::new(Vec::new());

/// A router's WAN connection service, as its UPnP description names it.
#[derive(Clone, Debug, PartialEq)]
struct Upnp {
    control: SocketAddrV4,
    path: String,
    service: String,
    internal: SocketAddrV4,
    external_port: u16,
    lease_secs: u32,
}

impl Lease {
    /// The public address the router forwards to this computer.
    pub fn external(&self) -> SocketAddrV4 {
        self.external
    }

    /// `"UPnP"` or `"NAT-PMP"`, for logs.
    pub fn protocol(&self) -> &'static str {
        match self.proto {
            Proto::Upnp(_) => "UPnP",
            Proto::NatPmp { .. } => "NAT-PMP",
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.renew.abort();
        let proto = self.proto.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            let task = rt.spawn(async move { remove(&proto).await });
            let mut pending = REMOVALS.lock().unwrap_or_else(|e| e.into_inner());
            pending.retain(|t| !t.is_finished());
            pending.push(task);
        }
    }
}

/// Waits (briefly) for removals of dropped leases to reach the router.
async fn await_removals() {
    let pending = std::mem::take(&mut *REMOVALS.lock().unwrap_or_else(|e| e.into_inner()));
    for task in pending {
        let _ = timeout(REMOVAL_WAIT, task).await;
    }
}

/// Maps UDP `port` on the router to `lan_ip:port`, trying UPnP then NAT-PMP. `None` when the
/// router answers neither, refuses, or is itself behind another NAT (its "public" address is
/// private, so a forward would not reach this computer from the internet).
pub async fn map_udp(lan_ip: Ipv4Addr, port: u16) -> Option<Lease> {
    await_removals().await;
    let internal = SocketAddrV4::new(lan_ip, port);
    let found = timeout(DISCOVER_WAIT, ssdp_discover(lan_ip))
        .await
        .ok()
        .flatten();
    let router = found.as_ref().map(|(ip, _)| *ip);
    if let Some((_, location)) = found {
        if let Some(lease) = upnp_map_at(&location, internal).await {
            return Some(lease);
        }
    }
    // NAT-PMP answers on the default gateway; the UPnP responder is it when there was one,
    // else the usual `.1` of the LAN.
    let gateway = router.unwrap_or_else(|| {
        let o = lan_ip.octets();
        Ipv4Addr::new(o[0], o[1], o[2], 1)
    });
    natpmp_map_at(SocketAddrV4::new(gateway, NATPMP_PORT), port).await
}

/// Whether `ip` is usable from the internet (not private, shared CGNAT, loopback or link-local).
fn is_public(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    let cgnat = o[0] == 100 && (64..128).contains(&o[1]);
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || cgnat)
}

// ---------------------------------------------------------------------------------------------
// UPnP IGD

const SSDP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
const SEARCH_TARGETS: [&str; 3] = [
    "urn:schemas-upnp-org:device:InternetGatewayDevice:1",
    "urn:schemas-upnp-org:device:InternetGatewayDevice:2",
    "urn:schemas-upnp-org:service:WANIPConnection:1",
];

/// The first gateway answering an SSDP search: its address and description URL.
async fn ssdp_discover(lan_ip: Ipv4Addr) -> Option<(Ipv4Addr, String)> {
    let socket = UdpSocket::bind((lan_ip, 0)).await.ok()?;
    // UPnP Device Architecture 1.1 §1.3.2: searches go no further than a couple of hops.
    let _ = socket.set_multicast_ttl_v4(2);
    for st in SEARCH_TARGETS {
        let msg = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {st}\r\n\r\n"
        );
        let _ = socket.send_to(msg.as_bytes(), SSDP).await;
    }
    let mut buf = [0u8; 2048];
    loop {
        let (n, from) = socket.recv_from(&mut buf).await.ok()?;
        let std::net::SocketAddr::V4(from) = from else {
            continue;
        };
        if let Some(location) = header(&String::from_utf8_lossy(&buf[..n]), "location") {
            return Some((*from.ip(), location));
        }
    }
}

/// The value of `name` (case-insensitive) in an HTTP-style header block.
fn header(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case(name)
            .then(|| v.trim().to_string())
    })
}

/// Maps through the gateway described at `location` (exposed for tests with a fake router).
#[doc(hidden)]
pub async fn upnp_map_at(location: &str, internal: SocketAddrV4) -> Option<Lease> {
    let (host, path) = parse_http_url(location)?;
    let (status, xml) = http(host, &get_request(host, &path)).await?;
    if status != 200 {
        return None;
    }
    let (service, control_url) = find_control(&xml)?;
    let base = tag(&xml, "URLBase").and_then(|b| parse_http_url(&b).map(|(h, _)| h));
    let (control, path) = if control_url.starts_with("http://") {
        parse_http_url(&control_url)?
    } else {
        let path = if control_url.starts_with('/') {
            control_url
        } else {
            format!("/{control_url}")
        };
        (base.unwrap_or(host), path)
    };
    let mut up = Upnp {
        control,
        path,
        service,
        internal,
        external_port: internal.port(),
        lease_secs: LEASE.as_secs() as u32,
    };
    let ext_ip = match soap(&up, "GetExternalIPAddress", &[]).await {
        Ok(body) => tag(&body, "NewExternalIPAddress")?
            .parse::<Ipv4Addr>()
            .ok()?,
        Err(_) => return None,
    };
    if !is_public(ext_ip) {
        tracing::info!(
            "remote: router at {} is behind another NAT ({ext_ip}); no port forward",
            up.control
        );
        return None;
    }
    // The same port outside first; another if it is taken.
    let candidates = [
        internal.port(),
        internal.port().wrapping_add(1),
        internal.port().wrapping_add(7),
    ];
    for ext in candidates.into_iter().filter(|p| *p >= 1024) {
        up.external_port = ext;
        match add_upnp(&up).await {
            Ok(()) => {}
            // OnlyPermanentLeasesSupported: map without expiry; removed on drop.
            Err(Some(725)) => {
                up.lease_secs = 0;
                if add_upnp(&up).await.is_err() {
                    continue;
                }
            }
            Err(_) => continue,
        }
        let renew = spawn_renew(Proto::Upnp(up.clone()));
        return Some(Lease {
            proto: Proto::Upnp(up),
            external: SocketAddrV4::new(ext_ip, ext),
            renew,
        });
    }
    None
}

async fn add_upnp(up: &Upnp) -> Result<(), Option<u16>> {
    soap(
        up,
        "AddPortMapping",
        &[
            ("NewRemoteHost", String::new()),
            ("NewExternalPort", up.external_port.to_string()),
            ("NewProtocol", "UDP".into()),
            ("NewInternalPort", up.internal.port().to_string()),
            ("NewInternalClient", up.internal.ip().to_string()),
            ("NewEnabled", "1".into()),
            ("NewPortMappingDescription", DESCRIPTION.into()),
            ("NewLeaseDuration", up.lease_secs.to_string()),
        ],
    )
    .await
    .map(|_| ())
}

/// `(serviceType, controlURL)` of the WAN connection service in a device description.
fn find_control(xml: &str) -> Option<(String, String)> {
    let mut best = None;
    let mut rest = xml;
    while let Some(start) = rest.find("<service>") {
        let after = &rest[start + "<service>".len()..];
        let end = after.find("</service>")?;
        let block = &after[..end];
        rest = &after[end..];
        let (Some(ty), Some(url)) = (tag(block, "serviceType"), tag(block, "controlURL")) else {
            continue;
        };
        if ty.contains(":WANIPConnection:") {
            return Some((ty, url));
        }
        if ty.contains(":WANPPPConnection:") && best.is_none() {
            best = Some((ty, url));
        }
    }
    best
}

/// The trimmed text of the first `<name>…</name>` (namespace prefixes on the tag are allowed).
fn tag(xml: &str, name: &str) -> Option<String> {
    let mut rest = xml;
    loop {
        let open = rest.find('<')?;
        rest = &rest[open + 1..];
        let close = rest.find('>')?;
        // `<u:Name xmlns:u="…">`: the element name is the first word, any prefix dropped.
        let head = rest[..close].split_whitespace().next().unwrap_or("");
        let bare = head.rsplit(':').next().unwrap_or(head);
        if bare == name {
            let body = &rest[close + 1..];
            let end = body.find("</")?;
            return Some(body[..end].trim().to_string());
        }
        rest = &rest[close + 1..];
    }
}

/// `http://a.b.c.d:port/path` → the address and path. Routers always name themselves by IPv4.
fn parse_http_url(url: &str) -> Option<(SocketAddrV4, String)> {
    let rest = url.trim().strip_prefix("http://")?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match hostport.split_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (hostport, 80),
    };
    Some((SocketAddrV4::new(host.parse().ok()?, port), path))
}

fn get_request(host: SocketAddrV4, path: &str) -> String {
    format!("GET {path} HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n")
}

fn soap_envelope(service: &str, action: &str, args: &[(&str, String)]) -> String {
    let args: String = args
        .iter()
        .map(|(k, v)| format!("<{k}>{v}</{k}>"))
        .collect();
    format!(
        "<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service}\">{args}</u:{action}></s:Body></s:Envelope>\r\n"
    )
}

/// Calls `action`; the response body on success, the UPnP error code (if any) on failure.
async fn soap(up: &Upnp, action: &str, args: &[(&str, String)]) -> Result<String, Option<u16>> {
    let body = soap_envelope(&up.service, action, args);
    let req = format!(
        "POST {} HTTP/1.0\r\nHost: {}\r\nContent-Type: text/xml; charset=\"utf-8\"\r\nSOAPAction: \"{}#{action}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        up.path,
        up.control,
        up.service,
        body.len()
    );
    match http(up.control, &req).await {
        Some((200, body)) => Ok(body),
        Some((_, body)) => Err(tag(&body, "errorCode").and_then(|c| c.parse().ok())),
        None => Err(None),
    }
}

/// One HTTP/1.0 exchange: the status code and body.
async fn http(addr: SocketAddrV4, request: &str) -> Option<(u16, String)> {
    let exchange = async {
        let mut stream = TcpStream::connect(addr).await.ok()?;
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).await.ok()?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
            if raw.len() > HTTP_MAX {
                return None;
            }
            // Some routers keep the socket open despite `Connection: close`: stop once the
            // declared body is in.
            if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&raw[..at]);
                let len = header(&head, "content-length").and_then(|l| l.parse::<usize>().ok());
                if len.is_some_and(|len| raw.len() - (at + 4) >= len) {
                    break;
                }
            }
        }
        Some(raw)
    };
    let raw = timeout(HTTP_WAIT, exchange).await.ok()??;
    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status = head.split_whitespace().nth(1)?.parse().ok()?;
    let chunked =
        header(head, "transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked"));
    let body = if chunked {
        dechunk(body)?
    } else {
        body.to_string()
    };
    Some((status, body))
}

fn dechunk(mut body: &str) -> Option<String> {
    let mut out = String::new();
    loop {
        let (size, rest) = body.split_once("\r\n")?;
        let size = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
        if size == 0 {
            return Some(out);
        }
        out.push_str(rest.get(..size)?);
        body = rest.get(size..)?.strip_prefix("\r\n")?;
    }
}

// ---------------------------------------------------------------------------------------------
// NAT-PMP (RFC 6886)

/// Maps through the NAT-PMP gateway at `gateway` (exposed for tests with a fake router).
#[doc(hidden)]
pub async fn natpmp_map_at(gateway: SocketAddrV4, port: u16) -> Option<Lease> {
    let ext_ip = natpmp_external_ip(gateway).await?;
    if !is_public(ext_ip) {
        tracing::info!("remote: NAT-PMP router is behind another NAT ({ext_ip}); no port forward");
        return None;
    }
    let (ext_port, life) = natpmp_request(gateway, port, port, LEASE.as_secs() as u32).await?;
    let proto = Proto::NatPmp {
        gateway,
        internal_port: port,
        external_port: ext_port,
        lease_secs: life.clamp(MIN_LEASE, LEASE.as_secs() as u32),
    };
    Some(Lease {
        renew: spawn_renew(proto.clone()),
        proto,
        external: SocketAddrV4::new(ext_ip, ext_port),
    })
}

/// Sends `req` and waits for a reply of opcode `op`, retrying as the RFC does (250 ms, doubling).
async fn natpmp_exchange(gateway: SocketAddrV4, req: &[u8], op: u8) -> Option<Vec<u8>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    let mut wait = Duration::from_millis(250);
    for _ in 0..3 {
        socket.send_to(req, gateway).await.ok()?;
        let mut buf = [0u8; 32];
        if let Ok(Ok((n, _))) = timeout(wait, socket.recv_from(&mut buf)).await {
            let r = &buf[..n];
            if r.len() >= 4 && r[0] == 0 && r[1] == op {
                return (u16::from_be_bytes([r[2], r[3]]) == 0).then(|| r.to_vec());
            }
        }
        wait *= 2;
    }
    None
}

async fn natpmp_external_ip(gateway: SocketAddrV4) -> Option<Ipv4Addr> {
    let r = natpmp_exchange(gateway, &[0, 0], 128).await?;
    let ip: [u8; 4] = r.get(8..12)?.try_into().ok()?;
    Some(Ipv4Addr::from(ip))
}

/// A UDP mapping request; the granted external port and lifetime. `lifetime` 0 removes it.
async fn natpmp_request(
    gateway: SocketAddrV4,
    internal: u16,
    external: u16,
    lifetime: u32,
) -> Option<(u16, u32)> {
    let r = natpmp_exchange(
        gateway,
        &natpmp_map_packet(internal, external, lifetime),
        129,
    )
    .await?;
    let ext = u16::from_be_bytes(r.get(10..12)?.try_into().ok()?);
    let life = u32::from_be_bytes(r.get(12..16)?.try_into().ok()?);
    Some((ext, life))
}

fn natpmp_map_packet(internal: u16, external: u16, lifetime: u32) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[1] = 1; // map UDP
    p[4..6].copy_from_slice(&internal.to_be_bytes());
    p[6..8].copy_from_slice(&external.to_be_bytes());
    p[8..12].copy_from_slice(&lifetime.to_be_bytes());
    p
}

// ---------------------------------------------------------------------------------------------
// Renewal and removal

fn spawn_renew(proto: Proto) -> JoinHandle<()> {
    tokio::spawn(async move {
        let every = match &proto {
            Proto::Upnp(up) if up.lease_secs == 0 => return,
            Proto::Upnp(_) => LEASE / 2,
            Proto::NatPmp { lease_secs, .. } => Duration::from_secs(u64::from(*lease_secs) / 2),
        };
        loop {
            tokio::time::sleep(every).await;
            let ok = match &proto {
                Proto::Upnp(up) => add_upnp(up).await.is_ok(),
                Proto::NatPmp {
                    gateway,
                    internal_port,
                    external_port,
                    lease_secs,
                } => natpmp_request(*gateway, *internal_port, *external_port, *lease_secs)
                    .await
                    .is_some(),
            };
            if !ok {
                tracing::warn!("remote: router port forward could not be renewed");
            }
        }
    })
}

async fn remove(proto: &Proto) {
    match proto {
        Proto::Upnp(up) => {
            let _ = soap(
                up,
                "DeletePortMapping",
                &[
                    ("NewRemoteHost", String::new()),
                    ("NewExternalPort", up.external_port.to_string()),
                    ("NewProtocol", "UDP".into()),
                ],
            )
            .await;
        }
        Proto::NatPmp {
            gateway,
            internal_port,
            ..
        } => {
            let _ = natpmp_request(*gateway, *internal_port, 0, 0).await;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const DESC: &str = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
<device><serviceList>
<service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/l3f</controlURL></service>
<service><serviceType>urn:schemas-upnp-org:service:WANPPPConnection:1</serviceType><controlURL>/ppp</controlURL></service>
<service>
  <serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType>
  <controlURL>/ctl/IPConn</controlURL>
</service>
</serviceList></device></root>"#;

    #[test]
    fn finds_the_wan_ip_service_over_ppp() {
        assert_eq!(
            find_control(DESC),
            Some((
                "urn:schemas-upnp-org:service:WANIPConnection:1".into(),
                "/ctl/IPConn".into()
            ))
        );
        let ppp_only = DESC.replace("WANIPConnection", "Other");
        assert_eq!(find_control(&ppp_only).unwrap().1, "/ppp");
    }

    #[test]
    fn reads_tags_with_namespace_prefixes() {
        let soap = "<s:Envelope><s:Body><u:GetExternalIPAddressResponse><NewExternalIPAddress> 81.2.3.4 </NewExternalIPAddress></u:GetExternalIPAddressResponse></s:Body></s:Envelope>";
        assert_eq!(tag(soap, "NewExternalIPAddress").unwrap(), "81.2.3.4");
        let fault =
            "<s:Fault><detail><UPnPError><errorCode>718</errorCode></UPnPError></detail></s:Fault>";
        assert_eq!(tag(fault, "errorCode").unwrap(), "718");
    }

    #[test]
    fn parses_router_urls_and_ssdp_headers() {
        assert_eq!(
            parse_http_url("http://192.168.1.1:5000/rootDesc.xml"),
            Some(("192.168.1.1:5000".parse().unwrap(), "/rootDesc.xml".into()))
        );
        assert_eq!(
            parse_http_url("http://10.0.0.1").unwrap().0,
            "10.0.0.1:80".parse().unwrap()
        );
        assert!(parse_http_url("https://10.0.0.1/").is_none());
        let reply = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=120\r\nLocation: http://192.168.1.1:1900/igd.xml\r\n\r\n";
        assert_eq!(
            header(reply, "LOCATION").unwrap(),
            "http://192.168.1.1:1900/igd.xml"
        );
    }

    #[test]
    fn only_internet_routable_addresses_are_public() {
        for ip in ["81.2.3.4", "178.139.171.4"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "192.168.1.1",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.254",
            "169.254.1.1",
            "0.0.0.0",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn natpmp_map_packet_layout() {
        assert_eq!(
            natpmp_map_packet(0x1234, 0x5678, 3600),
            [0, 1, 0, 0, 0x12, 0x34, 0x56, 0x78, 0, 0, 0x0e, 0x10]
        );
    }

    #[test]
    fn dechunks_bodies() {
        assert_eq!(
            dechunk("4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n").unwrap(),
            "Wikipedia"
        );
    }

    /// A NAT-PMP router on loopback that grants every request and reports a public address.
    async fn fake_natpmp(public: [u8; 4]) -> SocketAddrV4 {
        let sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let std::net::SocketAddr::V4(addr) = sock.local_addr().unwrap() else {
            unreachable!()
        };
        tokio::spawn(async move {
            let mut buf = [0u8; 32];
            while let Ok((n, from)) = sock.recv_from(&mut buf).await {
                let req = &buf[..n];
                let reply: Vec<u8> = match req.get(1) {
                    Some(0) => [&[0, 128, 0, 0, 0, 0, 0, 1][..], &public[..]].concat(),
                    Some(1) => {
                        let mut r = vec![0, 129, 0, 0, 0, 0, 0, 1];
                        r.extend_from_slice(&req[4..6]);
                        // Grants the suggested port, or the internal one for "any".
                        let ext = if req[6..8] == [0, 0] {
                            &req[4..6]
                        } else {
                            &req[6..8]
                        };
                        r.extend_from_slice(ext);
                        r.extend_from_slice(&req[8..12]);
                        r
                    }
                    _ => continue,
                };
                let _ = sock.send_to(&reply, from).await;
            }
        });
        addr
    }

    #[tokio::test]
    async fn natpmp_maps_the_port_on_a_public_router() {
        let gw = fake_natpmp([81, 2, 3, 4]).await;
        let lease = natpmp_map_at(gw, 47832).await.unwrap();
        assert_eq!(lease.external(), "81.2.3.4:47832".parse().unwrap());
        assert_eq!(lease.protocol(), "NAT-PMP");
    }

    #[tokio::test]
    async fn natpmp_keeps_the_granted_port_and_a_floor_on_the_lifetime() {
        let gw = fake_natpmp([81, 2, 3, 4]).await;
        let lease = natpmp_map_at(gw, 47832).await.unwrap();
        let Proto::NatPmp {
            external_port,
            lease_secs,
            ..
        } = lease.proto
        else {
            unreachable!()
        };
        assert_eq!((external_port, lease_secs), (47832, LEASE.as_secs() as u32));
    }

    #[test]
    fn tags_with_attributes_match() {
        let body = r#"<u:GetExternalIPAddressResponse xmlns:u="urn:x"><NewExternalIPAddress xmlns:dt="urn:y" dt:dt="string">81.2.3.4</NewExternalIPAddress></u:GetExternalIPAddressResponse>"#;
        assert_eq!(tag(body, "NewExternalIPAddress").unwrap(), "81.2.3.4");
    }

    #[tokio::test]
    async fn http_stops_at_content_length_when_the_router_keeps_the_socket_open() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let std::net::SocketAddr::V4(addr) = listener.local_addr().unwrap() else {
            unreachable!()
        };
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf).await;
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello")
                .await
                .unwrap();
            // Never closes.
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let started = std::time::Instant::now();
        let (status, body) = http(addr, "GET / HTTP/1.0\r\n\r\n").await.unwrap();
        assert_eq!((status, body.as_str()), (200, "hello"));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn natpmp_behind_another_nat_maps_nothing() {
        let gw = fake_natpmp([100, 70, 1, 2]).await;
        assert!(natpmp_map_at(gw, 47832).await.is_none());
    }

    #[tokio::test]
    async fn silent_natpmp_gateway_yields_none() {
        let dead = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let std::net::SocketAddr::V4(addr) = dead.local_addr().unwrap() else {
            unreachable!()
        };
        assert!(natpmp_map_at(addr, 47832).await.is_none());
    }

    /// A UPnP router on loopback: serves `DESC`, reports `public`, and records the SOAP calls.
    async fn fake_upnp(
        public: &'static str,
        refuse_leases: bool,
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut req = Vec::new();
                    let mut buf = [0u8; 4096];
                    // Read headers, then the declared body.
                    loop {
                        let n = s.read(&mut buf).await.unwrap();
                        req.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&req).to_string();
                        if let Some((head, body)) = text.split_once("\r\n\r\n") {
                            let len: usize = header(head, "content-length")
                                .and_then(|l| l.parse().ok())
                                .unwrap_or(0);
                            if body.len() >= len {
                                break;
                            }
                        }
                        if n == 0 {
                            break;
                        }
                    }
                    let text = String::from_utf8_lossy(&req).to_string();
                    let (status, body) = if text.starts_with("GET") {
                        (200, DESC.to_string())
                    } else if text.contains("GetExternalIPAddress") {
                        (
                            200,
                            format!("<NewExternalIPAddress>{public}</NewExternalIPAddress>"),
                        )
                    } else if text.contains("AddPortMapping")
                        && refuse_leases
                        && !text.contains("<NewLeaseDuration>0<")
                    {
                        (500, "<errorCode>725</errorCode>".to_string())
                    } else {
                        (200, String::new())
                    };
                    let _ = tx.send(text);
                    let resp = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://127.0.0.1:{port}/rootDesc.xml"), rx)
    }

    #[tokio::test]
    async fn upnp_maps_the_same_port_and_removes_it_on_drop() {
        let (location, mut calls) = fake_upnp("81.2.3.4", false).await;
        let internal: SocketAddrV4 = "192.168.1.20:47832".parse().unwrap();
        let lease = upnp_map_at(&location, internal).await.unwrap();
        assert_eq!(lease.external(), "81.2.3.4:47832".parse().unwrap());
        assert_eq!(lease.protocol(), "UPnP");
        let mut seen = Vec::new();
        while let Ok(c) = calls.try_recv() {
            seen.push(c);
        }
        let add = seen.iter().find(|c| c.contains("AddPortMapping")).unwrap();
        assert!(add.starts_with("POST /ctl/IPConn "));
        assert!(add.contains("<NewInternalClient>192.168.1.20</NewInternalClient>"));
        assert!(add.contains("<NewExternalPort>47832</NewExternalPort>"));
        assert!(add.contains("<NewProtocol>UDP</NewProtocol>"));
        drop(lease);
        let removed = timeout(Duration::from_secs(2), async {
            loop {
                if calls.recv().await.unwrap().contains("DeletePortMapping") {
                    break;
                }
            }
        })
        .await;
        assert!(
            removed.is_ok(),
            "the mapping is removed when the lease ends"
        );
    }

    #[tokio::test]
    async fn a_new_mapping_waits_for_the_old_removal() {
        let (location, mut calls) = fake_upnp("81.2.3.4", false).await;
        let internal: SocketAddrV4 = "192.168.1.20:47832".parse().unwrap();
        drop(upnp_map_at(&location, internal).await.unwrap());
        await_removals().await;
        let mut seen = Vec::new();
        while let Ok(c) = calls.try_recv() {
            seen.push(c);
        }
        assert!(
            seen.iter().any(|c| c.contains("DeletePortMapping")),
            "the old forward is gone before a new one is asked for"
        );
    }

    #[tokio::test]
    async fn upnp_retries_with_a_permanent_lease_when_timed_ones_are_refused() {
        let (location, _calls) = fake_upnp("81.2.3.4", true).await;
        let lease = upnp_map_at(&location, "192.168.1.20:47832".parse().unwrap())
            .await
            .unwrap();
        let Proto::Upnp(up) = &lease.proto else {
            unreachable!()
        };
        assert_eq!(up.lease_secs, 0);
    }

    #[tokio::test]
    async fn upnp_router_behind_cgnat_maps_nothing() {
        let (location, mut calls) = fake_upnp("100.64.3.4", false).await;
        assert!(
            upnp_map_at(&location, "192.168.1.20:47832".parse().unwrap())
                .await
                .is_none()
        );
        while let Ok(c) = calls.try_recv() {
            assert!(
                !c.contains("AddPortMapping"),
                "no forward behind another NAT"
            );
        }
    }
}
