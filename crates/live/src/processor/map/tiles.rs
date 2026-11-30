//! Map tiles, fetched here because the window's security policy lets the page reach only
//! the data link, and kept on disk so a place seen once still shows without a network.
//!
//! OpenStreetMap's tile usage policy (operations.osmfoundation.org/policies/tiles) is
//! followed for every layer: a User-Agent naming this app and nothing about the person,
//! tiles kept for as long as the server's `Cache-Control: max-age` says (seven days when
//! it says nothing), an expired tile asked for again with `If-None-Match` and
//! `If-Modified-Since`, never a no-cache header, and only the tiles a panel shows asked
//! for: nothing is fetched ahead. At most [`MOST_FETCHING`] fetches run at once, one per
//! tile however many panels want it. A tile that cannot be fetched again is shown from
//! the copy kept, however old.
//!
//! Each tile is one file, `<folder>/<layer>/<z>/<x>/<y>`, where `<layer>` is a hash of the
//! URL template: four bytes of the length of a JSON header (when it expires, its `ETag`
//! and `Last-Modified`), the header, then the image as the server sent it. Past
//! [`MOST_CACHE_BYTES`] the oldest are deleted.

use std::collections::HashSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// OpenStreetMap's standard tiles, at the one address its policy asks for.
pub const OPENSTREETMAP: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
/// Esri's World Imagery, Foxglove's satellite layer.
pub const SATELLITE: &str =
    "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}";
/// The deepest level the built-in layers are asked for; the panel enlarges past it.
pub const BUILT_IN_DEEPEST: u8 = 19;
/// The deepest level any layer is asked for, Foxglove's limit.
pub const DEEPEST: u8 = 24;
/// The most tile fetches at once, across every panel.
const MOST_FETCHING: usize = 4;
/// How long a tile is kept when the server does not say.
const DEFAULT_KEEP: Duration = Duration::from_secs(7 * 24 * 3600);
/// The longest a tile is waited for.
const FETCH_WAIT: Duration = Duration::from_secs(15);
/// The largest tile taken.
const MOST_TILE_BYTES: u64 = 4 << 20;
/// The most the folder of tiles holds before the oldest go.
const MOST_CACHE_BYTES: u64 = 512 << 20;
/// Writes between looks at how much the folder holds.
const WRITES_BETWEEN_PRUNES: u64 = 256;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What this app calls itself to tile servers: its name and version, nothing about the
/// person using it.
fn user_agent() -> String {
    format!(
        "Disrupt/{} (open-source desktop app for robot data)",
        env!("CARGO_PKG_VERSION")
    )
}

/// One tile a panel shows.
#[derive(Debug, Clone, Deserialize)]
pub struct TileAsk {
    /// Zoom level.
    pub z: u8,
    /// Column.
    pub x: u32,
    /// Row, from the top.
    pub y: u32,
    /// `map` (OpenStreetMap), `satellite` or `custom`, as Foxglove's `layer`.
    #[serde(default)]
    pub layer: Option<String>,
    /// The template of a custom layer, as Foxglove's `customTileUrl`.
    #[serde(default)]
    pub url: Option<String>,
}

/// Why a custom URL template cannot be used, as Foxglove checks one: only `{x}`, `{y}`
/// and `{z}`, over HTTP or HTTPS.
pub fn template_problem(template: &str) -> Option<String> {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        return Some("Give the custom layer a URL, such as https://…/{z}/{x}/{y}.png".into());
    }
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Some("A tile URL starts with https:// or http://".into());
    }
    let mut rest = trimmed;
    while let Some(open) = rest.find('{') {
        let after = &rest[open..];
        let Some(close) = after.find('}') else {
            return Some("A `{` in the tile URL is never closed".into());
        };
        let placeholder = &after[..=close];
        if !matches!(placeholder, "{x}" | "{y}" | "{z}") {
            return Some(format!(
                "The tile URL may hold only {{x}}, {{y}} and {{z}}, not {placeholder}"
            ));
        }
        rest = &after[close + 1..];
    }
    for needed in ["{x}", "{y}", "{z}"] {
        if !trimmed.contains(needed) {
            return Some(format!("The tile URL needs {needed}"));
        }
    }
    None
}

impl TileAsk {
    /// The template this tile is fetched by, and the deepest level it may be asked at.
    fn template(&self) -> Result<(String, u8), String> {
        match self.layer.as_deref().unwrap_or("map") {
            "map" => Ok((OPENSTREETMAP.to_string(), BUILT_IN_DEEPEST)),
            "satellite" => Ok((SATELLITE.to_string(), BUILT_IN_DEEPEST)),
            "custom" => {
                let template = self.url.as_deref().unwrap_or("").trim().to_string();
                match template_problem(&template) {
                    Some(problem) => Err(problem),
                    None => Ok((template, DEEPEST)),
                }
            }
            other => Err(format!("there is no tile layer `{other}`")),
        }
    }
}

/// The URL of tile `z/x/y` by `template`.
fn fill(template: &str, z: u8, x: u32, y: u32) -> String {
    template
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string())
}

/// FNV-1a, so each template's tiles have a folder of their own.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What is kept beside a tile's bytes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Header {
    /// Seconds since 1970 after which it is asked for again.
    expires: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    modified: Option<String>,
}

/// A tile as kept on disk.
struct Kept {
    header: Header,
    body: Vec<u8>,
}

fn read_kept(path: &Path) -> Option<Kept> {
    let bytes = std::fs::read(path).ok()?;
    let length = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let header: Header = serde_json::from_slice(bytes.get(4..4 + length)?).ok()?;
    let body = bytes.get(4 + length..)?.to_vec();
    (!body.is_empty()).then_some(Kept { header, body })
}

fn write_kept(path: &Path, kept: &Kept) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let header = serde_json::to_vec(&kept.header).map_err(std::io::Error::other)?;
    let length = u32::try_from(header.len()).map_err(std::io::Error::other)?;
    let partial = path.with_extension("partial");
    {
        let mut file = std::fs::File::create(&partial)?;
        file.write_all(&length.to_le_bytes())?;
        file.write_all(&header)?;
        file.write_all(&kept.body)?;
    }
    std::fs::rename(&partial, path)
}

/// How long the server says a tile may be kept: `max-age`, or the default when it says
/// nothing. `no-store` and `no-cache` keep it for no time, so it is asked for again,
/// conditionally, each time.
fn keep_for(cache_control: Option<&str>) -> Duration {
    let Some(value) = cache_control else {
        return DEFAULT_KEEP;
    };
    let mut keep = None;
    for directive in value.split(',') {
        let directive = directive.trim().to_ascii_lowercase();
        if directive == "no-store" || directive == "no-cache" {
            return Duration::ZERO;
        }
        if let Some(seconds) = directive.strip_prefix("max-age=")
            && let Ok(seconds) = seconds.trim_matches('"').parse::<u64>()
        {
            keep = Some(Duration::from_secs(seconds));
        }
    }
    keep.unwrap_or(DEFAULT_KEEP)
}

/// The folder tiles are kept in: `DISRUPT_TILES` when set (the browser flow keeps them
/// under `target/`), else `tiles` in the app's data folder, where its dashboards are.
fn default_folder() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("DISRUPT_TILES") {
        return Some(PathBuf::from(folder));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let data = if cfg!(target_os = "macos") {
        home.map(|home| home.join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|home| home.join(".local/share")))
    }?;
    Some(data.join("dev.disrupt.desktop").join("tiles"))
}

/// Map tiles, fetched and kept.
pub struct Tiles {
    folder: Option<PathBuf>,
    agent: ureq::Agent,
    /// Fetches running now.
    fetching: Mutex<usize>,
    freed: Condvar,
    /// Tiles being fetched now, so a second panel waits for the first fetch.
    pending: Mutex<HashSet<String>>,
    fetched: Condvar,
    writes: AtomicU64,
}

impl Default for Tiles {
    fn default() -> Self {
        Self::at(default_folder())
    }
}

impl Tiles {
    /// Tiles kept in `folder`, or only fetched when there is none.
    pub fn at(folder: Option<PathBuf>) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(FETCH_WAIT))
            .user_agent(user_agent())
            .build()
            .new_agent();
        Self {
            folder,
            agent,
            fetching: Mutex::new(0),
            freed: Condvar::new(),
            pending: Mutex::new(HashSet::new()),
            fetched: Condvar::new(),
            writes: AtomicU64::new(0),
        }
    }

    /// The image of the tile asked for, as the server sent it (PNG or JPEG): the copy
    /// kept while it has not expired, else fetched (conditionally, when a copy is kept),
    /// else the copy kept however old.
    pub fn get(&self, ask: &TileAsk) -> Result<Vec<u8>, String> {
        let (template, deepest) = ask.template()?;
        if ask.z > deepest {
            return Err(format!(
                "this layer has no tiles deeper than level {deepest}"
            ));
        }
        let side = 1u64 << ask.z;
        if u64::from(ask.x) >= side || u64::from(ask.y) >= side {
            return Err(format!("level {} has no tile {}/{}", ask.z, ask.x, ask.y));
        }
        let path = self.folder.as_ref().map(|folder| {
            folder
                .join(format!("{:016x}", hash(&template)))
                .join(ask.z.to_string())
                .join(ask.x.to_string())
                .join(ask.y.to_string())
        });
        let key = format!("{template} {} {} {}", ask.z, ask.x, ask.y);
        let fresh = |kept: &Option<Kept>| {
            kept.as_ref()
                .is_some_and(|kept| kept.header.expires > now_s())
        };
        let mut kept = path.as_deref().and_then(read_kept);
        if fresh(&kept) {
            return Ok(kept.map(|kept| kept.body).unwrap_or_default());
        }
        // One fetch per tile: another panel's fetch of it is waited for, then read.
        {
            let mut pending = lock(&self.pending);
            let mut waited = false;
            while pending.contains(&key) {
                waited = true;
                pending = self
                    .fetched
                    .wait(pending)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if waited {
                kept = path.as_deref().and_then(read_kept);
                if fresh(&kept) {
                    return Ok(kept.map(|kept| kept.body).unwrap_or_default());
                }
            }
            pending.insert(key.clone());
        }
        let result = self.fetch(&fill(&template, ask.z, ask.x, ask.y), path.as_deref(), kept);
        lock(&self.pending).remove(&key);
        self.fetched.notify_all();
        result
    }

    fn fetch(&self, url: &str, path: Option<&Path>, kept: Option<Kept>) -> Result<Vec<u8>, String> {
        {
            let mut fetching = lock(&self.fetching);
            while *fetching >= MOST_FETCHING {
                fetching = self
                    .freed
                    .wait(fetching)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            *fetching += 1;
        }
        let got = self.request(url, kept.as_ref());
        *lock(&self.fetching) -= 1;
        self.freed.notify_one();
        match got {
            Ok(Fetched::Changed(fresh)) => {
                if let Some(path) = path {
                    self.keep(path, &fresh);
                }
                Ok(fresh.body)
            }
            Ok(Fetched::Unchanged(header)) => {
                let Some(mut kept) = kept else {
                    return Err(format!("{url} said unchanged with nothing kept"));
                };
                kept.header.expires = header.expires;
                kept.header.etag = header.etag.or(kept.header.etag);
                kept.header.modified = header.modified.or(kept.header.modified);
                if let Some(path) = path {
                    self.keep(path, &kept);
                }
                Ok(kept.body)
            }
            // Offline, or the server refused: the copy kept is better than nothing.
            Err(why) => match kept {
                Some(kept) => Ok(kept.body),
                None => Err(why),
            },
        }
    }

    fn request(&self, url: &str, kept: Option<&Kept>) -> Result<Fetched, String> {
        let mut request = self.agent.get(url);
        if let Some(kept) = kept {
            if let Some(etag) = &kept.header.etag {
                request = request.header("If-None-Match", etag);
            }
            if let Some(modified) = &kept.header.modified {
                request = request.header("If-Modified-Since", modified);
            }
        }
        let mut response = request
            .call()
            .map_err(|e| format!("{url} could not be fetched: {e}"))?;
        let headers = response.headers();
        let text = |name: &str| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
        };
        let header = Header {
            expires: now_s() + keep_for(text("cache-control").as_deref()).as_secs(),
            etag: text("etag"),
            modified: text("last-modified"),
        };
        if response.status().as_u16() == 304 {
            return Ok(Fetched::Unchanged(header));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(MOST_TILE_BYTES)
            .read_to_vec()
            .map_err(|e| format!("{url} could not be read: {e}"))?;
        if body.is_empty() {
            return Err(format!("{url} sent no image"));
        }
        Ok(Fetched::Changed(Kept { header, body }))
    }

    fn keep(&self, path: &Path, kept: &Kept) {
        if let Err(error) = write_kept(path, kept) {
            tracing::debug!(%error, path = %path.display(), "a map tile was not kept");
            return;
        }
        let writes = self.writes.fetch_add(1, Ordering::Relaxed) + 1;
        if writes.is_multiple_of(WRITES_BETWEEN_PRUNES)
            && let Some(folder) = &self.folder
        {
            prune(folder, MOST_CACHE_BYTES);
        }
    }
}

enum Fetched {
    Changed(Kept),
    Unchanged(Header),
}

/// Deletes the oldest tiles under `folder` until it holds three quarters of `most`, once
/// it holds more than `most`.
fn prune(folder: &Path, most: u64) {
    let mut files = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                let modified = meta.modified().unwrap_or(UNIX_EPOCH);
                files.push((modified, meta.len(), entry.path()));
            }
        }
    }
    let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
    if total <= most {
        return;
    }
    files.sort_by_key(|(modified, _, _)| *modified);
    for (_, size, path) in files {
        if total <= most / 4 * 3 {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}
