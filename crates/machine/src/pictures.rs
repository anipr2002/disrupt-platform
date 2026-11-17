//! The pictures the machine's cameras took recently, kept in memory.
//!
//! A picture is taken only when something asks for one: the operator watching a camera
//! on Control or beside the plots, or an agent looking. Each is kept here as it
//! arrives, so a paused timeline can show what a camera saw a few seconds ago without
//! waiting for the recording being written to be finished. The oldest go first once
//! the pictures take more than a set amount of memory, and a new machine starts with
//! none.

use std::collections::VecDeque;

use crate::client::Image;

/// How much memory the pictures kept may take: about a minute of a 640 × 480 camera
/// shown at thirty pictures a second.
pub const PICTURE_MEMORY: usize = 64 * 1024 * 1024;

/// A picture kept, as given back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPicture {
    /// When it was taken, in nanoseconds since 1970 by this computer's clock.
    pub t_ns: i64,
    /// The picture.
    pub image: Image,
    /// Every sensor the camera answered with when it took it, `image`'s among them.
    pub sources: Vec<String>,
}

/// One answer from a camera: a picture from each sensor asked for.
struct Taken {
    t_ns: i64,
    camera: String,
    images: Vec<Image>,
    bytes: usize,
}

/// The pictures kept, oldest first.
pub(crate) struct PictureBook {
    limit: usize,
    bytes: usize,
    taken: VecDeque<Taken>,
}

impl Default for PictureBook {
    fn default() -> Self {
        Self::with_limit(PICTURE_MEMORY)
    }
}

impl PictureBook {
    /// Keeps at most `limit` bytes of pictures.
    pub(crate) fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            bytes: 0,
            taken: VecDeque::new(),
        }
    }

    /// Keeps the pictures `camera` answered with at `t_ns`, and lets the oldest go
    /// until they fit. An answer larger than the whole limit is not kept.
    pub(crate) fn add(&mut self, camera: &str, t_ns: i64, images: &[Image]) {
        let bytes: usize = images.iter().map(|i| i.bytes.len()).sum();
        if images.is_empty() || bytes > self.limit {
            return;
        }
        while self.bytes + bytes > self.limit {
            let Some(oldest) = self.taken.pop_front() else {
                break;
            };
            self.bytes -= oldest.bytes;
        }
        // Answers to requests made at once may arrive out of order; kept in time order.
        let at = self
            .taken
            .iter()
            .rposition(|t| t.t_ns <= t_ns)
            .map_or(0, |i| i + 1);
        self.taken.insert(
            at,
            Taken {
                t_ns,
                camera: camera.to_owned(),
                images: images.to_vec(),
                bytes,
            },
        );
        self.bytes += bytes;
    }

    /// The newest picture `camera` took at or before `at_ns`, from the sensor called
    /// `source` when that answer has one, else its first. `None` when no picture that
    /// old is kept.
    pub(crate) fn at(&self, camera: &str, source: Option<&str>, at_ns: i64) -> Option<KeptPicture> {
        let taken = self
            .taken
            .iter()
            .rev()
            .find(|t| t.camera == camera && t.t_ns <= at_ns)?;
        let image = source
            .and_then(|wanted| taken.images.iter().find(|i| i.source == wanted))
            .or_else(|| taken.images.first())?;
        Some(KeptPicture {
            t_ns: taken.t_ns,
            image: image.clone(),
            sources: taken.images.iter().map(|i| i.source.clone()).collect(),
        })
    }

    /// Forgets every picture, as a new machine is connected to.
    pub(crate) fn clear(&mut self) {
        self.taken.clear();
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(source: &str, bytes: usize) -> Image {
        Image {
            source: source.to_owned(),
            mime: "image/jpeg".to_owned(),
            bytes: vec![0; bytes],
        }
    }

    fn at(book: &PictureBook, camera: &str, source: Option<&str>, at_ns: i64) -> Option<i64> {
        book.at(camera, source, at_ns).map(|p| p.t_ns)
    }

    #[test]
    fn at_should_give_the_newest_picture_taken_by_then() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("", 10)]);
        book.add("cam1", 200, &[image("", 10)]);

        assert_eq!(
            (
                at(&book, "cam1", None, 99),
                at(&book, "cam1", None, 150),
                at(&book, "cam1", None, 900)
            ),
            (None, Some(100), Some(200))
        );
    }

    #[test]
    fn at_should_keep_each_cameras_pictures_apart() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("", 10)]);
        book.add("cam2", 200, &[image("", 10)]);

        assert_eq!(at(&book, "cam1", None, 900), Some(100));
        assert_eq!(at(&book, "cam3", None, 900), None);
    }

    #[test]
    fn at_should_give_the_sensor_asked_for_and_name_them_all() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("color", 1), image("depth", 2)]);

        let depth = book.at("cam1", Some("depth"), 100).expect("kept");
        let missing = book.at("cam1", Some("ir"), 100).expect("kept");

        assert_eq!(
            (depth.image.source.as_str(), missing.image.source.as_str()),
            ("depth", "color")
        );
        assert_eq!(depth.sources, ["color", "depth"]);
    }

    #[test]
    fn a_picture_that_arrives_late_should_be_kept_in_time_order() {
        let mut book = PictureBook::default();
        book.add("cam1", 200, &[image("", 10)]);
        book.add("cam1", 100, &[image("", 10)]);

        assert_eq!(at(&book, "cam1", None, 150), Some(100));
        assert_eq!(at(&book, "cam1", None, 250), Some(200));
    }

    #[test]
    fn the_oldest_should_go_once_the_pictures_take_more_than_the_limit() {
        let mut book = PictureBook::with_limit(25);
        book.add("cam1", 100, &[image("", 10)]);
        book.add("cam1", 200, &[image("", 10)]);

        book.add("cam1", 300, &[image("", 10)]);

        assert_eq!(at(&book, "cam1", None, 150), None);
        assert_eq!(at(&book, "cam1", None, 250), Some(200));
        assert_eq!(book.bytes, 20);
    }

    #[test]
    fn an_answer_larger_than_the_limit_should_not_be_kept_nor_push_out_the_rest() {
        let mut book = PictureBook::with_limit(25);
        book.add("cam1", 100, &[image("", 10)]);

        book.add("cam1", 200, &[image("", 30)]);

        assert_eq!(at(&book, "cam1", None, 900), Some(100));
    }

    #[test]
    fn clear_should_forget_every_picture() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("", 10)]);

        book.clear();

        assert_eq!((at(&book, "cam1", None, 900), book.bytes), (None, 0));
    }
}
