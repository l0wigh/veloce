//! The only requests to an address a browser gave: it is not trusted.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use futures::future::{BoxFuture, FutureExt};
use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

const TIMEOUT: Duration = Duration::from_secs(10);
/// Longest subscription address accepted.
const MAX_ENDPOINT: usize = 2048;

/// A request to a push service.
pub struct Push {
    pub endpoint: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

/// Sends a push: the status of the answer, `None` without one.
pub trait Transport: Send + Sync {
    fn post(&self, push: Push) -> BoxFuture<'static, Option<u16>>;
}

/// Only addresses of the public Internet.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(mapped) => public_v4(mapped),
            None => public_v6(ip),
        },
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        // Multicast, reserved and broadcast.
        || a >= 224
        // Shared by carriers, and Tailscale.
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (18..20).contains(&b)))
}

/// Global unicast only, without the ranges that lead elsewhere.
fn public_v6(ip: Ipv6Addr) -> bool {
    let [a, b, ..] = ip.segments();
    (a & 0xe000) == 0x2000
        // Protocol assignments (Teredo among them), documentation, 6to4.
        && !(a == 0x2001 && (b < 0x0200 || b == 0x0db8))
        && a != 0x2002
        && !(a == 0x3fff && b < 0x1000)
}

/// The address as it will be contacted, if it may be. Names are checked when
/// they are resolved, see [`Public`]; numbers are checked here.
pub fn endpoint(text: &str) -> Option<Url> {
    if text.len() > MAX_ENDPOINT {
        return None;
    }
    let url = Url::parse(text).ok()?;
    let plain = url.scheme() == "https" && url.username().is_empty() && url.password().is_none();
    let host = url.host_str()?;
    let number = host.trim_start_matches('[').trim_end_matches(']');
    let refused = number.parse::<IpAddr>().is_ok_and(|ip| !public(ip));
    (plain && !refused).then_some(url)
}

/// The resolver of the connection itself: what it gives is what is contacted,
/// so a name cannot change between the check and the use.
struct Public;

impl Resolve for Public {
    fn resolve(&self, name: Name) -> Resolving {
        async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let found: Vec<SocketAddr> = found.filter(|a| public(a.ip())).collect();
            if found.is_empty() {
                return Err("no public address".into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        }
        .boxed()
    }
}

pub struct Internet(reqwest::Client);

impl Internet {
    pub fn new() -> reqwest::Result<Self> {
        reqwest::Client::builder()
            .user_agent(concat!("veloce/", env!("CARGO_PKG_VERSION")))
            // A proxy would resolve the names itself.
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .timeout(TIMEOUT)
            .dns_resolver(Arc::new(Public))
            .build()
            .map(Self)
    }
}

impl Transport for Internet {
    fn post(&self, push: Push) -> BoxFuture<'static, Option<u16>> {
        let client = self.0.clone();
        async move {
            let mut request = client.post(endpoint(&push.endpoint)?);
            for (name, value) in push.headers {
                request = request.header(name, value);
            }
            // The answer's body is never read. Errors quote the address, which
            // is a secret: they are dropped.
            let response = request.body(push.body).send().await.ok()?;
            Some(response.status().as_u16())
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_addresses_that_are_not_public_https() {
        for refused in [
            "http://push.example.org/a",
            "ftp://push.example.org/a",
            "https://user:pw@push.example.org/a",
            "https://127.0.0.1/a",
            "https://127.1/a",
            "https://2130706433/a",
            "https://0x7f.0.0.1/a",
            "https://0.0.0.0/a",
            "https://10.1.2.3/a",
            "https://172.16.0.1/a",
            "https://192.168.1.1:8443/a",
            "https://169.254.169.254/latest",
            "https://100.100.0.1/a",
            "https://224.0.0.1/a",
            "https://255.255.255.255/a",
            "https://[::1]/a",
            "https://[::]/a",
            "https://[fe80::1]/a",
            "https://[fd00::1]/a",
            "https://[::ffff:127.0.0.1]/a",
            "https://[::ffff:10.0.0.1]/a",
            "https://[64:ff9b::a00:1]/a",
            "https://[2002:a00:1::]/a",
            "https://[2001:db8::1]/a",
            "not an address",
        ] {
            assert!(endpoint(refused).is_none(), "{refused}");
        }
        let long = format!("https://push.example.org/{}", "a".repeat(MAX_ENDPOINT));
        assert!(endpoint(&long).is_none());
        for accepted in [
            "https://fcm.googleapis.com/fcm/send/abc",
            "https://web.push.apple.com/abc",
            "https://93.184.216.34/a",
            "https://[2606:4700::1111]/a",
            "https://[::ffff:93.184.216.34]/a",
        ] {
            assert!(endpoint(accepted).is_some(), "{accepted}");
        }
    }

    #[tokio::test]
    async fn a_name_that_leads_to_this_machine_gives_no_address() {
        let resolved = Public.resolve("localhost".parse().unwrap()).await;
        assert!(resolved.is_err());
    }
}
