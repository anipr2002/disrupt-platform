//! A network link between the app and a machine that a test cuts and restores, as
//! Wi-Fi drops out and comes back.
//!
//! Killing viam-server closes its connections, which the app notices at once. A radio
//! out of range closes nothing: packets stop arriving, in both directions, and nothing
//! says so. When the link comes back, TCP sends again what was lost, so the
//! connections carry on where they were. The link does the same: while it is cut,
//! nothing passes and nothing is refused or reset; what was sent waits, and is
//! delivered once it is restored.
//!
//! It can also carry only so many bytes a second, shared by every connection through
//! it, as one radio is: what is sent waits its turn in pieces of 16 KB.
//!
//! It listens on loopback, or, for a test of what the app does differently for a
//! machine across a network, on this computer's own address on its network
//! ([`Link::on_the_network`]): the app tells the two apart by the address alone.

#![allow(dead_code, reason = "each test file uses a different part of this")]

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::AbortHandle;

/// A link to a machine, at an address of its own on this computer.
pub struct Link {
    /// Where to connect to reach the machine through the link: `127.0.0.1:<port>`.
    pub address: String,
    up: watch::Sender<bool>,
    tasks: Arc<Mutex<Vec<AbortHandle>>>,
    radio: Radio,
}

/// The bytes a second the link carries, if limited, and when it is next free to send.
#[derive(Clone, Default)]
struct Radio(Arc<tokio::sync::Mutex<Option<(u64, tokio::time::Instant)>>>);

impl Radio {
    /// Waits until `bytes` have had their turn on the link.
    async fn send(&self, bytes: usize) {
        let mut radio = self.0.lock().await;
        let Some((per_second, free_at)) = radio.as_mut() else {
            return;
        };
        let now = tokio::time::Instant::now();
        let start = (*free_at).max(now);
        let took = Duration::from_nanos(
            u64::try_from(bytes)
                .unwrap_or(u64::MAX)
                .saturating_mul(1_000_000_000)
                / (*per_second).max(1),
        );
        *free_at = start + took;
        let done = *free_at;
        drop(radio);
        tokio::time::sleep_until(done).await;
    }
}

/// This computer's address on the network its default route leads to. No packet is
/// sent to find it.
fn network_address() -> std::net::IpAddr {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").expect("a UDP socket");
    // A documentation address: connecting a UDP socket only chooses a route.
    socket
        .connect("192.0.2.1:9")
        .expect("this computer is on a network");
    socket.local_addr().expect("a local address").ip()
}

impl Link {
    /// A link to the machine listening on `port` on this computer, up, reached at a
    /// loopback address.
    pub async fn to(port: u16) -> Self {
        Self::at("127.0.0.1".parse().expect("an address"), port).await
    }

    /// The same, reached at this computer's own address on its network, as a machine
    /// across a network would be.
    pub async fn on_the_network(port: u16) -> Self {
        Self::at(network_address(), port).await
    }

    async fn at(host: std::net::IpAddr, port: u16) -> Self {
        let listener = TcpListener::bind((host, 0))
            .await
            .expect("a free port for the link");
        let address = format!(
            "{host}:{}",
            listener.local_addr().expect("a bound address").port()
        );
        let (up, _) = watch::channel(true);
        let tasks: Arc<Mutex<Vec<AbortHandle>>> = Arc::default();
        let radio = Radio::default();
        let accepting = {
            let up = up.clone();
            let tasks = Arc::clone(&tasks);
            let radio = radio.clone();
            tokio::spawn(async move {
                while let Ok((near, _)) = listener.accept().await {
                    // Connections opened while the link is cut are held, not refused:
                    // nothing passes until it is restored.
                    let Ok(far) = TcpStream::connect(("127.0.0.1", port)).await else {
                        continue;
                    };
                    let _ = near.set_nodelay(true);
                    let _ = far.set_nodelay(true);
                    let (near_read, near_write) = near.into_split();
                    let (far_read, far_write) = far.into_split();
                    let there =
                        tokio::spawn(pump(near_read, far_write, up.subscribe(), radio.clone()));
                    let back =
                        tokio::spawn(pump(far_read, near_write, up.subscribe(), radio.clone()));
                    let mut tasks = tasks.lock().unwrap_or_else(PoisonError::into_inner);
                    tasks.push(there.abort_handle());
                    tasks.push(back.abort_handle());
                }
            })
        };
        tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(accepting.abort_handle());
        Self {
            address,
            up,
            tasks,
            radio,
        }
    }

    /// Carries at most `bytes_per_second` from now on, both ways together.
    pub async fn limit(&self, bytes_per_second: u64) {
        *self.radio.0.lock().await = Some((bytes_per_second, tokio::time::Instant::now()));
    }

    /// Stops everything passing, both ways, without closing anything.
    pub fn cut(&self) {
        self.up.send_replace(false);
    }

    /// Lets everything pass again, starting with what waited while the link was cut.
    pub fn restore(&self) {
        self.up.send_replace(true);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        for task in self
            .tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
        {
            task.abort();
        }
    }
}

/// Carries bytes one way while the link is up. Bytes read just as it is cut are held
/// until it is restored, as TCP would send them again.
async fn pump(
    mut from: OwnedReadHalf,
    mut to: OwnedWriteHalf,
    mut up: watch::Receiver<bool>,
    radio: Radio,
) {
    let mut buffer = vec![0; 16 * 1024];
    loop {
        if up.wait_for(|up| *up).await.is_err() {
            return;
        }
        let read = match from.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        radio.send(read).await;
        if up.wait_for(|up| *up).await.is_err() {
            return;
        }
        if to.write_all(&buffer[..read]).await.is_err() {
            return;
        }
    }
}
