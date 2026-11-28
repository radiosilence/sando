//! The socket an app serves on, from `sdo` or whatever runs it in production.
//!
//! A socket passed by the listenfd protocol (`LISTEN_FDS`, as systemd and
//! systemfd pass it) wins over `SANDO_ADDR`, since the process that passed it
//! has already bound the address. Neither has a default: an app that does not
//! know where to listen stops with the variable's name rather than guessing.

use std::net::SocketAddr;

use tokio::net::TcpListener;

/// The variable naming the address to bind.
pub const ADDR: &str = "SANDO_ADDR";

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ListenerError {
    /// Nothing says where to listen. Set `SANDO_ADDR`, or run the app under `sdo`.
    #[error("{ADDR} is not set, and no socket was passed in LISTEN_FDS")]
    Unset,
    /// `SANDO_ADDR` is not an address such as `127.0.0.1:3000`.
    #[error("{ADDR} is {value:?}, which is not an address such as 127.0.0.1:3000")]
    Malformed { value: String },
    /// The address could not be bound; another process may hold it.
    #[error("binding {addr}")]
    Bind {
        addr: SocketAddr,
        #[source]
        source: std::io::Error,
    },
    /// `LISTEN_FDS` names a socket that cannot be used as a TCP listener.
    #[error("taking the socket passed in LISTEN_FDS")]
    Inherited(#[source] std::io::Error),
}

/// Binds `SANDO_ADDR`, or takes the TCP socket passed in `LISTEN_FDS`.
pub async fn listener() -> Result<TcpListener, ListenerError> {
    let mut fds = listenfd::ListenFd::from_env();
    if let Some(socket) = fds.take_tcp_listener(0).map_err(ListenerError::Inherited)? {
        socket
            .set_nonblocking(true)
            .map_err(ListenerError::Inherited)?;
        return TcpListener::from_std(socket).map_err(ListenerError::Inherited);
    }

    let value = std::env::var(ADDR).map_err(|_| ListenerError::Unset)?;
    let addr: SocketAddr = value
        .parse()
        .map_err(|_| ListenerError::Malformed { value })?;
    TcpListener::bind(addr)
        .await
        .map_err(|source| ListenerError::Bind { addr, source })
}
