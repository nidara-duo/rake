//! Fast per-bucket cached and parallel search for `rake search`.
//!
//! Two things made the naive scan slow on large Scoop buckets (e.g. `extras` with
//! 2,500+ manifests):
//! 1. It read and parsed full 30-field `Manifest` JSONs sequentially inside each bucket
//!    so `extras` bottlenecked on a single CPU core.
//! 2. Every search re-read thousands of files from disk even when no bucket changed.
//!
//! This module caches a compact, tab-separated per-bucket index under
//! `%LOCALAPPDATA%\rake\search-index\` (actually `dirs::cache_dir()/rake/search-index`),
//! invalidated by a pure-Rust fingerprint of `.git/HEAD` OID + `.git/index` mtime +
//! `bucket/` directory mtime. Non-git buckets are never cached and always scan live in
//! parallel across every manifest path using lightweight `SearchManifest` parsing and
//! `regex::bytes::Regex` prefiltering.

use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rake_domain::one_or_many::OneOrMany;
use rayon::prelude::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::Result;
use crate::bucket::Bucket;
use crate::infra::fs;
use crate::operations::query::SearchMatch;
use crate::session::Session;

const INDEX_VERSION: &str = "v1";
const BIN_SEP: char = '\x1e';
const ALIAS_SEP: char = '\x1d';

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Deserialize)]
struct SearchManifest {
    version: Option<String>,
    description: Option<String>,
    bin: Option<OneOrMany<OneOrMany<String>>>,
    architecture: Option<SearchArchitecture>,
}

#[derive(Debug, Deserialize)]
struct SearchArchitecture {
    #[serde(rename = "64bit")]
    amd64: Option<SearchArchSpec>,
    #[serde(rename = "32bit")]
    ia32: Option<SearchArchSpec>,
    #[serde(rename = "arm64")]
    aarch64: Option<SearchArchSpec>,
}

#[derive(Debug, Deserialize)]
struct SearchArchSpec {
    bin: Option<OneOrMany<OneOrMany<String>>>,
}

enum QueryMatcher {
    Exact {
        lower: String,
        bytes_re: regex::bytes::Regex,
    },
    Regex {
        text_re: regex::Regex,
        bytes_re: regex::bytes::Regex,
    },
}

impl QueryMatcher {
    fn is_match(&self, text: &str) -> bool {
        match self {
            QueryMatcher::Exact { lower, .. } => text.eq_ignore_ascii_case(lower),
            QueryMatcher::Regex { text_re, .. } => text_re.is_match(text),
        }
    }

    fn prefilter_bytes(&self, raw: &[u8]) -> bool {
        match self {
            QueryMatcher::Exact { bytes_re, .. } | QueryMatcher::Regex { bytes_re, .. } => {
                bytes_re.is_match(raw)
            }
        }
    }
}

fn compile_matchers(queries: &[String], explicit: bool) -> Result<Vec<QueryMatcher>> {
    queries
        .iter()
        .map(|q| {
            if explicit {
                let escaped = regex::escape(q);
                let bytes_re = regex::bytes::RegexBuilder::new(&escaped)
                    .case_insensitive(true)
                    .build()
                    .map_err(|e| crate::Error::Custom(format!("invalid query '{q}': {e}")))?;
                Ok(QueryMatcher::Exact {
                    lower: q.to_ascii_lowercase(),
                    bytes_re,
                })
            } else {
                let text_re = regex::RegexBuilder::new(q)
                    .case_insensitive(true)
                    .build()
                    .map_err(|e| crate::Error::Custom(format!("invalid regex '{q}': {e}")))?;
                let bytes_re = regex::bytes::RegexBuilder::new(q)
                    .case_insensitive(true)
                    .build()
                    .map_err(|e| crate::Error::Custom(format!("invalid regex '{q}': {e}")))?;
                Ok(QueryMatcher::Regex { text_re, bytes_re })
            }
        })
        .collect()
}

fn default_index_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("rake").join("search-index"))
}

fn sanitize_field(raw: &str) -> String {
    raw.chars().map(|c| if c < ' ' { ' ' } else { c }).collect()
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

fn resolve_git_ref_oid(git_dir: &Path, refname: &str) -> Option<String> {
    let loose = git_dir.join(refname);
    if let Ok(content) = std::fs::read_to_string(loose) {
        let oid = content.trim();
        if oid.len() >= 40 && oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(oid.to_owned());
        }
    }

    let packed = std::fs::read_to_string(git_dir.join("packed-refs")).ok()?;
    for line in packed.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        if let Some((oid, name)) = line.split_once(' ')
            && name.trim() == refname
            && oid.len() >= 40
            && oid.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(oid.to_owned());
        }
    }

    None
}

fn bucket_git_fingerprint(bucket_path: &Path, manifest_dir: &Path) -> Option<String> {
    let git_dir = bucket_path.join(".git");
    if !git_dir.is_dir() {
        return None;
    }

    let head_raw = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head_raw.trim();
    let oid = if let Some(refname) = head.strip_prefix("ref:") {
        resolve_git_ref_oid(&git_dir, refname.trim())?
    } else if head.len() >= 40 && head.bytes().all(|b| b.is_ascii_hexdigit()) {
        head.to_owned()
    } else {
        return None;
    };

    let index_mtime = std::fs::metadata(git_dir.join("index"))
        .map(|m| m.last_write_time())
        .unwrap_or(0);
    let dir_mtime = std::fs::metadata(manifest_dir)
        .map(|m| m.last_write_time())
        .unwrap_or(0);

    Some(format!("{oid}:{index_mtime}:{dir_mtime}"))
}

fn index_file_path(index_dir: &Path, root_path: &Path, bucket_name: &str) -> PathBuf {
    let root_norm = root_path
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    let digest = Sha256::digest(root_norm.as_bytes());
    let root_hash: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    let safe_bucket: String = bucket_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    index_dir.join(format!("{root_hash}-{safe_bucket}.idx"))
}

fn extract_bins(manifest: &SearchManifest) -> Vec<(String, Option<String>)> {
    let mut bins = Vec::new();
    let mut seen = HashSet::new();

    let mut push_spec = |bin: &OneOrMany<OneOrMany<String>>| {
        for item in bin.iter() {
            let parts: Vec<&String> = item.iter().collect();
            let Some(first) = parts.first() else {
                continue;
            };
            let leaf = Path::new(first.as_str())
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(first.as_str());
            let alias = parts
                .get(1)
                .map(|s| sanitize_field(s.as_str()))
                .filter(|s| !s.is_empty());
            let leaf_clean = sanitize_field(leaf);
            let key = (
                leaf_clean.to_ascii_lowercase(),
                alias.as_deref().map(str::to_ascii_lowercase),
            );
            if seen.insert(key) {
                bins.push((leaf_clean, alias));
            }
        }
    };

    if let Some(ref bin) = manifest.bin {
        push_spec(bin);
    }
    if let Some(ref arch_map) = manifest.architecture {
        for spec in [&arch_map.amd64, &arch_map.ia32, &arch_map.aarch64]
            .into_iter()
            .flatten()
        {
            if let Some(ref bin) = spec.bin {
                push_spec(bin);
            }
        }
    }

    bins
}

fn encode_bins(bins: &[(String, Option<String>)]) -> String {
    let mut out = String::new();
    for (idx, (leaf, alias)) in bins.iter().enumerate() {
        if idx > 0 {
            out.push(BIN_SEP);
        }
        out.push_str(leaf);
        if let Some(alias) = alias {
            out.push(ALIAS_SEP);
            out.push_str(alias);
        }
    }
    out
}

fn match_bins_encoded(bins_raw: &str, matchers: &[QueryMatcher]) -> Vec<String> {
    if bins_raw.is_empty() {
        return Vec::new();
    }

    let mut matched = Vec::new();
    let mut seen = HashSet::new();

    for entry in bins_raw.split(BIN_SEP) {
        if entry.is_empty() {
            continue;
        }
        let (leaf, alias) = match entry.split_once(ALIAS_SEP) {
            Some((l, a)) => (l, Some(a)),
            None => (entry, None),
        };
        let stem = Path::new(leaf)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(leaf);

        let exe_matches = matchers.iter().any(|m| m.is_match(stem));
        let alias_matches = alias.is_some_and(|a| matchers.iter().any(|m| m.is_match(a)));

        if exe_matches && seen.insert(leaf.to_ascii_lowercase()) {
            matched.push(leaf.to_owned());
        } else if alias_matches
            && let Some(a) = alias
            && seen.insert(a.to_ascii_lowercase())
        {
            matched.push(a.to_owned());
        }
    }

    matched
}

fn match_index_buffer(
    buf: &str,
    bucket_name: &str,
    matchers: &[QueryMatcher],
    with_description: bool,
) -> Vec<SearchMatch> {
    let mut out = Vec::new();
    let mut lines = buf.lines();
    // Skip version/fingerprint header line.
    let _ = lines.next();

    for line in lines {
        let mut fields = line.splitn(4, '\t');
        let Some(name) = fields.next() else {
            continue;
        };
        let version = fields.next().unwrap_or("");
        let bins_raw = fields.next().unwrap_or("");
        let desc = fields.next().unwrap_or("");

        if matchers.is_empty() || matchers.iter().any(|m| m.is_match(name)) {
            out.push(SearchMatch {
                name: name.to_owned(),
                version: version.to_owned(),
                bucket: bucket_name.to_owned(),
                matched_bins: Vec::new(),
            });
            continue;
        }

        let matched_bins = match_bins_encoded(bins_raw, matchers);
        let desc_matched = with_description && matchers.iter().any(|m| m.is_match(desc));
        if !matched_bins.is_empty() || desc_matched {
            out.push(SearchMatch {
                name: name.to_owned(),
                version: version.to_owned(),
                bucket: bucket_name.to_owned(),
                matched_bins,
            });
        }
    }

    out
}

fn build_bucket_index(bucket: &Bucket, fingerprint: &str) -> String {
    let manifest_paths = bucket.manifest_paths();
    let mut entries: Vec<(String, String, String, String)> = manifest_paths
        .into_par_iter()
        .filter_map(|path| {
            let name = path.file_stem()?.to_string_lossy();
            let raw = std::fs::read(&path).ok()?;
            let manifest: SearchManifest = serde_json::from_slice(strip_bom(&raw)).ok()?;
            let name_clean = sanitize_field(&name);
            let version = sanitize_field(manifest.version.as_deref().unwrap_or(""));
            let bins = encode_bins(&extract_bins(&manifest));
            let desc = sanitize_field(manifest.description.as_deref().unwrap_or(""));
            Some((name_clean, version, bins, desc))
        })
        .collect();

    entries.sort_by_key(|a| a.0.to_ascii_lowercase());

    let mut buf = String::with_capacity(fingerprint.len() + entries.len() * 80 + 16);
    buf.push_str(INDEX_VERSION);
    buf.push('\t');
    buf.push_str(fingerprint);
    buf.push('\n');
    for (name, version, bins, desc) in entries {
        buf.push_str(&name);
        buf.push('\t');
        buf.push_str(&version);
        buf.push('\t');
        buf.push_str(&bins);
        buf.push('\t');
        buf.push_str(&desc);
        buf.push('\n');
    }
    buf
}

fn write_index_atomic(idx_path: &Path, content: &str) {
    let Some(parent) = idx_path.parent() else {
        return;
    };
    if fs::ensure_dir(parent).is_err() {
        return;
    }
    let counter = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.tmp.{}.{counter}",
        idx_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("idx"),
        std::process::id()
    );
    let tmp_path = parent.join(tmp_name);
    if std::fs::write(&tmp_path, content).is_ok() {
        if fs::move_file_replace(&tmp_path, idx_path).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
    } else {
        let _ = std::fs::remove_file(&tmp_path);
    }
}

fn search_bucket_live(
    bucket: &Bucket,
    bucket_name: &str,
    matchers: &[QueryMatcher],
    with_description: bool,
) -> Vec<SearchMatch> {
    let bin_key_re = regex::bytes::Regex::new(r#""bin""#).expect("valid literal regex");
    let manifest_paths = bucket.manifest_paths();

    manifest_paths
        .into_par_iter()
        .filter_map(|manifest_path| {
            let file_stem = manifest_path.file_stem()?.to_string_lossy().into_owned();
            let name_matched =
                matchers.is_empty() || matchers.iter().any(|m| m.is_match(&file_stem));

            let raw = std::fs::read(&manifest_path).ok()?;
            let bytes = strip_bom(&raw);

            if !name_matched {
                if !with_description && !bin_key_re.is_match(bytes) {
                    return None;
                }
                if !matchers.iter().any(|m| m.prefilter_bytes(bytes)) {
                    return None;
                }
            }

            let manifest: SearchManifest = serde_json::from_slice(bytes).ok()?;
            let version = manifest.version.clone().unwrap_or_default();

            if matchers.is_empty() || name_matched {
                return Some(SearchMatch {
                    name: file_stem,
                    version,
                    bucket: bucket_name.to_owned(),
                    matched_bins: Vec::new(),
                });
            }

            let bins_encoded = encode_bins(&extract_bins(&manifest));
            let matched_bins = match_bins_encoded(&bins_encoded, matchers);
            let desc_matched = with_description
                && manifest
                    .description
                    .as_deref()
                    .is_some_and(|desc| matchers.iter().any(|m| m.is_match(desc)));

            if matched_bins.is_empty() && !desc_matched {
                return None;
            }

            Some(SearchMatch {
                name: file_stem,
                version,
                bucket: bucket_name.to_owned(),
                matched_bins,
            })
        })
        .collect()
}

pub(crate) fn search_synced(
    session: &Session,
    queries: &[String],
    explicit: bool,
    with_description: bool,
) -> Result<Vec<SearchMatch>> {
    let idx_dir = default_index_dir();
    search_synced_with_cache(
        session,
        queries,
        explicit,
        with_description,
        idx_dir.as_deref(),
    )
}

pub(crate) fn search_synced_with_cache(
    session: &Session,
    queries: &[String],
    explicit: bool,
    with_description: bool,
    index_dir: Option<&Path>,
) -> Result<Vec<SearchMatch>> {
    let _guard = session.read_lock()?;
    let matchers = compile_matchers(queries, explicit)?;

    let Some(root_path) = session.config().root_path.as_deref() else {
        return Ok(Vec::new());
    };
    let buckets_dir = root_path.join("buckets");
    if !buckets_dir.exists() {
        return Ok(Vec::new());
    }

    let buckets: Vec<_> = std::fs::read_dir(&buckets_dir)
        .map_err(crate::Error::Io)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .collect();

    let mut matches: Vec<SearchMatch> = buckets
        .into_par_iter()
        .flat_map(|entry| {
            let bucket_name = entry.file_name().to_string_lossy().into_owned();
            let bucket = match Bucket::from(&entry.path()) {
                Ok(b) => b,
                Err(_) => return Vec::new(),
            };

            if let Some(dir) = index_dir {
                let manifest_dir = bucket.manifest_dir();
                if let Some(fingerprint) = bucket_git_fingerprint(bucket.path(), &manifest_dir) {
                    let expected_header = format!("{INDEX_VERSION}\t{fingerprint}");
                    let idx_path = index_file_path(dir, root_path, &bucket_name);

                    if let Ok(cached) = std::fs::read_to_string(&idx_path)
                        && cached.lines().next() == Some(expected_header.as_str())
                    {
                        return match_index_buffer(
                            &cached,
                            &bucket_name,
                            &matchers,
                            with_description,
                        );
                    }

                    let rebuilt = build_bucket_index(&bucket, &fingerprint);
                    write_index_atomic(&idx_path, &rebuilt);
                    return match_index_buffer(&rebuilt, &bucket_name, &matchers, with_description);
                }
            }

            search_bucket_live(&bucket, &bucket_name, &matchers, with_description)
        })
        .collect();

    matches.sort_by(|a, b| {
        a.bucket.cmp(&b.bucket).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });

    Ok(matches)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rake_domain::config::Config;
    use tempfile::tempdir;

    fn make_session(root: PathBuf) -> Session {
        let (session, _) = Session::from_config_recording_env(Config {
            root_path: Some(root),
            ..Default::default()
        });
        session
    }

    fn init_git_bucket(path: &Path, manifest_name: &str, body: &str) {
        let bucket_dir = path.join("bucket");
        std::fs::create_dir_all(&bucket_dir).unwrap();
        std::fs::write(bucket_dir.join(manifest_name), body).unwrap();

        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(path)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "t@example.com"]);
        run(&["config", "user.name", "test"]);
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", "initial"]);
    }

    #[test]
    fn git_bucket_index_caches_and_invalidates_on_new_commit() {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("scoop");
        let idx_dir = tmp.path().join("idx");
        let main_bucket = root.join("buckets").join("main");
        init_git_bucket(
            &main_bucket,
            "alpha.json",
            r#"{"version":"1.0.0","description":"First tool"}"#,
        );

        let session = make_session(root.clone());

        let first = search_synced_with_cache(
            &session,
            &["alpha".to_owned()],
            false,
            false,
            Some(&idx_dir),
        )
        .unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].version, "1.0.0");

        let idx_path = index_file_path(&idx_dir, &root, "main");
        assert!(
            idx_path.is_file(),
            "index file should be written on first search"
        );
        let mtime_before = std::fs::metadata(&idx_path).unwrap().last_write_time();

        let second = search_synced_with_cache(
            &session,
            &["alpha".to_owned()],
            false,
            false,
            Some(&idx_dir),
        )
        .unwrap();
        assert_eq!(second, first);
        assert_eq!(
            std::fs::metadata(&idx_path).unwrap().last_write_time(),
            mtime_before,
            "warm search should reuse cached index without rewriting"
        );

        // Commit a new manifest and verify cache invalidation.
        std::fs::write(
            main_bucket.join("bucket").join("beta.json"),
            r#"{"version":"2.0.0","bin":"btool.exe"}"#,
        )
        .unwrap();
        for args in [vec!["add", "-A"], vec!["commit", "-q", "-m", "add beta"]] {
            let out = std::process::Command::new("git")
                .args(&args)
                .current_dir(&main_bucket)
                .output()
                .unwrap();
            assert!(out.status.success());
        }

        let after_commit = search_synced_with_cache(
            &session,
            &["btool".to_owned()],
            false,
            false,
            Some(&idx_dir),
        )
        .unwrap();
        assert_eq!(after_commit.len(), 1);
        assert_eq!(after_commit[0].name, "beta");
        assert_eq!(after_commit[0].version, "2.0.0");
        assert_eq!(after_commit[0].matched_bins, vec!["btool.exe".to_owned()]);
    }

    #[test]
    fn git_bucket_index_invalidates_when_untracked_manifest_added() {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("scoop");
        let idx_dir = tmp.path().join("idx");
        let main_bucket = root.join("buckets").join("main");
        init_git_bucket(&main_bucket, "alpha.json", r#"{"version":"1.0.0"}"#);

        let session = make_session(root);

        let first = search_synced_with_cache(
            &session,
            &["gamma".to_owned()],
            false,
            false,
            Some(&idx_dir),
        )
        .unwrap();
        assert!(first.is_empty());

        // Bump directory mtime by creating an untracked manifest.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(
            main_bucket.join("bucket").join("gamma.json"),
            r#"{"version":"3.0.0"}"#,
        )
        .unwrap();

        let second = search_synced_with_cache(
            &session,
            &["gamma".to_owned()],
            false,
            false,
            Some(&idx_dir),
        )
        .unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].name, "gamma");
        assert_eq!(second[0].version, "3.0.0");
    }

    #[test]
    fn bin_encoding_round_trip_matches_exe_stem_and_alias() {
        let manifest: SearchManifest = serde_json::from_str(
            r#"{
                "version": "1.0.0",
                "bin": ["single.exe", ["bin/raw.exe", "myalias"]],
                "architecture": {
                    "64bit": {
                        "bin": [["x64/tool.exe", "t64"]]
                    }
                }
            }"#,
        )
        .unwrap();
        let encoded = encode_bins(&extract_bins(&manifest));

        let m_single = compile_matchers(&["single".to_owned()], true).unwrap();
        assert_eq!(match_bins_encoded(&encoded, &m_single), vec!["single.exe"]);

        let m_alias = compile_matchers(&["myalias".to_owned()], true).unwrap();
        assert_eq!(match_bins_encoded(&encoded, &m_alias), vec!["myalias"]);

        let m_arch = compile_matchers(&["t64".to_owned()], true).unwrap();
        assert_eq!(match_bins_encoded(&encoded, &m_arch), vec!["t64"]);
    }
}
