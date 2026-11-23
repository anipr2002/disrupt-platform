//! A network link between the app and a machine that a test cuts and restores, as
//! Wi-Fi drops out and comes back.
//!
//! Killing viam-server closes its connections, which the app notices at once. A radio
//! out of range closes nothing: packets stop arriving, in both directions, and nothing
//! says so. When the link comes back, TCP sends again what was lost, so the
//! connections carry on where they were. The link does the same: while it is cut,
//! nothing passes and nothing is refused or reset; what was sent waits, and is
//! delivered once it is restored.

use std::sync::{Arc, Mutex, PoisonError};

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
}

impl Link {
    /// A link to the machine listening on `port` on this computer, up.
    pub async fn to(port: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port for the link");
        let address = format!(
            "127.0.0.1:{}",
            listener.local_addr().expect("a bound address").port()
        );
        let (up, _) = watch::channel(true);
        let tasks: Arc<Mutex<Vec<AbortHandle>>> = Arc::default();
        let accepting = {
            let up = up.clone();
            let tasks = Arc::clone(&tasks);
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
                    let there = tokio::spawn(pump(near_read, far_write, up.subscribe()));
                    let back = tokio::spawn(pump(far_read, near_write, up.subscribe()));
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
        Self { address, up, tasks }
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
async fn pump(mut from: OwnedReadHalf, mut to: OwnedWriteHalf, mut up: watch::Receiver<bool>) {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        if up.wait_for(|up| *up).await.is_err() {
            return;
        }
        let read = match from.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        if up.wait_for(|up| *up).await.is_err() {
            return;
        }
        if to.write_all(&buffer[..read]).await.is_err() {
            return;
        }
    }
}
