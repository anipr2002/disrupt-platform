//! Every picture the machine connection keeps, written into the recordings.
//!
//! Each camera of the machine connected is taken on its own while something wants it,
//! and always on a machine on this computer (see `disrupt_machine::Connector::
//! next_picture` and `on_screen` in `lib.rs`), and so is every picture an agent asks
//! for. This hands each one to the recorder as it is kept, with what a
//! vision service found in it when one took it, so a recording holds what every camera
//! saw at the rate it was kept. It lives here because the data link is what holds both
//! the machine connection and the recordings.

use std::sync::Arc;

use disrupt_machine::Connector;
use disrupt_recorder::Recordings;

/// Hands every picture `connector` keeps from now on to `recordings`, until the
/// connector is gone.
pub(crate) async fn record_pictures(connector: Arc<Connector>, recordings: Arc<Recordings>) {
    let mut events = connector.picture_events();
    let mut after = connector.last_picture();
    loop {
        for taken in connector.pictures_after(after) {
            after = taken.seq;
            match &taken.seen {
                Some(seen) => {
                    for image in &taken.images {
                        recordings.seen_picture(&taken.camera, taken.t_ns, image, seen);
                    }
                }
                None => {
                    for image in &taken.images {
                        recordings.picture(&taken.camera, taken.t_ns, image);
                    }
                }
            }
        }
        if events.changed().await.is_err() {
            return;
        }
    }
}
