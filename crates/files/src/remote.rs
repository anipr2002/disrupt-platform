//! Recordings read over HTTP, by range requests, through one cache of the file's pages
//! shared by every read of the recording.
//!
//! Every read of a remote recording, whatever topic or thread it is for, goes through
//! one cache of pages of the file ([`Http::page`] bytes each, aligned to it): a read takes
//! the pages it needs from the cache, fetches those it lacks that sit side by side in one
//! request, and waits for any another thread is fetching rather than fetching them again.
//! Reads made at once by the read-ahead's threads are requests made at once, on
//! connections of their own. So many topics read together cost what one read of their
//! chunks costs, where Lichtblick's reader per topic made each wait on the others on one
//! connection and fell to half speed on a 20 Mbps link. The cache keeps at most
//! [`Http::cache`] bytes, dropping the pages used longest ago.
//!
//! The first request asks for the first page, which also says how long the file is. A
//! server must serve parts of files (range requests, answering `206 Partial Content`); a
//! file no longer than a page may come whole. Each answer says how long the whole file
//! is, and a file whose length changes while it is read is refused.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::FileError;

/// How a recording is read over HTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Http {
    /// The file is fetched in pages of this many bytes, aligned to it. Smaller pages
    /// fetch less beyond what is needed; larger ones make fewer requests.
    pub page: u64,
    /// The most bytes of pages kept; the pages used longest ago are dropped first. A read
    /// keeps the pages it needs until it is done, whatever this says.
    pub cache: u64,
    /// How long one request may take, from connecting to its last byte.
    pub timeout: Duration,
}

impl Default for Http {
    /// Pages of 1 MiB, a quarter of a second at 20 Mbps; a cache of 128 MiB; and a minute
    /// for each request.
    fn default() -> Self {
        Self {
            page: 1 << 20,
            cache: 128 << 20,
            timeout: Duration::from_secs(60),
        }
    }
}

/// A file over HTTP.
#[derive(Debug)]
pub(crate) struct Remote {
    url: String,
    agent: ureq::Agent,
    page: u64,
    cache: u64,
    len: u64,
    pages: Mutex<Pages>,
    arrived: Condvar,
}

/// The pages held, and those being fetched.
#[derive(Debug, Default)]
struct Pages {
    /// Each page held, by its number, and when it was last used.
    held: HashMap<u64, (Arc<[u8]>, u64)>,
    /// The pages held, by when they were last used.
    by_use: BTreeMap<u64, u64>,
    /// Pages a thread is fetching.
    fetching: HashSet<u64>,
    bytes: u64,
    clock: u64,
}

impl Pages {
    /// Page `n`, if held, marked as just used.
    fn take(&mut self, n: u64) -> Option<Arc<[u8]>> {
        self.clock += 1;
        let clock = self.clock;
        let (bytes, used) = self.held.get_mut(&n)?;
        self.by_use.remove(used);
        *used = clock;
        self.by_use.insert(clock, n);
        Some(bytes.clone())
    }

    /// Keeps page `n`, then drops the pages used longest ago until at most `cache` bytes
    /// are held.
    fn keep(&mut self, n: u64, bytes: Arc<[u8]>, cache: u64) {
        self.clock += 1;
        self.bytes += bytes.len() as u64;
        if let Some((old, used)) = self.held.insert(n, (bytes, self.clock)) {
            self.bytes -= old.len() as u64;
            self.by_use.remove(&used);
        }
        self.by_use.insert(self.clock, n);
        while self.bytes > cache {
            let Some((_, oldest)) = self.by_use.pop_first() else {
                break;
            };
            if let Some((old, _)) = self.held.remove(&oldest) {
                self.bytes -= old.len() as u64;
            }
        }
    }
}

/// What a range request brought back.
struct Answer {
    bytes: Vec<u8>,
    /// How long the whole file is, as the server says.
    len: u64,
}

impl Remote {
    /// Opens the file at `url`, fetching its first page, which also says how long it is.
    /// Blocks.
    pub(crate) fn open(url: &str, options: &Http) -> Result<Self, FileError> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(options.timeout))
            .http_status_as_error(false)
            .build()
            .into();
        let page = options.page.max(1);
        let mut remote = Self {
            url: url.to_owned(),
            agent,
            page,
            cache: options.cache,
            len: 0,
            pages: Mutex::new(Pages::default()),
            arrived: Condvar::new(),
        };
        let first = remote.request(0, page - 1, None)?;
        remote.len = first.len;
        let pages = remote.pages(&first.bytes);
        remote.store(0, &pages);
        Ok(remote)
    }

    /// The file's length.
    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    fn error(&self, what: impl Into<String>) -> FileError {
        FileError::Http {
            url: self.url.clone(),
            what: what.into(),
        }
    }

    /// Asks for the bytes from `first` to `last`, both included. A server that does not
    /// serve ranges may send the whole file, if it is no longer than was asked for; `len`
    /// is the file's length as known, which the answer must agree with. Blocks.
    fn request(&self, first: u64, last: u64, len: Option<u64>) -> Result<Answer, FileError> {
        let mut response = self
            .agent
            .get(&self.url)
            .header("Range", format!("bytes={first}-{last}"))
            .header("Accept-Encoding", "identity")
            .call()
            .map_err(|e| self.error(e.to_string()))?;
        let status = response.status().as_u16();
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let content_range = header("content-range");
        let most = last - first + 1;
        let answer = match status {
            206 => {
                let (start, end, total) = content_range
                    .as_deref()
                    .and_then(parse_content_range)
                    .ok_or_else(|| {
                        self.error("a part of the file without a usable Content-Range")
                    })?;
                let bytes = response
                    .body_mut()
                    .with_config()
                    .limit(most)
                    .read_to_vec()
                    .map_err(|e| self.error(e.to_string()))?;
                if start != first
                    || end != last.min(total - 1)
                    || bytes.len() as u64 != end - start + 1
                {
                    return Err(self.error(format!(
                        "asked for bytes {first} to {last} and was sent {} from byte {start}",
                        bytes.len()
                    )));
                }
                Answer { bytes, len: total }
            }
            // A file no longer than what was asked for may come whole; a longer one
            // means the server does not serve parts of files at all. Only the first
            // request can be answered so: any later one asks for less than the file
            // from where it starts, so the whole file is always more than it.
            200 => {
                let whole = || self.error("the server sends whole files, not parts of them");
                let bytes = response
                    .body_mut()
                    .with_config()
                    .limit(most)
                    .read_to_vec()
                    .map_err(|_| whole())?;
                let len = bytes.len() as u64;
                Answer { bytes, len }
            }
            // Asking for the first page of an empty file asks for nothing it has.
            416 if first == 0 => {
                let total = content_range
                    .as_deref()
                    .and_then(|range| range.strip_prefix("bytes */"))
                    .and_then(|total| total.trim().parse().ok());
                match total {
                    Some(0) => Answer {
                        bytes: Vec::new(),
                        len: 0,
                    },
                    _ => return Err(self.error("the server refused the range asked for")),
                }
            }
            other => return Err(self.error(format!("the server answered {other}"))),
        };
        if len.is_some_and(|len| len != answer.len) {
            return Err(self.error(format!(
                "the file changed while it was read: it was {} bytes and is now {}",
                len.unwrap_or_default(),
                answer.len
            )));
        }
        Ok(answer)
    }

    /// Bytes fetched from the start of a page, as pages.
    fn pages(&self, bytes: &[u8]) -> Vec<Arc<[u8]>> {
        bytes
            .chunks(usize::try_from(self.page).unwrap_or(usize::MAX))
            .map(Arc::from)
            .collect()
    }

    /// Keeps `pages`, the first of them page number `first`, and wakes whoever waits for
    /// them.
    fn store(&self, first: u64, pages: &[Arc<[u8]>]) {
        let mut held = self.lock();
        for (n, page) in (first..).zip(pages) {
            held.fetching.remove(&n);
            held.keep(n, page.clone(), self.cache);
        }
        drop(held);
        self.arrived.notify_all();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Pages> {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads `len` bytes at `offset`, which the caller has checked are in the file:
    /// from the cache where it holds them, fetching the pages it lacks, those side by
    /// side in one request, and waiting for those another thread is fetching. Blocks.
    pub(crate) fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, FileError> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let first = offset / self.page;
        let last = (offset + len - 1) / self.page;
        let mut got: Vec<Option<Arc<[u8]>>> = vec![None; (last - first + 1) as usize];
        loop {
            // Take what is held; claim what nobody is fetching, in runs side by side.
            let mut runs: Vec<(u64, u64)> = Vec::new();
            {
                let mut pages = self.lock();
                for n in first..=last {
                    let slot = &mut got[(n - first) as usize];
                    if slot.is_some() {
                        continue;
                    }
                    if let Some(page) = pages.take(n) {
                        *slot = Some(page);
                    } else if pages.fetching.insert(n) {
                        match runs.last_mut() {
                            Some((_, end)) if *end + 1 == n => *end = n,
                            _ => runs.push((n, n)),
                        }
                    }
                }
            }
            for &(from, to) in &runs {
                let fetched = self
                    .request(
                        from * self.page,
                        ((to + 1) * self.page).min(self.len) - 1,
                        Some(self.len),
                    )
                    .map(|answer| {
                        let pages = self.pages(&answer.bytes);
                        for (n, page) in (from..).zip(&pages) {
                            got[(n - first) as usize] = Some(page.clone());
                        }
                        self.store(from, &pages);
                    });
                if let Err(error) = fetched {
                    let mut pages = self.lock();
                    for (from, to) in &runs {
                        for n in *from..=*to {
                            pages.fetching.remove(&n);
                        }
                    }
                    drop(pages);
                    self.arrived.notify_all();
                    return Err(error);
                }
            }
            if got.iter().all(Option::is_some) {
                break;
            }
            // Wait for pages another thread is fetching, then look again: a fetch that
            // failed leaves its pages to be claimed here.
            let pages = self.lock();
            let waiting = (first..=last).any(|n| {
                got[(n - first) as usize].is_none()
                    && !pages.held.contains_key(&n)
                    && pages.fetching.contains(&n)
            });
            if waiting {
                drop(
                    self.arrived
                        .wait_while(pages, |pages| {
                            (first..=last).any(|n| {
                                got[(n - first) as usize].is_none()
                                    && !pages.held.contains_key(&n)
                                    && pages.fetching.contains(&n)
                            })
                        })
                        .unwrap_or_else(PoisonError::into_inner),
                );
            }
        }
        let mut out = Vec::with_capacity(len as usize);
        let mut at = offset;
        for (i, page) in got.iter().flatten().enumerate() {
            let page_start = (first + i as u64) * self.page;
            let from = (at - page_start) as usize;
            let to = ((offset + len).min(page_start + page.len() as u64) - page_start) as usize;
            out.extend_from_slice(page.get(from..to).unwrap_or_default());
            at = page_start + to as u64;
        }
        if out.len() as u64 != len {
            return Err(self.error("the server sent less of the file than it says it holds"));
        }
        Ok(out)
    }
}

/// `bytes FIRST-LAST/TOTAL`, as numbers.
fn parse_content_range(text: &str) -> Option<(u64, u64, u64)> {
    let (range, total) = text.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = range.split_once('-')?;
    let (first, last, total) = (
        first.trim().parse().ok()?,
        last.trim().parse().ok()?,
        total.trim().parse().ok()?,
    );
    (first <= last && last < total).then_some((first, last, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(byte: u8, len: usize) -> Arc<[u8]> {
        Arc::from(vec![byte; len])
    }

    #[test]
    fn a_content_range_should_give_its_first_and_last_bytes_and_the_file_length() {
        assert_eq!(
            parse_content_range("bytes 0-1023/146515"),
            Some((0, 1023, 146_515))
        );
    }

    #[test]
    fn a_content_range_that_cannot_be_should_be_refused() {
        assert_eq!(
            [
                "bytes 10-5/100",
                "bytes 0-100/100",
                "bytes */100",
                "items 0-1/100",
                "bytes 0-1/*"
            ]
            .map(parse_content_range),
            [None; 5]
        );
    }

    #[test]
    fn the_cache_should_drop_the_page_used_longest_ago_first() {
        let mut pages = Pages::default();
        pages.keep(1, page(1, 10), 30);
        pages.keep(2, page(2, 10), 30);
        pages.keep(3, page(3, 10), 30);
        pages.take(1);

        pages.keep(4, page(4, 10), 30);

        let mut held: Vec<u64> = pages.held.keys().copied().collect();
        held.sort_unstable();
        assert_eq!((held, pages.bytes), (vec![1, 3, 4], 30));
    }

    #[test]
    fn a_page_kept_again_should_count_once() {
        let mut pages = Pages::default();
        pages.keep(1, page(1, 10), 100);

        pages.keep(1, page(1, 10), 100);

        assert_eq!(
            (pages.held.len(), pages.by_use.len(), pages.bytes),
            (1, 1, 10)
        );
    }
}
