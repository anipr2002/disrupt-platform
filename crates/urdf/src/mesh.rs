//! Where a mesh or texture a URDF names is to be fetched from, by the rules Foxglove's 3D
//! panel follows: `package://` through the connected Foxglove WebSocket server's
//! `fetchAsset` when it offers assets, else through `ROS_PACKAGE_PATH` on the desktop;
//! `file://` from disk; `http(s)://` as it is; a relative name against the URDF's own
//! location. This says what to fetch and how, in the order to try; it fetches nothing.

/// One way to fetch a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetch {
    /// Ask the connected Foxglove WebSocket server for this URI (`fetchAsset`). The server
    /// refuses a URI its `asset_uri_allowlist` does not match; foxglove_bridge allows
    /// `package://` meshes, textures and URDFs by default.
    Bridge {
        /// The URI, as the URDF wrote it once made absolute.
        uri: String,
    },
    /// Find the ROS package under one of these folders, as [`find_package`] does, and
    /// read this file in it.
    Package {
        /// The package's name, from its `package.xml`.
        package: String,
        /// The file's path inside the package, without a leading `/`.
        path: String,
        /// The folders of `ROS_PACKAGE_PATH`, in order.
        roots: Vec<String>,
    },
    /// Read this file from disk.
    File {
        /// Its path, percent-decoded.
        path: String,
    },
    /// Fetch this URL.
    Http {
        /// The URL.
        url: String,
    },
}

/// What is known about where a URDF came from and what can fetch for it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sources<'a> {
    /// The URDF's own URL (`file://`, `http(s)://` or `package://`), if it was loaded from
    /// one; a URDF from `/robot_description` has none, so relative names cannot be found.
    pub urdf_url: Option<&'a str>,
    /// Whether the connected Foxglove WebSocket server offers `assets`.
    pub bridge_assets: bool,
    /// `ROS_PACKAGE_PATH`, folders separated by `:`, on the desktop.
    pub ros_package_path: Option<&'a str>,
}

/// Why a file cannot be fetched.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    /// A relative name in a URDF with no location to resolve it against.
    #[error(
        "\"{0}\" is relative to the URDF, and this URDF came from a topic or parameter, which \
         has no location"
    )]
    NoBase(String),
    /// A scheme Foxglove does not fetch from.
    #[error("\"{0}\" uses a scheme that cannot be fetched; use package://, file:// or http(s)://")]
    Unsupported(String),
    /// A `package://` URI with neither a server that offers assets nor `ROS_PACKAGE_PATH`.
    #[error(
        "\"{0}\" names a ROS package, and neither the connection offers assets nor is \
         ROS_PACKAGE_PATH set"
    )]
    NoPackageSource(String),
    /// A `package://` URI with no package name.
    #[error("\"{0}\" names no package")]
    NoPackageName(String),
}

/// The ways to fetch `reference`, in the order to try them.
pub fn resolve(reference: &str, sources: &Sources) -> Result<Vec<Fetch>, ResolveError> {
    let absolute = if scheme(reference).is_some() {
        reference.to_owned()
    } else {
        let base = sources
            .urdf_url
            .ok_or_else(|| ResolveError::NoBase(reference.to_owned()))?;
        join(base, reference)
    };
    match scheme(&absolute).map(str::to_ascii_lowercase).as_deref() {
        Some("package") => {
            let rest = &absolute["package://".len().min(absolute.len())..];
            let (package, path) = rest.split_once('/').unwrap_or((rest, ""));
            if package.is_empty() {
                return Err(ResolveError::NoPackageName(absolute));
            }
            let mut ways = Vec::new();
            if sources.bridge_assets {
                ways.push(Fetch::Bridge {
                    uri: absolute.clone(),
                });
            }
            if let Some(roots) = sources.ros_package_path.filter(|r| !r.is_empty()) {
                ways.push(Fetch::Package {
                    package: package.to_owned(),
                    path: decode(path),
                    roots: roots
                        .split(':')
                        .filter(|r| !r.is_empty())
                        .map(str::to_owned)
                        .collect(),
                });
            }
            if ways.is_empty() {
                return Err(ResolveError::NoPackageSource(absolute));
            }
            Ok(ways)
        }
        Some("file") => {
            // file:///abs/path, or file://host/path with the host ignored.
            let rest = &absolute["file://".len().min(absolute.len())..];
            let path = if rest.starts_with('/') {
                rest
            } else {
                rest.find('/').map_or("", |i| &rest[i..])
            };
            Ok(vec![Fetch::File { path: decode(path) }])
        }
        Some("http" | "https") => Ok(vec![Fetch::Http { url: absolute }]),
        _ => Err(ResolveError::Unsupported(absolute)),
    }
}

/// The scheme of a URI, if it has one (`package`, `file`, `http`…).
fn scheme(uri: &str) -> Option<&str> {
    let (scheme, _) = uri.split_once("://")?;
    let valid = scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some(scheme)
}

/// `reference` resolved against `base`, as a browser's `new URL(reference, base)` does for
/// a path: an absolute path replaces the base's, a relative one replaces its last part, and
/// `.` and `..` are taken out.
fn join(base: &str, reference: &str) -> String {
    let (prefix, base_path) = match scheme(base) {
        Some(s) => {
            let after = &base[s.len() + 3..];
            let path_at = after.find('/').unwrap_or(after.len());
            (&base[..s.len() + 3 + path_at], &after[path_at..])
        }
        None => ("", base),
    };
    let base_path = base_path.split(['?', '#']).next().unwrap_or_default();
    let merged = if reference.starts_with('/') {
        reference.to_owned()
    } else {
        let dir = base_path.rfind('/').map_or("", |i| &base_path[..=i]);
        format!("{dir}{reference}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in merged.split('/') {
        match part {
            "." => {}
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            other => parts.push(other),
        }
    }
    let mut path = parts.join("/");
    if !path.starts_with('/') && !prefix.is_empty() {
        path.insert(0, '/');
    }
    format!("{prefix}{path}")
}

/// Percent-decodes a path; a `%` not followed by two hex digits is kept.
fn decode(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(Some(h)), Some(Some(l))) = (
                bytes.get(i + 1).map(|&b| hex(b)),
                bytes.get(i + 2).map(|&b| hex(b)),
            )
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What [`find_package`] needs from the disk, so that this crate does no I/O itself.
pub trait PackageFiles {
    /// The folders directly inside `dir`, as full paths.
    fn subfolders(&mut self, dir: &str) -> Vec<String>;
    /// The text of `dir/package.xml`, if there is one.
    fn package_xml(&mut self, dir: &str) -> Option<String>;
}

/// The folder of the ROS package named `package`, searched for as Foxglove's desktop app
/// does: each root in turn, its immediate folders first, then deeper, a folder matching
/// when its `package.xml` gives that `<name>`.
pub fn find_package(
    package: &str,
    roots: &[String],
    files: &mut impl PackageFiles,
) -> Option<String> {
    fn search(
        package: &str,
        dir: &str,
        files: &mut impl PackageFiles,
        depth: usize,
    ) -> Option<String> {
        if depth > 32 {
            return None;
        }
        let folders = files.subfolders(dir);
        for folder in &folders {
            if files
                .package_xml(folder)
                .is_some_and(|xml| package_name(&xml).as_deref() == Some(package))
            {
                return Some(folder.clone());
            }
        }
        folders
            .iter()
            .find_map(|folder| search(package, folder, files, depth + 1))
    }
    roots
        .iter()
        .find_map(|root| search(package, root, files, 0))
}

/// The `<name>` a `package.xml` gives.
pub fn package_name(package_xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(package_xml).ok()?;
    doc.root_element()
        .children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("name"))
        .and_then(|n| n.text())
        .map(|t| t.trim().to_owned())
}
