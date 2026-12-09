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
//! The first request asks for the first page or the first [`HEAD`] bytes, whichever is
//! less, which also says how long the file is, and they are kept for reading the start of
//! the file. A server must serve parts of files (range requests, answering `206 Partial
//! Content`); a file no longer than a page may come whole. Each answer says how long the
//! whole file is, and a file whose length changes while it is read is refused.
//!
//! Many small, scattered parts of a file, such as the message indexes after each of an
//! MCAP file's chunks, are read exactly instead ([`Remote::read_ranges`]): parts close
//! together become one range, and up to [`MOST_RANGES`] ranges go in one request, as RFC
//! 9110 allows (`Range: bytes=a-b,c-d`), answered as `multipart/byteranges`. A server
//! that sends one range or the whole file instead, as S3 and Google Cloud Storage do, is
//! asked for each range on its own from then on, several requests at once. Pages would
//! fetch nearly the whole file for them, since such parts sit less than a page apart.
//!
//! A URL whose fragment is `disrupt-index=` and a second URL, percent-encoded, as the
//! data platform's stream links to an S3 bucket are, names an extract of the file kept
//! beside it: its message indexes, as one object ([`Extract`]). The first read of exact
//! ranges fetches it whole, in one request, and every range it holds is served from it
//! from then on; one that fails to arrive or does not match the file is left unused.
//!
//! A server that wants a sign-in, as the data platform's does, is read with a token: the
//! engine names the server's origin and what gives its tokens ([`authorize_origin`]), and
//! every request to that origin from then on carries `Authorization: Bearer`, with the
//! token asked for at each request so one about to expire is renewed in time. A request
//! refused with `401` is sent once more with a token renewed. The token goes to that
//! origin alone: not to any other, and not along a redirect, such as the platform's to a
//! link of its bucket's, which carries its own permission.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use rayon::prelude::*;

use crate::FileError;

/// The most the first request asks for: enough for any format's first records, and a
/// fortieth of a second at 20 Mbps where a page of 1 MiB takes almost half a second.
pub(crate) const HEAD: u64 = 64 << 10;
/// Parts of a file at most this far apart are read as one range, the bytes between them
/// with them: a few milliseconds at 20 Mbps, less than a request costs.
pub(crate) const GAP: u64 = 8 << 10;
/// The most ranges asked for in one request. Apache's `MaxRanges` is 200 by default, and
/// it sends the whole file for more.
pub(crate) const MOST_RANGES: usize = 200;
/// The longest `Range` header sent: nginx and Apache take header lines of 8 KiB.
const MOST_HEADER: usize = 6 << 10;
/// What a server has shown about answering several ranges in one request: nothing yet,
/// that it does, or that it does not.
const MULTI_UNKNOWN: u8 = 0;
const MULTI_YES: u8 = 1;
const MULTI_NO: u8 = 2;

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

/// What gives the token requests to an origin carry: given the token the server refused,
/// if it refused one, a token renewed unless another request renewed it already; `None`
/// when there is none to give, and the request goes without.
pub type Tokens = Arc<dyn Fn(Option<&str>) -> Option<String> + Send + Sync>;

/// What gives tokens for each origin signed in to, by origin as [`origin_of`] gives it.
static SIGNED_IN: LazyLock<RwLock<HashMap<String, Tokens>>> = LazyLock::new(Default::default);

/// Requests to the origin of `url` (its scheme, host and port), from any recording read
/// over HTTP, carry a token from `tokens` from now on, in place of any given before.
/// Nothing happens for a URL that is not `http` or `https`.
pub fn authorize_origin(url: &str, tokens: Tokens) {
    if let Some(origin) = origin_of(url) {
        SIGNED_IN
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(origin, tokens);
    }
}

/// Requests to the origin of `url` carry no token from now on.
pub fn forget_origin(url: &str) {
    if let Some(origin) = origin_of(url) {
        SIGNED_IN
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&origin);
    }
}

/// What gives tokens for requests to `url`, if its origin was signed in to.
fn tokens_for(url: &str) -> Option<Tokens> {
    let origin = origin_of(url)?;
    SIGNED_IN
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&origin)
        .cloned()
}

/// The origin of `url`, as browsers compare them: its scheme, host and port, in lower
/// case and with the scheme's port written out when it has none; `None` when it is not
/// `http` or `https`.
fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?.to_ascii_lowercase();
    if host_port.is_empty() {
        return None;
    }
    // A port follows the last colon, unless that colon is inside an IPv6 address.
    let with_port = match host_port.rfind(':') {
        Some(at) if !host_port[at..].contains(']') => host_port,
        _ => format!("{host_port}:{default}"),
    };
    Some(format!("{scheme}://{with_port}"))
}

/// What a URL's fragment starts with when it names an extract of the file.
pub(crate) const INDEX_FRAGMENT: &str = "disrupt-index=";
/// What an extract starts with.
const EXTRACT_MAGIC: &[u8; 4] = b"DIX1";
/// The longest extract fetched: the message indexes of about 6 TB of recording.
const MOST_EXTRACT: u64 = 1 << 30;

/// Runs of a file kept as one object elsewhere, each where it is in the file, so the
/// ranges within them need not be asked of the file. Its layout, all little-endian:
/// `DIX1`, the file's length (u64), the count of runs (u32), each run's offset and
/// length (u64 each), then the runs' bytes one after another. The data platform's server
/// writes it (`crates/platform-server/src/extract.rs`).
#[derive(Debug)]
struct Extract {
    url: String,
    /// The runs, in order, once fetched; none when it could not be used.
    runs: OnceLock<Vec<Part>>,
}

/// The runs `bytes` holds, as an extract of a file `len` bytes long; `None` when it is
/// not one, or is of another file.
fn parse_extract(bytes: &[u8], len: u64) -> Option<Vec<Part>> {
    let u64_at = |at: usize| -> Option<u64> {
        Some(u64::from_le_bytes(
            bytes.get(at..at.checked_add(8)?)?.try_into().ok()?,
        ))
    };
    if bytes.get(..4)? != EXTRACT_MAGIC || u64_at(4)? != len {
        return None;
    }
    let count = usize::try_from(u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?)).ok()?;
    let mut body = count.checked_mul(16)?.checked_add(16)?;
    let mut runs: Vec<Part> = Vec::with_capacity(count);
    for i in 0..count {
        let first = u64_at(16 + i * 16)?;
        let n = usize::try_from(u64_at(24 + i * 16)?).ok()?;
        let end = body.checked_add(n)?;
        if first.checked_add(n as u64)? > len {
            return None;
        }
        runs.push(Part {
            first,
            bytes: Arc::from(bytes.get(body..end)?),
        });
        body = end;
    }
    runs.sort_by_key(|part| part.first);
    (body == bytes.len()).then_some(runs)
}

/// `url` without its fragment, and the URL of the extract the fragment names, if any.
fn split_fragment(url: &str) -> (&str, Option<String>) {
    let Some((url, fragment)) = url.split_once('#') else {
        return (url, None);
    };
    let extract = fragment
        .strip_prefix(INDEX_FRAGMENT)
        .and_then(percent_decoded)
        .filter(|extract| extract.starts_with("http://") || extract.starts_with("https://"));
    (url, extract)
}

/// `text`, percent-decoded; `None` when that is not UTF-8.
fn percent_decoded(text: &str) -> Option<String> {
    let raw = text.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        let hex = raw
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (raw[at], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// A file over HTTP.
#[derive(Debug)]
pub(crate) struct Remote {
    url: String,
    /// An extract of the file kept elsewhere, if its URL named one.
    extract: Option<Extract>,
    agent: ureq::Agent,
    page: u64,
    cache: u64,
    len: u64,
    pages: Mutex<Pages>,
    arrived: Condvar,
    /// The first bytes of the file, as the first request brought them.
    head: Arc<[u8]>,
    /// Whether the server answers several ranges in one request: `MULTI_*`.
    multi: AtomicU8,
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
    /// Opens the file at `url`, fetching its first page or first [`HEAD`] bytes, whichever
    /// is less, which also says how long it is. Blocks.
    pub(crate) fn open(url: &str, options: &Http) -> Result<Self, FileError> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(options.timeout))
            .http_status_as_error(false)
            // A sign-in's token stays with its server: a redirect carries its own
            // permission, as a link to the platform's bucket does.
            .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
            .build()
            .into();
        let page = options.page.max(1);
        let (url, extract) = split_fragment(url);
        let mut remote = Self {
            url: url.to_owned(),
            extract: extract.map(|url| Extract {
                url,
                runs: OnceLock::new(),
            }),
            agent,
            page,
            cache: options.cache,
            len: 0,
            pages: Mutex::new(Pages::default()),
            arrived: Condvar::new(),
            head: Arc::from(Vec::new()),
            multi: AtomicU8::new(MULTI_UNKNOWN),
        };
        let first = remote.request(0, page.min(HEAD) - 1, None, page)?;
        remote.len = first.len;
        // Whole pages are kept as pages, and so is all of a file that came whole.
        let whole = len_of(&first.bytes) == first.len;
        let mut pages = remote.pages(&first.bytes);
        if !whole {
            pages.retain(|bytes| len_of(bytes) == page);
        }
        remote.store(0, &pages);
        remote.head = Arc::from(first.bytes);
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

    /// Sends `GET url`, with `range` as its `Range` header if given, carrying a token if
    /// the URL's origin was signed in to; once again with a token renewed if the server
    /// refuses the one sent. Blocks.
    fn get(
        &self,
        url: &str,
        range: Option<&str>,
    ) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        let send = |token: Option<&str>| {
            let mut request = self.agent.get(url);
            if let Some(range) = range {
                request = request
                    .header("Range", range)
                    .header("Accept-Encoding", "identity");
            }
            if let Some(token) = token {
                request = request.header("Authorization", format!("Bearer {token}"));
            }
            request.call()
        };
        let Some(tokens) = tokens_for(url) else {
            return send(None);
        };
        let token = tokens(None);
        let response = send(token.as_deref())?;
        if response.status().as_u16() != 401 {
            return Ok(response);
        }
        match tokens(Some(token.as_deref().unwrap_or(""))) {
            Some(renewed) => send(Some(&renewed)),
            None => Ok(response),
        }
    }

    /// Asks for the bytes from `first` to `last`, both included. A server that does not
    /// serve ranges may send the whole file, if it is no longer than `whole` bytes; `len`
    /// is the file's length as known, which the answer must agree with. Blocks.
    fn request(
        &self,
        first: u64,
        last: u64,
        len: Option<u64>,
        whole: u64,
    ) -> Result<Answer, FileError> {
        let mut response = self
            .get(&self.url, Some(&format!("bytes={first}-{last}")))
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
        let whole_most = whole.max(most);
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
                    .limit(whole_most)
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
            401 => {
                return Err(self.error(
                    "the server wants a sign-in (401): sign in to it, or again if the sign-in ended",
                ));
            }
            403 => {
                return Err(self.error(
                    "the server refused this sign-in (403): it gives no access to this file",
                ));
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
        if let Some(bytes) = usize::try_from(offset)
            .ok()
            .zip(usize::try_from(len).ok())
            .and_then(|(from, len)| self.head.get(from..from.checked_add(len)?))
        {
            return Ok(bytes.to_vec());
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
                let (start, end) = (from * self.page, ((to + 1) * self.page).min(self.len) - 1);
                let fetched = self
                    .request(start, end, Some(self.len), end - start + 1)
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

impl Remote {
    /// Reads each of `wanted` (`len` bytes at `offset`, which the caller has checked are
    /// in the file) exactly, not by pages, and keeps none of it: parts closer than [`GAP`]
    /// as one range, and up to [`MOST_RANGES`] ranges in one request while the server
    /// answers them so, those requests made at once. Answers in the order asked. Blocks.
    /// The file's extract, if its URL names one, serves what it holds when `extract`.
    pub(crate) fn read_ranges(
        &self,
        wanted: &[(u64, u64)],
        extract: bool,
    ) -> Result<Vec<Vec<u8>>, FileError> {
        // What the first request brought, which is all of a file that came whole, is not
        // asked for again.
        let head = Part {
            first: 0,
            bytes: Arc::clone(&self.head),
        };
        let runs = if extract { self.extract_runs() } else { &[] };
        let kept = |offset: u64, len: u64| {
            head.cut(offset, len).or_else(|| {
                let i = runs
                    .partition_point(|run| run.first <= offset)
                    .checked_sub(1)?;
                runs[i].cut(offset, len)
            })
        };
        let fetch: Vec<(u64, u64)> = wanted
            .iter()
            .filter(|&&(offset, len)| kept(offset, len).is_none())
            .copied()
            .collect();
        let mut fetched = self.fetch_ranges(&fetch)?.into_iter();
        wanted
            .iter()
            .map(|&(offset, len)| match kept(offset, len) {
                Some(bytes) => Ok(bytes),
                None => fetched.next().ok_or_else(|| {
                    self.error("the server sent less of the file than it says it holds")
                }),
            })
            .collect()
    }

    /// The runs of the file's extract, fetched whole the first time they are wanted; none
    /// when it has none, or it could not be fetched or does not match the file. Blocks.
    fn extract_runs(&self) -> &[Part] {
        let Some(extract) = &self.extract else {
            return &[];
        };
        extract.runs.get_or_init(|| {
            let fetched = (|| {
                let mut response = self.get(&extract.url, None).ok()?;
                if response.status().as_u16() != 200 {
                    return None;
                }
                let bytes = response
                    .body_mut()
                    .with_config()
                    .limit(MOST_EXTRACT)
                    .read_to_vec()
                    .ok()?;
                parse_extract(&bytes, self.len)
            })();
            fetched.unwrap_or_default()
        })
    }

    /// Reads each of `wanted` from the server, as [`Remote::read_ranges`] says. Blocks.
    fn fetch_ranges(&self, wanted: &[(u64, u64)]) -> Result<Vec<Vec<u8>>, FileError> {
        let spans = spans(wanted, GAP);
        let mut got: Vec<Option<Part>> = vec![None; spans.len()];
        if self.multi.load(Ordering::Relaxed) != MULTI_NO {
            let batches = batches(&spans);
            let answers: Vec<Vec<Part>> = batches
                .par_iter()
                .map(|&(from, to)| self.request_many(&spans[from..to]))
                .collect::<Result<_, _>>()?;
            for part in answers.into_iter().flatten() {
                place(&part, &spans, &mut got);
            }
        }
        // What did not come, one range a request.
        let missing: Vec<usize> = (0..spans.len()).filter(|&i| got[i].is_none()).collect();
        let fetched: Vec<(usize, Part)> = missing
            .par_iter()
            .map(|&i| {
                let (first, last) = spans[i];
                let answer = self.request(first, last, Some(self.len), last - first + 1)?;
                Ok((
                    i,
                    Part {
                        first,
                        bytes: Arc::from(answer.bytes),
                    },
                ))
            })
            .collect::<Result<_, FileError>>()?;
        for (i, part) in fetched {
            got[i] = Some(part);
        }
        wanted
            .iter()
            .map(|&(offset, len)| {
                span_of(&spans, offset)
                    .and_then(|i| got.get(i)?.as_ref()?.cut(offset, len))
                    .ok_or_else(|| {
                        self.error("the server sent less of the file than it says it holds")
                    })
            })
            .collect()
    }

    /// Asks for `spans` in one request, and answers the parts sent; none when the server
    /// does not answer several ranges at once, which is remembered. One span is asked for
    /// as any range is. Blocks.
    fn request_many(&self, spans: &[(u64, u64)]) -> Result<Vec<Part>, FileError> {
        if let [(first, last)] = spans {
            let answer = self.request(*first, *last, Some(self.len), last - first + 1)?;
            return Ok(vec![Part {
                first: *first,
                bytes: Arc::from(answer.bytes),
            }]);
        }
        let header = spans
            .iter()
            .map(|(first, last)| format!("{first}-{last}"))
            .collect::<Vec<_>>()
            .join(",");
        let refused = || {
            self.multi.store(MULTI_NO, Ordering::Relaxed);
            Ok(Vec::new())
        };
        let Ok(mut response) = self.get(&self.url, Some(&format!("bytes={header}"))) else {
            return refused();
        };
        // Anything but a part of the file, such as the whole of it, is left unread.
        if response.status().as_u16() != 206 {
            return refused();
        }
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let (content_type, content_range) = (header("content-type"), header("content-range"));
        let wanted: u64 = spans.iter().map(|(first, last)| last - first + 1).sum();
        // Each part's boundary and headers come to well under this.
        let most = wanted + len_of(spans) * 512 + 1024;
        let Ok(body) = response.body_mut().with_config().limit(most).read_to_vec() else {
            return refused();
        };
        let parts = match content_type.as_deref().and_then(boundary) {
            Some(boundary) => multipart(&body, &boundary, self.len),
            // One range in answer to several: the server joined them, or sent only one.
            None => content_range
                .as_deref()
                .and_then(parse_content_range)
                .filter(|&(first, last, total)| {
                    total == self.len && len_of(&body) == last - first + 1
                })
                .map(|(first, _, _)| {
                    vec![Part {
                        first,
                        bytes: Arc::from(body),
                    }]
                }),
        };
        match parts {
            Some(parts) => {
                // A server that sends fewer ranges than asked for, such as only the
                // first, is asked for one at a time from then on.
                let all = spans
                    .iter()
                    .all(|span| parts.iter().any(|part| part.covers(*span)));
                let multi = if all { MULTI_YES } else { MULTI_NO };
                self.multi.store(multi, Ordering::Relaxed);
                Ok(parts)
            }
            None => refused(),
        }
    }
}

/// Bytes of a file from `first` on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    first: u64,
    bytes: Arc<[u8]>,
}

impl Part {
    /// Whether it holds every byte from `first` to `last`.
    fn covers(&self, (first, last): (u64, u64)) -> bool {
        first >= self.first && last < self.first + len_of(&self.bytes)
    }

    /// The `len` bytes at `offset`, when it holds them.
    fn cut(&self, offset: u64, len: u64) -> Option<Vec<u8>> {
        let from = usize::try_from(offset.checked_sub(self.first)?).ok()?;
        let to = from.checked_add(usize::try_from(len).ok()?)?;
        self.bytes.get(from..to).map(<[u8]>::to_vec)
    }
}

/// The ranges, first and last byte, that cover `wanted` (`len` bytes at `offset`, none
/// empty), in order, those less than `gap` apart joined.
pub(crate) fn spans(wanted: &[(u64, u64)], gap: u64) -> Vec<(u64, u64)> {
    let mut sorted: Vec<(u64, u64)> = wanted
        .iter()
        .filter(|(_, len)| *len > 0)
        .map(|&(offset, len)| (offset, offset + len - 1))
        .collect();
    sorted.sort_unstable();
    let mut spans: Vec<(u64, u64)> = Vec::with_capacity(sorted.len());
    for (first, last) in sorted {
        match spans.last_mut() {
            Some((_, end)) if first <= end.saturating_add(gap).saturating_add(1) => {
                *end = (*end).max(last);
            }
            _ => spans.push((first, last)),
        }
    }
    spans
}

/// Gives `part` to each of `spans` (in order, apart) it covers whose slot in `got` is
/// still empty. Found by halving rather than by trying every span, since a recording read
/// over HTTP may have tens of thousands of chunks, each with its own span.
fn place(part: &Part, spans: &[(u64, u64)], got: &mut [Option<Part>]) {
    let end = part.first.saturating_add(len_of(&part.bytes));
    let from = spans.partition_point(|&(first, _)| first < part.first);
    let tail = spans.iter().zip(got.iter_mut()).skip(from);
    for (&span, slot) in tail.take_while(|(span, _)| span.0 < end) {
        if slot.is_none() && part.covers(span) {
            *slot = Some(part.clone());
        }
    }
}

/// The place in `spans` (in order, apart) of the one that would hold the byte at
/// `offset`: the last that starts at or before it.
fn span_of(spans: &[(u64, u64)], offset: u64) -> Option<usize> {
    spans
        .partition_point(|&(first, _)| first <= offset)
        .checked_sub(1)
}

/// `spans` cut into runs of at most [`MOST_RANGES`] whose `Range` header stays under
/// [`MOST_HEADER`] bytes, each as the places of its first span and of the span after it.
fn batches(spans: &[(u64, u64)]) -> Vec<(usize, usize)> {
    let mut batches = Vec::new();
    let (mut from, mut header) = (0, 0);
    for (i, (first, last)) in spans.iter().enumerate() {
        // Both numbers, a dash and a comma.
        let size = first.to_string().len() + last.to_string().len() + 2;
        if i > from && (i - from >= MOST_RANGES || header + size > MOST_HEADER) {
            batches.push((from, i));
            (from, header) = (i, 0);
        }
        header += size;
    }
    if from < spans.len() {
        batches.push((from, spans.len()));
    }
    batches
}

/// The boundary a `multipart/byteranges` content type names.
fn boundary(content_type: &str) -> Option<String> {
    let (kind, rest) = content_type.split_once(';')?;
    if !kind.trim().eq_ignore_ascii_case("multipart/byteranges") {
        return None;
    }
    rest.split(';').find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("boundary")
            .then(|| value.trim().trim_matches('"').to_owned())
            .filter(|value| !value.is_empty())
    })
}

/// The parts of a `multipart/byteranges` body (RFC 9110, §14.6) of a file `len` bytes
/// long, each as long as its `Content-Range` says, or `None` when it cannot be read so.
fn multipart(body: &[u8], boundary: &str, len: u64) -> Option<Vec<Part>> {
    let delimiter = format!("--{boundary}").into_bytes();
    let mut parts = Vec::new();
    let mut at = find(body, &delimiter, 0)?;
    loop {
        at += delimiter.len();
        if body.get(at..at + 2) == Some(b"--") {
            return Some(parts);
        }
        let headers_end = find(body, b"\r\n\r\n", at)?;
        let headers = std::str::from_utf8(body.get(at..headers_end)?).ok()?;
        let (first, last, total) = headers.split("\r\n").find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-range")
                .then(|| parse_content_range(value))
                .flatten()
        })?;
        if total != len {
            return None;
        }
        let start = headers_end + 4;
        let end = start.checked_add(usize::try_from(last - first + 1).ok()?)?;
        parts.push(Part {
            first,
            bytes: Arc::from(body.get(start..end)?),
        });
        at = find(body, &delimiter, end)?;
    }
}

/// Where `needle` first appears in `haystack` from `from` on.
fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| at + from)
}

fn len_of<T>(items: &[T]) -> u64 {
    u64::try_from(items.len()).unwrap_or(u64::MAX)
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

    /// An extract of a file `len` bytes long holding `runs`.
    fn extract(len: u64, runs: &[(u64, &[u8])]) -> Vec<u8> {
        let mut out = EXTRACT_MAGIC.to_vec();
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(runs.len() as u32).to_le_bytes());
        for (at, bytes) in runs {
            out.extend_from_slice(&at.to_le_bytes());
            out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        }
        for (_, bytes) in runs {
            out.extend_from_slice(bytes);
        }
        out
    }

    #[test]
    fn an_extract_should_give_each_run_where_it_is_in_the_file() {
        let bytes = extract(100, &[(10, b"abc"), (50, b"defg")]);

        let runs = parse_extract(&bytes, 100);

        assert_eq!(
            runs,
            Some(vec![
                Part {
                    first: 10,
                    bytes: Arc::from(&b"abc"[..]),
                },
                Part {
                    first: 50,
                    bytes: Arc::from(&b"defg"[..]),
                },
            ])
        );
    }

    #[test]
    fn an_extract_of_another_file_or_damaged_should_be_left_unused() {
        let good = extract(100, &[(10, b"abc")]);
        let mut wrong_magic = good.clone();
        wrong_magic[0] = b'X';

        assert_eq!(parse_extract(&good, 99), None, "another length");
        assert_eq!(parse_extract(&wrong_magic, 100), None, "not an extract");
        assert_eq!(
            parse_extract(&good[..good.len() - 1], 100),
            None,
            "cut short"
        );
        assert_eq!(
            parse_extract(&extract(100, &[(98, b"abc")]), 100),
            None,
            "a run past the file's end"
        );
        assert_eq!(parse_extract(&[], 100), None, "empty");
    }

    #[test]
    fn a_urls_fragment_should_name_its_extract_only_when_it_says_so() {
        assert_eq!(
            split_fragment(
                "http://s/a.mcap?sig=1#disrupt-index=http%3A%2F%2Fs%2Fa.indexes%3Fsig%3D2"
            ),
            (
                "http://s/a.mcap?sig=1",
                Some("http://s/a.indexes?sig=2".to_owned())
            )
        );
        assert_eq!(split_fragment("http://s/a.mcap"), ("http://s/a.mcap", None));
        assert_eq!(
            split_fragment("http://s/a.mcap#t=3"),
            ("http://s/a.mcap", None)
        );
        assert_eq!(
            split_fragment("http://s/a.mcap#disrupt-index=file%3A%2F%2F%2Fetc%2Fpasswd"),
            ("http://s/a.mcap", None),
            "only another URL over HTTP"
        );
    }

    #[test]
    fn an_origin_should_be_a_urls_scheme_host_and_port_in_lower_case() {
        assert_eq!(
            [
                origin_of("HTTP://Data.Example.org/v1/recordings/rec_1/bytes/a.mcap"),
                origin_of("http://127.0.0.1:4890/v1/x?y#z"),
                origin_of("https://user:secret@data.example.org:8443"),
                origin_of("http://[::1]:4890/v1"),
                origin_of("http://[::1]/v1"),
            ],
            [
                Some("http://data.example.org:80".to_owned()),
                Some("http://127.0.0.1:4890".to_owned()),
                Some("https://data.example.org:8443".to_owned()),
                Some("http://[::1]:4890".to_owned()),
                Some("http://[::1]:80".to_owned()),
            ]
        );
    }

    #[test]
    fn a_url_that_is_not_http_should_have_no_origin_to_sign_in_to() {
        assert_eq!(
            [
                origin_of("ws://127.0.0.1:8765"),
                origin_of("/tmp/a.mcap"),
                origin_of("http://"),
            ],
            [None, None, None]
        );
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

    #[test]
    fn parts_closer_than_the_gap_should_be_asked_for_as_one_range() {
        assert_eq!(
            spans(&[(100, 10), (0, 10), (115, 5), (200, 1), (40, 0)], 5),
            [(0, 9), (100, 119), (200, 200)]
        );
    }

    #[test]
    fn a_part_should_be_given_to_every_span_it_covers_and_no_other() {
        let spans = [(0, 9), (100, 119), (200, 200), (300, 310)];
        let mut got = vec![None; spans.len()];
        let part = Part {
            first: 100,
            bytes: Arc::from(vec![0u8; 101]),
        };

        place(&part, &spans, &mut got);

        let given: Vec<bool> = got.iter().map(Option::is_some).collect();
        assert_eq!(given, [false, true, true, false]);
    }

    #[test]
    fn a_part_that_ends_inside_a_span_should_not_be_given_it() {
        let spans = [(100, 119)];
        let mut got = vec![None];
        let part = Part {
            first: 100,
            bytes: Arc::from(vec![0u8; 10]),
        };

        place(&part, &spans, &mut got);

        assert!(got[0].is_none());
    }

    #[test]
    fn a_byte_should_be_found_in_the_last_span_starting_at_or_before_it() {
        let spans = [(0, 9), (100, 119), (200, 200)];

        assert_eq!(span_of(&spans, 0), Some(0));
        assert_eq!(span_of(&spans, 105), Some(1));
        assert_eq!(span_of(&spans, 200), Some(2));
        assert_eq!(span_of(&spans, 5000), Some(2));
        assert_eq!(span_of(&[(10, 19)], 5), None);
    }

    #[test]
    fn a_part_inside_another_should_not_shorten_it() {
        assert_eq!(spans(&[(0, 100), (10, 5)], 0), [(0, 99)]);
    }

    #[test]
    fn ranges_should_be_asked_for_at_most_so_many_a_request() {
        let many: Vec<(u64, u64)> = (0..450).map(|i| (i * 10, i * 10 + 1)).collect();

        assert_eq!(batches(&many), [(0, 200), (200, 400), (400, 450)]);
    }

    #[test]
    fn ranges_should_be_asked_for_in_headers_no_longer_than_servers_take() {
        let far = 10_000_000_000_000_000u64;
        let many: Vec<(u64, u64)> = (0..190)
            .map(|i| (far + i * 100, far + i * 100 + 1))
            .collect();

        let batches = batches(&many);

        assert_eq!(batches.len(), 2, "{batches:?}");
        for (from, to) in batches {
            let header: usize = many[from..to]
                .iter()
                .map(|(a, b)| format!("{a}-{b},").len())
                .sum();
            assert!(header <= MOST_HEADER, "{header}");
        }
    }

    #[test]
    fn no_ranges_should_make_no_request() {
        assert!(batches(&[]).is_empty());
    }

    #[test]
    fn a_multipart_content_type_should_give_its_boundary() {
        assert_eq!(
            [
                boundary("multipart/byteranges; boundary=3d6b6a416f9b5"),
                boundary("Multipart/Byteranges;charset=x; Boundary=\"a b\""),
                boundary("application/octet-stream"),
                boundary("multipart/mixed; boundary=x"),
                boundary("multipart/byteranges; boundary="),
            ],
            [
                Some("3d6b6a416f9b5".into()),
                Some("a b".into()),
                None,
                None,
                None
            ]
        );
    }

    fn body(parts: &[(u64, &[u8])], len: u64) -> Vec<u8> {
        let mut body = b"ignored\r\n".to_vec();
        for (first, bytes) in parts {
            let last = first + bytes.len() as u64 - 1;
            body.extend(
                format!(
                    "--B\r\ncontent-type: x\r\nContent-Range: bytes {first}-{last}/{len}\r\n\r\n"
                )
                .into_bytes(),
            );
            body.extend(*bytes);
            body.extend(b"\r\n");
        }
        body.extend(b"--B--\r\n");
        body
    }

    #[test]
    fn a_multipart_answer_should_give_each_part_where_it_is_in_the_file() {
        // The second part holds the boundary, which only its length tells apart.
        let parts = multipart(&body(&[(10, b"abc"), (90, b"\r\n--B\r\n")], 100), "B", 100);

        assert_eq!(
            parts,
            Some(vec![
                Part {
                    first: 10,
                    bytes: Arc::from(&b"abc"[..])
                },
                Part {
                    first: 90,
                    bytes: Arc::from(&b"\r\n--B\r\n"[..])
                }
            ])
        );
    }

    #[test]
    fn a_multipart_answer_cut_short_should_be_refused() {
        let mut whole = body(&[(10, b"abcdef")], 100);
        whole.truncate(whole.len() - 12);

        assert_eq!(multipart(&whole, "B", 100), None);
    }

    #[test]
    fn a_multipart_answer_about_a_file_of_another_length_should_be_refused() {
        assert_eq!(multipart(&body(&[(10, b"abc")], 99), "B", 100), None);
    }

    #[test]
    fn a_part_should_give_only_bytes_it_holds() {
        let part = Part {
            first: 10,
            bytes: Arc::from(&b"abcdef"[..]),
        };

        assert_eq!(
            [
                part.cut(11, 3),
                part.cut(10, 6),
                part.cut(9, 2),
                part.cut(14, 3)
            ],
            [Some(b"bcd".to_vec()), Some(b"abcdef".to_vec()), None, None]
        );
        assert!(part.covers((10, 15)) && !part.covers((10, 16)) && !part.covers((9, 10)));
    }
}
