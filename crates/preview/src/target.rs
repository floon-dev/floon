//! Where an allowed origin is reached: on this computer only. A name that
//! leads elsewhere is refused, whatever the project allows, so that a
//! device never reaches the network floon's computer is in.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use model::Origin;
use tokio::net::TcpStream;

/// How long a server on this computer may take to accept a connection.
const CONNECT_WITHIN: Duration = Duration::from_secs(5);

/// Why an origin cannot be reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreachable {
    /// Its name leads to no address of this computer.
    NotLocal,
    /// Nothing answers there.
    NotRunning,
}

/// The addresses of this computer that `origin` names, in the order to try.
pub(crate) async fn addresses(origin: &Origin) -> Result<Vec<SocketAddr>, Unreachable> {
    let (host, port) = (origin.host(), origin.port());
    if let Ok(ip) = host.parse::<IpAddr>() {
        return if is_local(ip) {
            Ok(vec![SocketAddr::new(ip, port)])
        } else {
            Err(Unreachable::NotLocal)
        };
    }
    // `localhost` and its subdomains are this computer (RFC 6761), whatever
    // the resolver says; a dev server may listen on either family.
    if host == "localhost" || host.ends_with(".localhost") {
        return Ok(vec![
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port),
            SocketAddr::new(Ipv6Addr::LOCALHOST.into(), port),
        ]);
    }
    // Others, such as `shop.test` of Valet or Herd, as the system resolves
    // them: only addresses of this computer count.
    let found = tokio::net::lookup_host((host, port)).await.map_err(|_| Unreachable::NotLocal)?;
    let local: Vec<_> = found.filter(|address| is_local(address.ip())).collect();
    if local.is_empty() { Err(Unreachable::NotLocal) } else { Ok(local) }
}

/// Connects to the first of `addresses` that answers.
pub(crate) async fn connect(addresses: &[SocketAddr]) -> Result<TcpStream, Unreachable> {
    for address in addresses {
        match tokio::time::timeout(CONNECT_WITHIN, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Ok(Err(err)) => tracing::debug!(%address, %err, "preview server not reached"),
            Err(_) => tracing::debug!(%address, "preview server did not answer"),
        }
    }
    Err(Unreachable::NotRunning)
}

/// Whether `ip` is this computer's: a loopback address.
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback(),
        IpAddr::V6(ip) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn resolved(origin: &str) -> Result<Vec<SocketAddr>, Unreachable> {
        addresses(&origin.parse().unwrap()).await
    }

    #[tokio::test]
    async fn only_this_computer_is_reached() {
        let shop = resolved("shop.localhost:8000").await.unwrap();
        assert!(shop.iter().all(|address| address.ip().is_loopback() && address.port() == 8000));
        assert!(resolved("http://[::1]:5173").await.is_ok());
        assert!(resolved("http://[::ffff:127.0.0.1]:5173").await.is_ok());
        assert_eq!(resolved("192.168.1.1").await, Err(Unreachable::NotLocal));
        assert_eq!(resolved("169.254.169.254").await, Err(Unreachable::NotLocal));
        assert_eq!(resolved("10.0.0.2:8080").await, Err(Unreachable::NotLocal));
    }

    #[tokio::test]
    async fn a_server_that_is_not_running_is_told() {
        // A port just freed: nothing listens there.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        assert_eq!(connect(&[address]).await.err(), Some(Unreachable::NotRunning));
    }
}
