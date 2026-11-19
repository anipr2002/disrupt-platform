//! Listening for draw calls on this computer's loopback, and only there.
//!
//! Viam's client finds a visualizer by connecting to `localhost:<port>` for 250 ms
//! before its first call, and `localhost` may be either 127.0.0.1 or ::1, so both are
//! listened on; never 0.0.0.0, so nothing on the network can draw. Before listening,
//! the port is tried as the client would try it: if something answers there already,
//! Viam's own draw server for one, it is taken, and the app says so rather than take
//! calls meant for it. That matters on macOS, where Viam's server listens on every
//! address and a listener on 127.0.0.1 could still be opened beside it and quietly take
//! its calls.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

use crate::connect::{self, READ_AT_ONCE, Service};
use crate::{DrawError, Drawings, Listening};

/// How long Viam's client waits for a visualizer to answer; the same is waited here to
/// learn whether one already does.
const ANSWER_WITHIN: Duration = Duration::from_millis(250);

/// How long a connection may take to send a request's headers.
const HEADERS_WITHIN: Duration = Duration::from_secs(30);

/// Listens on `port` at 127.0.0.1 and ::1, or on a free port when `port` is 0.
///
/// # Errors
///
/// [`DrawError::Taken`] when something already answers there or holds the port, and
/// [`DrawError::Listen`] for anything else that stops it listening.
pub async fn listen(port: u16) -> Result<Vec<TcpListener>, DrawError> {
    if port != 0 {
        for address in [
            SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
        ] {
            if let Ok(Ok(_)) =
                tokio::time::timeout(ANSWER_WITHIN, TcpStream::connect(address)).await
            {
                return Err(DrawError::Taken { port });
            }
        }
    }
    let failed = |port: u16| {
        move |e: std::io::Error| match e.kind() {
            ErrorKind::AddrInUse => DrawError::Taken { port },
            _ => DrawError::Listen { port, source: e },
        }
    };
    let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(failed(port))?;
    let port = v4.local_addr().map_err(failed(port))?.port();
    let mut listeners = vec![v4];
    match TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await {
        Ok(v6) => listeners.push(v6),
        // A computer with no IPv6 loopback reaches localhost by 127.0.0.1 alone.
        Err(e) if e.kind() == ErrorKind::AddrNotAvailable => {}
        Err(e) => return Err(failed(port)(e)),
    }
    Ok(listeners)
}

/// The port `listeners` took.
pub fn port_of(listeners: &[TcpListener]) -> Option<u16> {
    listeners
        .first()
        .and_then(|l| l.local_addr().ok())
        .map(|a| a.port())
}

/// Takes draw calls on `listeners` into `drawings`, until the listeners fail.
pub async fn serve(drawings: Arc<Drawings>, listeners: Vec<TcpListener>) {
    if let Some(port) = port_of(&listeners) {
        drawings.set_listening(Listening::On { port });
    }
    let service = Service {
        drawings,
        reading: Arc::new(Semaphore::new(READ_AT_ONCE)),
    };
    let mut accepting = tokio::task::JoinSet::new();
    for listener in listeners {
        accepting.spawn(accept(service.clone(), listener));
    }
    while accepting.join_next().await.is_some() {}
}

/// Listens on `port` and takes draw calls into `drawings`; says in `drawings` why not
/// when it cannot. Runs as long as the app does.
pub async fn run(drawings: Arc<Drawings>, port: u16) {
    match listen(port).await {
        Ok(listeners) => serve(drawings, listeners).await,
        Err(error) => {
            tracing::warn!(%error, "programs cannot draw in the Scene");
            drawings.set_listening(Listening::Failed {
                port,
                problem: error.to_string(),
            });
        }
    }
}

async fn accept(service: Service, listener: TcpListener) {
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                // Out of file handles, say: wait rather than spin, then carry on.
                tracing::debug!(%error, "accepting a draw call failed");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let service = service.clone();
        tokio::spawn(async move {
            let served = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADERS_WITHIN)
                .serve_connection(
                    TokioIo::new(stream),
                    service_fn(move |request| connect::respond(service.clone(), request)),
                )
                .await;
            if let Err(error) = served {
                tracing::debug!(%peer, %error, "draw connection ended");
            }
        });
    }
}
