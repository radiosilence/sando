//! Where `sdo dev` and `sdo serve` listen: the flags over `Sando.toml` over
//! the default, and what happens when something else is already there.

use std::io::{self, ErrorKind, IsTerminal as _};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context as _, bail};

use crate::app::probe_addr;

/// Where they listen when neither a flag nor `Sando.toml` says.
const DEFAULT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 3000);

/// How long whatever may hold an address has to accept a connection. The
/// address is one of this machine's, which answers or refuses at once.
const ANSWER_TIMEOUT: Duration = Duration::from_millis(250);

#[derive(Debug, clap::Args)]
pub struct Listen {
    /// The address to listen on, over the one in Sando.toml (default
    /// 127.0.0.1:3000), which gives the host or the port when ADDR leaves it
    /// out: localhost:8080, 0.0.0.0 or :8080.
    #[arg(long, value_name = "ADDR")]
    addr: Option<Address>,
    /// The port to listen on, over the address's.
    #[arg(short, long)]
    port: Option<u16>,
}

impl Listen {
    /// Listens on the address the flags give over `configured`. When it is
    /// taken, a person at a terminal is asked whether the next free port will
    /// do, and `None` is their no. Anywhere else it is an error, which names
    /// that port.
    pub fn bind(self, configured: Option<SocketAddr>) -> anyhow::Result<Option<TcpListener>> {
        let addr = self.over(configured.unwrap_or(DEFAULT));
        match claim(addr) {
            Ok(listener) => return Ok(Some(listener)),
            Err(error) if error.kind() == ErrorKind::AddrInUse => {}
            Err(error) => return Err(error).with_context(|| format!("binding {addr}")),
        }
        // Held while the question is open, so the answer is still true.
        let Some((port, listener)) = next_free(addr) else {
            bail!("{addr} is already in use");
        };
        if !(io::stdin().is_terminal() && io::stderr().is_terminal()) {
            bail!("{addr} is already in use; `--port {port}` is free");
        }
        let answer = cliclack::confirm(format!(
            "{addr} is already in use. Listen on port {port} instead?"
        ))
        .initial_value(true)
        .interact();
        match answer {
            Ok(yes) => Ok(yes.then_some(listener)),
            // Left with Escape or Ctrl-C, which cliclack has said.
            Err(error) if error.kind() == ErrorKind::Interrupted => Ok(None),
            Err(error) => Err(error).context("asking for another port"),
        }
    }

    fn over(self, base: SocketAddr) -> SocketAddr {
        let mut addr = match self.addr {
            Some(Address::Whole(addr)) => addr,
            Some(Address::Host(ip)) => SocketAddr::new(ip, base.port()),
            Some(Address::Port(port)) => SocketAddr::new(base.ip(), port),
            None => base,
        };
        if let Some(port) = self.port {
            addr.set_port(port);
        }
        addr
    }
}

/// An address as a person types it, either half of which may be left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Address {
    Whole(SocketAddr),
    Host(IpAddr),
    Port(u16),
}

impl FromStr for Address {
    type Err = &'static str;

    fn from_str(given: &str) -> Result<Self, Self::Err> {
        // As copied from a browser, or from what `sdo` prints.
        let text = given.strip_prefix("http://").unwrap_or(given);
        let text = text.strip_suffix('/').unwrap_or(text);
        // The one name taken, and not looked up: it may be `::1` as well, and
        // one listener has one address.
        let text = match text.strip_prefix("localhost") {
            Some(port) if port.is_empty() || port.starts_with(':') => {
                format!("{}{port}", Ipv4Addr::LOCALHOST)
            }
            _ => text.to_owned(),
        };
        let port = text.strip_prefix(':').unwrap_or(&text);
        text.parse()
            .map(Self::Whole)
            .or_else(|_| text.parse().map(Self::Host))
            .or_else(|_| port.parse().map(Self::Port))
            .map_err(|_| "expected an address such as 127.0.0.1:3000, localhost:3000 or :3000")
    }
}

/// Binds `addr`, unless something answers there. Binding alone does not say
/// so on macOS, where `127.0.0.1:3000` can be bound while another process
/// listens on `0.0.0.0:3000` or `[::]:3000`, and the other way round.
pub fn claim(addr: SocketAddr) -> io::Result<TcpListener> {
    // Only this machine's addresses can be bound, and only they are asked:
    // what answers on another's says nothing about the port here.
    let mut any = addr;
    any.set_port(0);
    TcpListener::bind(any)?;
    if addr.port() != 0 && TcpStream::connect_timeout(&probe_addr(addr), ANSWER_TIMEOUT).is_ok() {
        return Err(ErrorKind::AddrInUse.into());
    }
    TcpListener::bind(addr)
}

/// The first port above `addr`'s that is free on the same host, and the
/// listener that has it.
fn next_free(addr: SocketAddr) -> Option<(u16, TcpListener)> {
    (addr.port()..=u16::MAX).skip(1).find_map(|port| {
        let listener = claim(SocketAddr::new(addr.ip(), port)).ok()?;
        Some((port, listener))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over(addr: Option<&str>, port: Option<u16>, base: &str) -> String {
        Listen {
            addr: addr.map(|addr| addr.parse().unwrap_or_else(|e| panic!("{addr}: {e}"))),
            port,
        }
        .over(base.parse().expect("an address"))
        .to_string()
    }

    #[test]
    fn an_address_is_taken_as_people_type_it() {
        for given in [
            "127.0.0.1:3003",
            "localhost:3003",
            "http://127.0.0.1:3003",
            "http://localhost:3003/",
            ":3003",
            "3003",
        ] {
            assert_eq!(
                over(Some(given), None, "127.0.0.1:3000"),
                "127.0.0.1:3003",
                "{given}"
            );
        }
        assert_eq!(over(Some("[::1]:80"), None, "127.0.0.1:3000"), "[::1]:80");
    }

    #[test]
    fn what_an_address_leaves_out_is_the_configured_one() {
        assert_eq!(over(Some(":80"), None, "0.0.0.0:3000"), "0.0.0.0:80");
        assert_eq!(over(Some("0.0.0.0"), None, "127.0.0.1:80"), "0.0.0.0:80");
        assert_eq!(over(Some("localhost"), None, "[::]:80"), "127.0.0.1:80");
        assert_eq!(over(Some("::"), None, "127.0.0.1:80"), "[::]:80");
        assert_eq!(over(None, None, "0.0.0.0:80"), "0.0.0.0:80");
    }

    #[test]
    fn a_port_is_over_the_address_it_is_given_with() {
        assert_eq!(over(None, Some(80), "0.0.0.0:3000"), "0.0.0.0:80");
        assert_eq!(over(Some("::1"), Some(80), "0.0.0.0:3000"), "[::1]:80");
        assert_eq!(over(Some(":90"), Some(80), "0.0.0.0:3000"), "0.0.0.0:80");
    }

    #[test]
    fn what_is_not_an_address_is_refused() {
        for given in [
            "",
            ":",
            "http://",
            "localhost3000",
            "example.com:3000",
            "https://localhost:3000",
            ":65536",
        ] {
            assert!(given.parse::<Address>().is_err(), "{given:?}");
        }
    }

    #[test]
    fn an_address_that_overlaps_one_in_use_is_in_use() {
        for (held, wanted) in [
            (Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST),
            (Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED),
        ] {
            let other = TcpListener::bind((held, 0)).expect("binding a port");
            let port = other.local_addr().expect("the bound address").port();
            let wanted = SocketAddr::new(wanted.into(), port);
            let error = claim(wanted).expect_err("another listener has the port");
            assert_eq!(error.kind(), ErrorKind::AddrInUse, "{held} is held");
        }
    }

    #[test]
    fn the_next_free_port_is_above_it_on_the_same_host() {
        let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("binding a port");
        let addr = other.local_addr().expect("the bound address");
        // The kernel may have given out the last port there is.
        let Some((port, listener)) = next_free(addr) else {
            return;
        };
        assert!(port > addr.port(), "{port} is above {addr}");
        assert_eq!(
            listener.local_addr().expect("the bound address"),
            SocketAddr::new(addr.ip(), port)
        );
    }
}
