//! The pictures the machine's cameras took recently, kept in memory.
//!
//! Each camera is taken on its own while connected and something wants it (see the
//! `capture` module), and an agent may take one too. Each picture is kept here as it arrives, so a paused
//! timeline can show what a camera saw a few seconds ago without waiting for the
//! recording being written to be finished, and so the recorder can write every one.
//! Once the pictures take more than a set amount of memory, the camera holding the
//! most gives up its oldest, so a large or fast camera does not push out the others.
//! A new machine starts with none. A picture a vision service took is kept with what
//! it found in it.

use std::collections::{HashMap, VecDeque};

use crate::client::Image;
use crate::vision::Seen;

/// How much memory the pictures kept may take, shared fairly between the cameras:
/// about four minutes of one 1280 × 720 camera at ten pictures a second, or two of a
/// camera shown at thirty.
pub const PICTURE_MEMORY: usize = 128 * 1024 * 1024;

/// A picture kept, as given back.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptPicture {
    /// When it was taken, in nanoseconds since 1970 by this computer's clock.
    pub t_ns: i64,
    /// The picture.
    pub image: Image,
    /// Every sensor the camera answered with when it took it, `image`'s among them.
    pub sources: Vec<String>,
    /// What a vision service found in it, when one took it.
    pub seen: Option<Seen>,
}

/// One answer from a camera as it was kept, with every picture in it: what is written
/// into a recording.
#[derive(Debug, Clone, PartialEq)]
pub struct TakenPictures {
    /// Its place in the order pictures were kept, counted across every camera and
    /// every connection, so a reader can carry on from the last one it had.
    pub seq: u64,
    /// The camera that took it.
    pub camera: String,
    /// When it was taken, in nanoseconds since 1970 by this computer's clock.
    pub t_ns: i64,
    /// One picture from each sensor the camera answered with.
    pub images: Vec<Image>,
    /// What a vision service found in its one picture, when one took it.
    pub seen: Option<Seen>,
}

/// One answer from a camera: a picture from each sensor asked for, or one picture a
/// vision service took, with what it found.
struct Taken {
    seq: u64,
    t_ns: i64,
    images: Vec<Image>,
    sources: Vec<String>,
    seen: Option<Seen>,
    bytes: usize,
}

impl Taken {
    /// The picture from the sensor called `source` when this answer has one, else its
    /// first.
    fn kept(&self, source: Option<&str>) -> Option<KeptPicture> {
        let image = source
            .and_then(|wanted| self.images.iter().find(|i| i.source == wanted))
            .or_else(|| self.images.first())?;
        Some(KeptPicture {
            t_ns: self.t_ns,
            image: image.clone(),
            sources: self.sources.clone(),
            seen: self.seen.clone(),
        })
    }
}

/// One camera's pictures, oldest first.
#[derive(Default)]
struct Shelf {
    taken: VecDeque<Taken>,
    bytes: usize,
}

/// The pictures kept, by camera.
pub(crate) struct PictureBook {
    limit: usize,
    bytes: usize,
    shelves: HashMap<String, Shelf>,
    /// The `seq` the next picture kept gets. Never goes back, even when cleared.
    next_seq: u64,
    /// Each camera's sensors, in its order, as it last answered with all of them. A
    /// vision service answers with one picture and does not say which sensor took it.
    sensors: HashMap<String, Vec<String>>,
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
            shelves: HashMap::new(),
            next_seq: 1,
            sensors: HashMap::new(),
        }
    }

    /// Keeps the pictures `camera` answered with at `t_ns`, and lets the oldest go
    /// until they fit. An answer larger than the whole limit is not kept.
    pub(crate) fn add(&mut self, camera: &str, t_ns: i64, images: &[Image]) {
        let sources: Vec<String> = images.iter().map(|i| i.source.clone()).collect();
        // An answer to a request for one sensor holds one picture, and must not make a
        // camera with several seem to have only that one.
        let known = self.sensors.get(camera).map_or(0, Vec::len);
        if !images.is_empty() && (images.len() > 1 || known == 0) {
            self.sensors.insert(camera.to_owned(), sources.clone());
        }
        self.keep(camera, t_ns, images, sources, None);
    }

    /// Keeps the picture a vision service took from `camera` at `t_ns`, with what it
    /// found in it, as [`PictureBook::add`] keeps a camera's own answer.
    pub(crate) fn add_seen(&mut self, camera: &str, t_ns: i64, image: &Image, seen: &Seen) {
        let sources = self
            .sensors
            .get(camera)
            .cloned()
            .unwrap_or_else(|| vec![image.source.clone()]);
        self.keep(
            camera,
            t_ns,
            std::slice::from_ref(image),
            sources,
            Some(seen.clone()),
        );
    }

    /// `camera`'s sensors, in its order, as it last answered with all of them; `None`
    /// before it has.
    pub(crate) fn sensors(&self, camera: &str) -> Option<&[String]> {
        self.sensors.get(camera).map(Vec::as_slice)
    }

    fn keep(
        &mut self,
        camera: &str,
        t_ns: i64,
        images: &[Image],
        sources: Vec<String>,
        seen: Option<Seen>,
    ) {
        let bytes: usize = images.iter().map(|i| i.bytes.len()).sum();
        if images.is_empty() || bytes > self.limit {
            return;
        }
        while self.bytes + bytes > self.limit && self.give_up_oldest(camera, bytes) {}
        let seq = self.next_seq;
        self.next_seq += 1;
        let shelf = self.shelves.entry(camera.to_owned()).or_default();
        // Answers to requests made at once may arrive out of order; kept in time order.
        let at = shelf.taken.partition_point(|t| t.t_ns <= t_ns);
        shelf.taken.insert(
            at,
            Taken {
                seq,
                t_ns,
                images: images.to_vec(),
                sources,
                seen,
                bytes,
            },
        );
        shelf.bytes += bytes;
        self.bytes += bytes;
    }

    /// Lets the oldest picture of the camera holding the most go, counting `incoming`
    /// bytes about to be kept for `camera`. False when there is nothing left to let go.
    fn give_up_oldest(&mut self, camera: &str, incoming: usize) -> bool {
        let fullest = self
            .shelves
            .iter()
            .filter(|(_, shelf)| !shelf.taken.is_empty())
            .max_by_key(|(name, shelf)| {
                shelf.bytes + if name.as_str() == camera { incoming } else { 0 }
            })
            .map(|(name, _)| name.clone());
        let Some(shelf) = fullest.and_then(|name| self.shelves.get_mut(&name)) else {
            return false;
        };
        let Some(oldest) = shelf.taken.pop_front() else {
            return false;
        };
        shelf.bytes -= oldest.bytes;
        self.bytes -= oldest.bytes;
        true
    }

    /// The newest picture `camera` took at or before `at_ns`, from the sensor called
    /// `source` when that answer has one, else its first. `None` when no picture that
    /// old is kept.
    pub(crate) fn at(&self, camera: &str, source: Option<&str>, at_ns: i64) -> Option<KeptPicture> {
        let taken = &self.shelves.get(camera)?.taken;
        let after = taken.partition_point(|t| t.t_ns <= at_ns);
        taken.get(after.checked_sub(1)?)?.kept(source)
    }

    /// The newest picture `camera` took after `after_ns`, or at all when that is
    /// `None`, through the vision service `through`, or by the camera itself when that
    /// is `None`; from the sensor called `source` as [`PictureBook::at`] chooses it.
    pub(crate) fn newest_after(
        &self,
        camera: &str,
        source: Option<&str>,
        after_ns: Option<i64>,
        through: Option<&str>,
    ) -> Option<KeptPicture> {
        self.shelves
            .get(camera)?
            .taken
            .iter()
            .rev()
            .take_while(|t| after_ns.is_none_or(|after| t.t_ns > after))
            .find(|t| t.seen.as_ref().map(|seen| seen.service.as_str()) == through)?
            .kept(source)
    }

    /// Every answer kept after the one numbered `seq`, in the order they were kept.
    pub(crate) fn after(&self, seq: u64) -> Vec<TakenPictures> {
        let mut found: Vec<TakenPictures> = self
            .shelves
            .iter()
            .flat_map(|(camera, shelf)| {
                shelf
                    .taken
                    .iter()
                    .filter(|t| t.seq > seq)
                    .map(|t| TakenPictures {
                        seq: t.seq,
                        camera: camera.clone(),
                        t_ns: t.t_ns,
                        images: t.images.clone(),
                        seen: t.seen.clone(),
                    })
            })
            .collect();
        found.sort_by_key(|t| t.seq);
        found
    }

    /// The number of the newest answer kept so far, on any connection; 0 before any.
    pub(crate) fn last_seq(&self) -> u64 {
        self.next_seq - 1
    }

    /// Forgets every picture, as a new machine is connected to. Their numbers are not
    /// given out again.
    pub(crate) fn clear(&mut self) {
        self.shelves.clear();
        self.sensors.clear();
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

    fn seen(service: &str) -> Seen {
        Seen {
            service: service.to_owned(),
            detections: Vec::new(),
            classifications: Vec::new(),
            problem: None,
        }
    }

    #[test]
    fn a_picture_a_vision_service_took_should_be_kept_with_what_it_found() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("", 10)]);
        book.add_seen("cam1", 200, &image("", 10), &seen("finder"));

        let plain = book.at("cam1", None, 150).expect("kept");
        let looked = book.at("cam1", None, 250).expect("kept");

        assert_eq!(plain.seen, None);
        assert_eq!(looked.seen, Some(seen("finder")));
    }

    #[test]
    fn a_picture_a_vision_service_took_should_name_the_cameras_sensors() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("color", 1), image("depth", 2)]);

        book.add_seen("cam1", 200, &image("color", 1), &seen("finder"));

        assert_eq!(
            book.at("cam1", None, 250).expect("kept").sources,
            ["color", "depth"]
        );
        assert_eq!(
            book.sensors("cam1"),
            Some(&["color".to_owned(), "depth".to_owned()][..])
        );
    }

    #[test]
    fn an_answer_for_one_sensor_should_not_hide_the_others() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("color", 1), image("depth", 2)]);

        book.add("cam1", 200, &[image("depth", 2)]);

        assert_eq!(
            book.sensors("cam1"),
            Some(&["color".to_owned(), "depth".to_owned()][..])
        );
    }

    #[test]
    fn sensors_should_be_unknown_until_the_camera_answers_with_them() {
        let mut book = PictureBook::default();

        book.add_seen("cam1", 200, &image("", 1), &seen("finder"));

        assert_eq!(book.sensors("cam1"), None);
        assert_eq!(book.at("cam1", None, 250).expect("kept").sources, [""]);
    }

    #[test]
    fn the_camera_holding_the_most_should_give_up_its_oldest_first() {
        let mut book = PictureBook::with_limit(39);
        book.add("small", 100, &[image("", 5)]);
        book.add("big", 110, &[image("", 10)]);
        book.add("big", 120, &[image("", 10)]);
        book.add("big", 130, &[image("", 10)]);

        book.add("small", 140, &[image("", 5)]);

        assert_eq!(at(&book, "small", None, 100), Some(100));
        assert_eq!(at(&book, "big", None, 115), None);
        assert_eq!(at(&book, "big", None, 125), Some(120));
    }

    #[test]
    fn newest_after_should_give_only_a_picture_newer_than_asked() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("", 1)]);
        book.add("cam1", 200, &[image("", 1)]);

        let newest = |after| book.newest_after("cam1", None, after, None).map(|p| p.t_ns);

        assert_eq!(
            (newest(None), newest(Some(150)), newest(Some(200))),
            (Some(200), Some(200), None)
        );
        assert_eq!(book.newest_after("cam2", None, None, None), None);
    }

    #[test]
    fn newest_after_should_give_only_a_picture_taken_the_way_asked() {
        let mut book = PictureBook::default();
        book.add_seen("cam1", 100, &image("", 1), &seen("finder"));
        book.add("cam1", 200, &[image("", 1)]);
        book.add_seen("cam1", 300, &image("", 1), &seen("other"));

        let newest = |after, through| {
            book.newest_after("cam1", None, after, through)
                .map(|p| p.t_ns)
        };

        assert_eq!(
            (
                newest(None, None),
                newest(None, Some("finder")),
                newest(Some(150), Some("finder")),
                newest(Some(150), Some("other"))
            ),
            (Some(200), Some(100), None, Some(300))
        );
    }

    #[test]
    fn after_should_give_every_answer_kept_since_in_the_order_kept() {
        let mut book = PictureBook::default();
        book.add("cam1", 300, &[image("a", 1), image("b", 1)]);
        let first = book.last_seq();
        book.add("cam2", 100, &[image("", 1)]);
        book.add("cam1", 200, &[image("a", 1)]);

        let since: Vec<(String, i64, usize)> = book
            .after(first)
            .into_iter()
            .map(|t| (t.camera, t.t_ns, t.images.len()))
            .collect();

        assert_eq!(
            since,
            [("cam2".to_owned(), 100, 1), ("cam1".to_owned(), 200, 1)]
        );
        assert_eq!(book.after(book.last_seq()), []);
    }

    #[test]
    fn a_picture_kept_after_clearing_should_get_a_new_number() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("", 1)]);
        let before = book.last_seq();

        book.clear();
        book.add("cam1", 50, &[image("", 1)]);

        assert_eq!(book.after(before).len(), 1);
    }

    #[test]
    fn clear_should_forget_every_picture() {
        let mut book = PictureBook::default();
        book.add("cam1", 100, &[image("", 10)]);

        book.clear();

        assert_eq!((at(&book, "cam1", None, 900), book.bytes), (None, 0));
        assert_eq!(book.sensors("cam1"), None);
    }
}
