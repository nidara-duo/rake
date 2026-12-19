//! Scoop cache deduplication and archive syncing (`rake sift`).
//!
//! Ported natively from `scoopsift`, reusing Rake's Scoop version ordering,
//! `infra::fs` Win32 helpers, and structured reporting.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rake_domain::sift::{
    SiftArtifact, SiftEntry, SiftSelectBy, SiftTransferMode, compare_artifacts, parse_artifact,
    pick_newest_index,
};

use crate::Result;
use crate::infra::fs;

/// Options controlling a [`sift_cache`] run.
#[derive(Debug, Clone)]
pub struct SiftOptions {
    /// Source Scoop cache directory.
    pub cache_dir: PathBuf,
    /// Optional destination archive directory (`None` for `--cache-only`).
    pub dest_dir: Option<PathBuf>,
    /// Whether to move or copy the newest artifact to `dest_dir`.
    pub transfer_mode: SiftTransferMode,
    /// Criterion used to select the newest artifact per package.
    pub select_by: SiftSelectBy,
    /// Send deleted files to the Windows Recycle Bin instead of removing permanently.
    pub use_recycle_bin: bool,
    /// Deduplicate older versions inside `dest_dir` as well.
    pub dedupe_dest: bool,
    /// Preview actions without modifying the filesystem.
    pub dry_run: bool,
}

/// One action taken (or planned, in dry-run mode) during [`sift_cache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiftAction {
    DeletedCache {
        name: String,
        size: u64,
        recycled: bool,
    },
    DeletedDest {
        name: String,
        size: u64,
        recycled: bool,
    },
    Moved {
        name: String,
        size: u64,
    },
    Copied {
        name: String,
        size: u64,
    },
    RemovedDuplicateCache {
        name: String,
        size: u64,
        recycled: bool,
    },
    SkippedDestNewer {
        dest_name: String,
        cache_name: String,
    },
    Error {
        path: PathBuf,
        message: String,
    },
}

/// Summary counters for a [`sift_cache`] run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiftStats {
    pub cache_scanned: usize,
    pub dest_scanned: usize,
    pub cache_deleted: usize,
    pub dest_deleted: usize,
    pub copied: usize,
    pub moved: usize,
    pub skipped_same: usize,
    pub skipped_dest_newer: usize,
    pub freed_bytes: u64,
    pub errors: usize,
}

/// Complete outcome of a [`sift_cache`] run.
#[derive(Debug, Clone)]
pub struct SiftReport {
    pub cache_dir: PathBuf,
    pub dest_dir: Option<PathBuf>,
    pub transfer_mode: SiftTransferMode,
    pub dry_run: bool,
    pub actions: Vec<SiftAction>,
    pub stats: SiftStats,
}

fn normalized_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let no_verbatim = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let mut norm = no_verbatim.replace('/', "\\");
    while norm.len() > 3 && norm.ends_with('\\') {
        norm.pop();
    }
    norm.to_ascii_lowercase()
}

fn list_entries(dir: &Path) -> Result<Vec<SiftEntry>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let item = item?;
        let meta = item.metadata()?;
        entries.push(SiftEntry {
            name: item.file_name().to_string_lossy().into_owned(),
            full_path: item.path(),
            size: meta.file_size(),
            last_write_time: meta.last_write_time(),
            is_dir: meta.is_dir(),
        });
    }
    Ok(entries)
}

fn group_artifacts(entries: &[SiftEntry]) -> BTreeMap<String, Vec<SiftArtifact>> {
    let mut map: BTreeMap<String, Vec<SiftArtifact>> = BTreeMap::new();
    for entry in entries {
        if let Some(artifact) = parse_artifact(entry) {
            map.entry(artifact.package_key.clone())
                .or_default()
                .push(artifact);
        }
    }
    map
}

/// Remove a Scoop companion `.txt` URL sidecar alongside a cache archive, if present.
fn remove_sidecar_txt(archive_path: &Path, use_recycle_bin: bool) {
    let txt = archive_path.with_extension("txt");
    if txt.is_file() {
        let _ = fs::delete_file(&txt, use_recycle_bin);
    }
}

fn remove_dest_file(
    item: &SiftArtifact,
    use_recycle_bin: bool,
    dry_run: bool,
    actions: &mut Vec<SiftAction>,
    stats: &mut SiftStats,
) {
    actions.push(SiftAction::DeletedDest {
        name: item.entry.name.clone(),
        size: item.entry.size,
        recycled: use_recycle_bin,
    });
    if dry_run {
        stats.dest_deleted += 1;
        stats.freed_bytes += item.entry.size;
        return;
    }

    match fs::delete_file(&item.entry.full_path, use_recycle_bin) {
        Ok(()) => {
            remove_sidecar_txt(&item.entry.full_path, use_recycle_bin);
            stats.dest_deleted += 1;
            stats.freed_bytes += item.entry.size;
        }
        Err(e) => {
            actions.push(SiftAction::Error {
                path: item.entry.full_path.clone(),
                message: e.to_string(),
            });
            stats.errors += 1;
        }
    }
}

/// Deduplicate `options.cache_dir` and optionally sync the newest version of each
/// package into `options.dest_dir`.
pub fn sift_cache(options: &SiftOptions) -> Result<SiftReport> {
    if !options.cache_dir.is_dir() {
        return Err(crate::Error::Custom(format!(
            "cache directory not found: {}",
            options.cache_dir.display()
        )));
    }

    let cache_full = std::path::absolute(&options.cache_dir)?;
    let dest_full = match options.dest_dir.as_deref() {
        Some(dest) => {
            let abs = std::path::absolute(dest)?;
            if normalized_key(&cache_full) == normalized_key(&abs) {
                return Err(crate::Error::Custom(format!(
                    "cache_dir and dest_dir cannot point to the same directory: {}",
                    cache_full.display()
                )));
            }
            if !options.dry_run {
                fs::ensure_dir(&abs)?;
            }
            Some(abs)
        }
        None => None,
    };

    let mut actions = Vec::new();
    let mut stats = SiftStats::default();

    let cache_entries = list_entries(&cache_full)?;
    let cache_groups = group_artifacts(&cache_entries);
    stats.cache_scanned = cache_groups.values().map(Vec::len).sum();

    let mut dest_groups = match dest_full.as_deref() {
        Some(dest) if dest.is_dir() => {
            let entries = list_entries(dest)?;
            group_artifacts(&entries)
        }
        _ => BTreeMap::new(),
    };
    stats.dest_scanned = dest_groups.values().map(Vec::len).sum();

    // 1. Deduplicate cache_dir and optionally sync newest artifact per package to dest_dir.
    for (pkg, items) in &cache_groups {
        let newest_idx = pick_newest_index(items, options.select_by);
        let newest = &items[newest_idx];

        for (i, item) in items.iter().enumerate() {
            if i == newest_idx {
                continue;
            }
            actions.push(SiftAction::DeletedCache {
                name: item.entry.name.clone(),
                size: item.entry.size,
                recycled: options.use_recycle_bin,
            });
            if options.dry_run {
                stats.cache_deleted += 1;
                stats.freed_bytes += item.entry.size;
            } else {
                match fs::delete_file(&item.entry.full_path, options.use_recycle_bin) {
                    Ok(()) => {
                        remove_sidecar_txt(&item.entry.full_path, options.use_recycle_bin);
                        stats.cache_deleted += 1;
                        stats.freed_bytes += item.entry.size;
                    }
                    Err(e) => {
                        actions.push(SiftAction::Error {
                            path: item.entry.full_path.clone(),
                            message: e.to_string(),
                        });
                        stats.errors += 1;
                    }
                }
            }
        }

        let Some(ref dest_root) = dest_full else {
            continue;
        };

        let dest_items = dest_groups.remove(pkg).unwrap_or_default();
        let dest_newest = (!dest_items.is_empty())
            .then(|| &dest_items[pick_newest_index(&dest_items, options.select_by)]);

        // Never downgrade a strictly newer version already present in dest_dir.
        if let Some(dn) = dest_newest
            && !(dn.entry.name.eq_ignore_ascii_case(&newest.entry.name)
                && dn.entry.size == newest.entry.size)
            && compare_artifacts(dn, newest, options.select_by) == Ordering::Greater
        {
            actions.push(SiftAction::SkippedDestNewer {
                dest_name: dn.entry.name.clone(),
                cache_name: newest.entry.name.clone(),
            });
            stats.skipped_dest_newer += 1;

            if options.dedupe_dest {
                for d in &dest_items {
                    if d.entry.name.eq_ignore_ascii_case(&dn.entry.name) {
                        continue;
                    }
                    remove_dest_file(
                        d,
                        options.use_recycle_bin,
                        options.dry_run,
                        &mut actions,
                        &mut stats,
                    );
                }
            }
            continue;
        }

        let target_path = dest_root.join(&newest.entry.name);
        let already_same = dest_items.iter().any(|d| {
            d.entry.name.eq_ignore_ascii_case(&newest.entry.name)
                && d.entry.size == newest.entry.size
        });

        let mut transfer_ok = true;
        if already_same {
            stats.skipped_same += 1;
            if options.transfer_mode == SiftTransferMode::Move {
                actions.push(SiftAction::RemovedDuplicateCache {
                    name: newest.entry.name.clone(),
                    size: newest.entry.size,
                    recycled: options.use_recycle_bin,
                });
                if options.dry_run {
                    stats.cache_deleted += 1;
                    stats.freed_bytes += newest.entry.size;
                } else {
                    match fs::delete_file(&newest.entry.full_path, options.use_recycle_bin) {
                        Ok(()) => {
                            remove_sidecar_txt(&newest.entry.full_path, options.use_recycle_bin);
                            stats.cache_deleted += 1;
                            stats.freed_bytes += newest.entry.size;
                        }
                        Err(e) => {
                            actions.push(SiftAction::Error {
                                path: newest.entry.full_path.clone(),
                                message: e.to_string(),
                            });
                            stats.errors += 1;
                        }
                    }
                }
            }
        } else {
            match options.transfer_mode {
                SiftTransferMode::Copy => {
                    actions.push(SiftAction::Copied {
                        name: newest.entry.name.clone(),
                        size: newest.entry.size,
                    });
                    if options.dry_run {
                        stats.copied += 1;
                    } else {
                        match std::fs::copy(&newest.entry.full_path, &target_path) {
                            Ok(_) => stats.copied += 1,
                            Err(e) => {
                                actions.push(SiftAction::Error {
                                    path: newest.entry.full_path.clone(),
                                    message: e.to_string(),
                                });
                                stats.errors += 1;
                                transfer_ok = false;
                            }
                        }
                    }
                }
                SiftTransferMode::Move => {
                    actions.push(SiftAction::Moved {
                        name: newest.entry.name.clone(),
                        size: newest.entry.size,
                    });
                    if options.dry_run {
                        stats.moved += 1;
                    } else {
                        match fs::move_file_replace(&newest.entry.full_path, &target_path) {
                            Ok(()) => {
                                remove_sidecar_txt(&newest.entry.full_path, false);
                                stats.moved += 1;
                            }
                            Err(e) => {
                                actions.push(SiftAction::Error {
                                    path: newest.entry.full_path.clone(),
                                    message: e.to_string(),
                                });
                                stats.errors += 1;
                                transfer_ok = false;
                            }
                        }
                    }
                }
            }
        }

        if options.dedupe_dest && transfer_ok {
            for d in &dest_items {
                if d.entry.name.eq_ignore_ascii_case(&newest.entry.name) {
                    continue;
                }
                remove_dest_file(
                    d,
                    options.use_recycle_bin,
                    options.dry_run,
                    &mut actions,
                    &mut stats,
                );
            }
        }
    }

    // 2. Deduplicate packages that exist only inside dest_dir.
    if dest_full.is_some() && options.dedupe_dest {
        for items in dest_groups.values() {
            if items.len() <= 1 {
                continue;
            }
            let newest_idx = pick_newest_index(items, options.select_by);
            for (i, d) in items.iter().enumerate() {
                if i == newest_idx {
                    continue;
                }
                remove_dest_file(
                    d,
                    options.use_recycle_bin,
                    options.dry_run,
                    &mut actions,
                    &mut stats,
                );
            }
        }
    }

    Ok(SiftReport {
        cache_dir: cache_full,
        dest_dir: dest_full,
        transfer_mode: options.transfer_mode,
        dry_run: options.dry_run,
        actions,
        stats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sandbox {
        _tmp: tempfile::TempDir,
        cache: PathBuf,
        dest: PathBuf,
    }

    impl Sandbox {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let cache = tmp.path().join("cache");
            let dest = tmp.path().join("dest");
            std::fs::create_dir_all(&cache).unwrap();
            std::fs::create_dir_all(&dest).unwrap();
            Self {
                _tmp: tmp,
                cache,
                dest,
            }
        }

        fn write_cache(&self, name: &str, body: &str) {
            std::fs::write(self.cache.join(name), body).unwrap();
        }

        fn write_dest(&self, name: &str, body: &str) {
            std::fs::write(self.dest.join(name), body).unwrap();
        }

        fn opts(&self, mode: SiftTransferMode, dry_run: bool) -> SiftOptions {
            SiftOptions {
                cache_dir: self.cache.clone(),
                dest_dir: Some(self.dest.clone()),
                transfer_mode: mode,
                select_by: SiftSelectBy::Version,
                use_recycle_bin: false,
                dedupe_dest: true,
                dry_run,
            }
        }
    }

    #[test]
    fn move_mode_deduplicates_cache_and_dest_and_skips_incomplete() {
        let sb = Sandbox::new();
        sb.write_cache("app#1.0.0#aaa.zip", "old");
        sb.write_cache("app#2.0.0#bbb.zip", "new");
        sb.write_cache("app#2.1.0#ccc.zip.download", "part");
        sb.write_cache("same#1.0.0#111.zip", "identical");

        sb.write_dest("app#0.9.0#000.zip", "ancient");
        sb.write_dest("same#1.0.0#111.zip", "identical");
        sb.write_dest("onlydest#1.0.0#a.zip", "olddest");
        sb.write_dest("onlydest#1.2.0#b.zip", "newdest");

        let report = sift_cache(&sb.opts(SiftTransferMode::Move, false)).unwrap();

        assert_eq!(report.stats.errors, 0);
        assert_eq!(report.stats.cache_scanned, 3);
        assert_eq!(report.stats.dest_scanned, 4);
        assert_eq!(report.stats.moved, 1);
        assert_eq!(report.stats.skipped_same, 1);
        assert_eq!(report.stats.cache_deleted, 2);
        assert_eq!(report.stats.dest_deleted, 2);

        assert!(!sb.cache.join("app#1.0.0#aaa.zip").exists());
        assert!(!sb.cache.join("app#2.0.0#bbb.zip").exists());
        assert!(!sb.cache.join("same#1.0.0#111.zip").exists());
        assert!(sb.cache.join("app#2.1.0#ccc.zip.download").exists());

        assert!(sb.dest.join("app#2.0.0#bbb.zip").exists());
        assert!(!sb.dest.join("app#0.9.0#000.zip").exists());
        assert!(sb.dest.join("same#1.0.0#111.zip").exists());
        assert!(!sb.dest.join("onlydest#1.0.0#a.zip").exists());
        assert!(sb.dest.join("onlydest#1.2.0#b.zip").exists());
    }

    #[test]
    fn copy_mode_keeps_newest_in_cache() {
        let sb = Sandbox::new();
        sb.write_cache("app#1.0.0#aaa.zip", "old");
        sb.write_cache("app#2.0.0#bbb.zip", "new");
        sb.write_cache("same#1.0.0#111.zip", "identical");

        sb.write_dest("app#1.5.0#mid.zip", "mid");
        sb.write_dest("same#1.0.0#111.zip", "identical");

        let report = sift_cache(&sb.opts(SiftTransferMode::Copy, false)).unwrap();

        assert_eq!(report.stats.errors, 0);
        assert_eq!(report.stats.copied, 1);
        assert_eq!(report.stats.moved, 0);
        assert_eq!(report.stats.skipped_same, 1);
        assert_eq!(report.stats.cache_deleted, 1);
        assert_eq!(report.stats.dest_deleted, 1);

        assert!(!sb.cache.join("app#1.0.0#aaa.zip").exists());
        assert!(sb.cache.join("app#2.0.0#bbb.zip").exists());
        assert!(sb.cache.join("same#1.0.0#111.zip").exists());

        assert!(sb.dest.join("app#2.0.0#bbb.zip").exists());
        assert!(!sb.dest.join("app#1.5.0#mid.zip").exists());
        assert!(sb.dest.join("same#1.0.0#111.zip").exists());
    }

    #[test]
    fn does_not_overwrite_newer_version_in_dest() {
        let sb = Sandbox::new();
        sb.write_cache("app#1.0.0#aaa.zip", "older");
        sb.write_dest("app#2.0.0#bbb.zip", "newer");
        sb.write_dest("app#0.5.0#old.zip", "oldest");

        let report = sift_cache(&sb.opts(SiftTransferMode::Move, false)).unwrap();

        assert_eq!(report.stats.errors, 0);
        assert_eq!(report.stats.skipped_dest_newer, 1);
        assert_eq!(report.stats.moved, 0);
        assert_eq!(report.stats.dest_deleted, 1);

        assert!(sb.cache.join("app#1.0.0#aaa.zip").exists());
        assert!(sb.dest.join("app#2.0.0#bbb.zip").exists());
        assert!(!sb.dest.join("app#0.5.0#old.zip").exists());
    }

    #[test]
    fn dry_run_leaves_filesystem_unchanged() {
        let sb = Sandbox::new();
        sb.write_cache("app#1.0.0#aaa.zip", "old");
        sb.write_cache("app#2.0.0#bbb.zip", "new");
        sb.write_dest("app#0.9.0#000.zip", "ancient");

        let report = sift_cache(&sb.opts(SiftTransferMode::Move, true)).unwrap();

        assert_eq!(report.stats.cache_deleted, 1);
        assert_eq!(report.stats.dest_deleted, 1);
        assert_eq!(report.stats.moved, 1);
        assert_eq!(report.stats.errors, 0);

        assert!(sb.cache.join("app#1.0.0#aaa.zip").exists());
        assert!(sb.cache.join("app#2.0.0#bbb.zip").exists());
        assert!(sb.dest.join("app#0.9.0#000.zip").exists());
        assert!(!sb.dest.join("app#2.0.0#bbb.zip").exists());
    }

    #[test]
    fn rejects_identical_cache_and_dest_dirs() {
        let sb = Sandbox::new();
        let other = PathBuf::from(
            sb.cache
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_uppercase(),
        );
        let opts = SiftOptions {
            cache_dir: sb.cache.clone(),
            dest_dir: Some(other),
            transfer_mode: SiftTransferMode::Move,
            select_by: SiftSelectBy::Version,
            use_recycle_bin: false,
            dedupe_dest: true,
            dry_run: false,
        };
        assert!(sift_cache(&opts).is_err());
    }

    #[test]
    fn cache_only_mode_deduplicates_cache_without_dest() {
        let sb = Sandbox::new();
        sb.write_cache("app#1.0.0#aaa.zip", "old");
        sb.write_cache("app#2.0.0#bbb.zip", "new");

        let opts = SiftOptions {
            cache_dir: sb.cache.clone(),
            dest_dir: None,
            transfer_mode: SiftTransferMode::Move,
            select_by: SiftSelectBy::Version,
            use_recycle_bin: false,
            dedupe_dest: true,
            dry_run: false,
        };
        let report = sift_cache(&opts).unwrap();

        assert_eq!(report.stats.cache_scanned, 2);
        assert_eq!(report.stats.cache_deleted, 1);
        assert_eq!(report.stats.moved, 0);
        assert_eq!(report.stats.copied, 0);
        assert!(!sb.cache.join("app#1.0.0#aaa.zip").exists());
        assert!(sb.cache.join("app#2.0.0#bbb.zip").exists());
    }

    #[test]
    fn ignores_and_cleans_scoop_txt_sidecars() {
        let sb = Sandbox::new();
        sb.write_cache("app#1.0.0#aaa.zip", "old");
        sb.write_cache("app#1.0.0#aaa.txt", "https://example.invalid/old.zip");
        sb.write_cache("app#2.0.0#bbb.zip", "new");
        sb.write_cache("app#2.0.0#bbb.txt", "https://example.invalid/new.zip");

        let report = sift_cache(&sb.opts(SiftTransferMode::Move, false)).unwrap();

        assert_eq!(report.stats.cache_scanned, 2);
        assert_eq!(report.stats.moved, 1);
        assert_eq!(report.stats.cache_deleted, 1);
        assert!(!sb.cache.join("app#1.0.0#aaa.txt").exists());
        assert!(!sb.cache.join("app#2.0.0#bbb.txt").exists());
        assert!(sb.dest.join("app#2.0.0#bbb.zip").exists());
    }
}
