//! Pure domain types and version-selection logic for `rake sift` (Scoop cache
//! deduplication and archive syncing).
//!
//! Zero I/O — filesystem enumeration and file operations live in `rake-core`.

use std::cmp::Ordering;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// How the newest version of a package is transferred from `cache_dir` to `dest_dir`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SiftTransferMode {
    /// Move the newest archive to `dest_dir` and drop duplicates from `cache_dir`.
    #[default]
    Move,
    /// Keep the newest archive in `cache_dir` and copy it to `dest_dir`.
    Copy,
}

impl SiftTransferMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SiftTransferMode::Move => "move",
            SiftTransferMode::Copy => "copy",
        }
    }
}

impl std::fmt::Display for SiftTransferMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SiftTransferMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "move" => Ok(SiftTransferMode::Move),
            "copy" => Ok(SiftTransferMode::Copy),
            other => Err(format!(
                "invalid transfer mode '{other}' (use move or copy)"
            )),
        }
    }
}

/// Criterion used to choose the newest cached artifact for a package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SiftSelectBy {
    /// Compare parsed versions using Scoop's version ordering, breaking ties by mtime.
    #[default]
    Version,
    /// Compare modification timestamps (`ftLastWriteTime`), breaking ties by version.
    Mtime,
}

impl SiftSelectBy {
    pub fn as_str(self) -> &'static str {
        match self {
            SiftSelectBy::Version => "version",
            SiftSelectBy::Mtime => "mtime",
        }
    }
}

impl std::fmt::Display for SiftSelectBy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SiftSelectBy {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "version" => Ok(SiftSelectBy::Version),
            "mtime" => Ok(SiftSelectBy::Mtime),
            other => Err(format!(
                "invalid select_by value '{other}' (use version or mtime)"
            )),
        }
    }
}

/// A filesystem entry discovered in `cache_dir` or `dest_dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiftEntry {
    pub name: String,
    pub full_path: PathBuf,
    pub size: u64,
    pub last_write_time: u64,
    pub is_dir: bool,
}

/// A parsed Scoop cache artifact (`<package>#<version>#<hash>.<ext>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiftArtifact {
    pub package_key: String,
    pub version: String,
    pub entry: SiftEntry,
}

/// File extensions skipped when scanning cache/destination directories.
///
/// Includes partial download markers and Scoop's `.txt` URL sidecars so they
/// never compete with real archives during version selection.
const IGNORED_SUFFIXES: &[&str] = &[
    ".download",
    ".aria2",
    ".tmp",
    ".part",
    ".crdownload",
    ".txt",
];

/// Parse a [`SiftEntry`] into a [`SiftArtifact`] if it matches Scoop's cache naming scheme.
pub fn parse_artifact(entry: &SiftEntry) -> Option<SiftArtifact> {
    if entry.is_dir {
        return None;
    }

    let name_lower = entry.name.to_ascii_lowercase();
    if IGNORED_SUFFIXES.iter().any(|s| name_lower.ends_with(s)) {
        return None;
    }

    let mut parts = entry.name.splitn(3, '#');
    let package = parts.next()?.trim();
    let version = parts.next()?.trim();
    let rest = parts.next()?.trim();

    if package.is_empty() || version.is_empty() || rest.is_empty() {
        return None;
    }

    Some(SiftArtifact {
        package_key: package.to_ascii_lowercase(),
        version: version.to_owned(),
        entry: entry.clone(),
    })
}

/// Compare two artifacts of the same package according to `select_by`.
pub fn compare_artifacts(a: &SiftArtifact, b: &SiftArtifact, select_by: SiftSelectBy) -> Ordering {
    match select_by {
        SiftSelectBy::Version => crate::version::compare_versions(&a.version, &b.version)
            .then_with(|| a.entry.last_write_time.cmp(&b.entry.last_write_time))
            .then_with(|| {
                a.entry
                    .name
                    .to_ascii_lowercase()
                    .cmp(&b.entry.name.to_ascii_lowercase())
            }),
        SiftSelectBy::Mtime => a
            .entry
            .last_write_time
            .cmp(&b.entry.last_write_time)
            .then_with(|| crate::version::compare_versions(&a.version, &b.version))
            .then_with(|| {
                a.entry
                    .name
                    .to_ascii_lowercase()
                    .cmp(&b.entry.name.to_ascii_lowercase())
            }),
    }
}

/// Return `true` when two Scoop version strings represent the same version.
pub fn is_same_version(a: &str, b: &str) -> bool {
    crate::version::compare_versions(a, b) == Ordering::Equal
}

/// Return the index of the newest artifact in a non-empty slice.
pub fn pick_newest_index(items: &[SiftArtifact], select_by: SiftSelectBy) -> usize {
    let mut best = 0usize;
    for i in 1..items.len() {
        if compare_artifacts(&items[i], &items[best], select_by) == Ordering::Greater {
            best = i;
        }
    }
    best
}

/// Return the indices of every artifact matching the newest version in `items`.
///
/// Multi-URL Scoop manifests (such as `bun`, which downloads both `x64` and
/// `x64-baseline` archives under the same version with different URL hashes)
/// store multiple cache files for the same version; all of them must be kept.
#[allow(dead_code)]
pub fn newest_version_indices(items: &[SiftArtifact], select_by: SiftSelectBy) -> Vec<usize> {
    if items.is_empty() {
        return Vec::new();
    }
    let winner = &items[pick_newest_index(items, select_by)];
    items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| is_same_version(&item.version, &winner.version).then_some(i))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(name: &str, size: u64, mtime: u64) -> SiftEntry {
        SiftEntry {
            name: name.to_owned(),
            full_path: PathBuf::from(format!(r"C:\cache\{name}")),
            size,
            last_write_time: mtime,
            is_dir: false,
        }
    }

    #[test]
    fn skips_incomplete_downloads_and_txt_sidecars() {
        for suffix in [
            ".download",
            ".DOWNLOAD",
            ".aria2",
            ".tmp",
            ".part",
            ".crdownload",
            ".txt",
            ".TXT",
        ] {
            let name = format!("pdfcraft#0.23.2#ce042f2.zip{suffix}");
            assert!(
                parse_artifact(&make_entry(&name, 10, 1)).is_none(),
                "expected {name} to be ignored"
            );
        }
        assert!(parse_artifact(&make_entry("pdfcraft#0.23.2#ce042f2.zip", 10, 1)).is_some());
    }

    #[test]
    fn skips_dirs_and_malformed_names() {
        let mut dir = make_entry("tool#1.0.0#abc", 0, 1);
        dir.is_dir = true;
        assert!(parse_artifact(&dir).is_none());

        assert!(parse_artifact(&make_entry("plainfile.zip", 10, 1)).is_none());
        assert!(parse_artifact(&make_entry("tool#1.0.0", 10, 1)).is_none());
        assert!(parse_artifact(&make_entry("#1.0.0#abc.zip", 10, 1)).is_none());
        assert!(parse_artifact(&make_entry("tool##abc.zip", 10, 1)).is_none());
        assert!(parse_artifact(&make_entry("tool#1.0.0#", 10, 1)).is_none());
    }

    #[test]
    fn normalizes_package_key_case_insensitively() {
        let artifact = parse_artifact(&make_entry("VSCode#1.0.0#abc.zip", 10, 1)).unwrap();
        assert_eq!(artifact.package_key, "vscode");
    }

    #[test]
    fn compares_real_scoop_versions_and_prereleases() {
        let cmp = |a: &str, b: &str| {
            let x = parse_artifact(&make_entry(&format!("t#{a}#1.zip"), 1, 1)).unwrap();
            let y = parse_artifact(&make_entry(&format!("t#{b}#2.zip"), 1, 1)).unwrap();
            compare_artifacts(&x, &y, SiftSelectBy::Version)
        };

        assert_eq!(cmp("25.0.5-100000002.0", "25.0.5-8.0"), Ordering::Greater);
        assert_eq!(cmp("2026.12.06", "2026.10.26"), Ordering::Greater);
        assert_eq!(cmp("1.26b", "1.24b"), Ordering::Greater);
        assert_eq!(cmp("8.9.9.1", "8.9.9"), Ordering::Greater);
        assert_eq!(cmp("1.0.0", "1.0.0-beta"), Ordering::Greater);
    }

    #[test]
    fn mtime_breaks_version_tie_and_overrides_in_mtime_mode() {
        let a = parse_artifact(&make_entry("tool#1.0.0#aaa.zip", 100, 10)).unwrap();
        let b = parse_artifact(&make_entry("tool#1.0.0#bbb.zip", 100, 20)).unwrap();
        assert_eq!(pick_newest_index(&[a, b], SiftSelectBy::Version), 1);

        let older_ver_newer_mtime =
            parse_artifact(&make_entry("tool#1.0.0#aaa.zip", 100, 200)).unwrap();
        let newer_ver_older_mtime =
            parse_artifact(&make_entry("tool#2.0.0#bbb.zip", 100, 100)).unwrap();
        assert_eq!(
            pick_newest_index(
                &[older_ver_newer_mtime, newer_ver_older_mtime],
                SiftSelectBy::Mtime
            ),
            0
        );
    }

    #[test]
    fn newest_version_indices_keeps_all_files_of_latest_version() {
        let items = [
            parse_artifact(&make_entry("bun#1.4.0#111.zip", 10, 50)).unwrap(),
            parse_artifact(&make_entry("bun#1.4.0#222.zip", 10, 60)).unwrap(),
            parse_artifact(&make_entry("bun#1.5.0#aaa.zip", 10, 10)).unwrap(),
            parse_artifact(&make_entry("bun#1.5.0#bbb.zip", 10, 20)).unwrap(),
        ];
        assert_eq!(
            newest_version_indices(&items, SiftSelectBy::Version),
            vec![2, 3]
        );
        assert_eq!(
            newest_version_indices(&items, SiftSelectBy::Mtime),
            vec![0, 1]
        );
        assert!(newest_version_indices(&[], SiftSelectBy::Version).is_empty());
    }
}
