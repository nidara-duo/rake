use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::Result;
use rake_domain::manifest::Manifest;

/// Strip characters that are invalid in a Windows path.
///
/// Mirrors `sanitary_path` in Scoop's lib/core.ps1, which Scoop applies
/// before looking for `<bucket>/deprecated/<name>.json`.
fn sanitize_manifest_name(name: &str) -> String {
    name.chars().filter(|c| !"/\\?:*<>|".contains(*c)).collect()
}

pub use rake_domain::bucket::BUILTIN_BUCKETS;

#[derive(Debug, Clone)]
pub struct Bucket {
    path: PathBuf,
    name: String,
    remote_url: OnceLock<Option<String>>,
}

impl Bucket {
    pub fn from(path: &Path) -> Result<Self> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();

        if !path.exists() {
            return Err(crate::Error::Domain(rake_domain::Error::BucketNotFound(
                name,
            )));
        }

        Ok(Self {
            path: path.to_owned(),
            name,
            remote_url: OnceLock::new(),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_held(&self) -> bool {
        self.path.join(".hold").exists()
    }

    pub fn remote_url(&self) -> Option<&str> {
        self.remote_url
            .get_or_init(|| {
                if let Ok(repo) = git2::Repository::open(&self.path)
                    && let Ok(remote) = repo.find_remote("origin")
                    && let Ok(url) = remote.url()
                {
                    return Some(url.to_owned());
                }

                let output = std::process::Command::new("git")
                    .arg("remote")
                    .arg("get-url")
                    .arg("origin")
                    .current_dir(&self.path)
                    .output()
                    .ok()?;
                if output.status.success() {
                    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
                } else {
                    None
                }
            })
            .as_deref()
    }

    pub fn source(&self) -> String {
        self.remote_url()
            .map(|s| s.to_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().to_string())
    }

    pub fn manifest_count(&self) -> usize {
        self.manifest_paths().len()
    }

    pub fn path_of_manifest(&self, name: &str) -> Option<PathBuf> {
        let filename = format!("{name}.json");

        let flat = self.path.join(&filename);
        if flat.exists() {
            return Some(flat);
        }

        let standard = self.path.join("bucket").join(&filename);
        if standard.exists() {
            return Some(standard);
        }

        let first = name.chars().next()?;
        let category = if first.is_ascii_lowercase() {
            first.to_string()
        } else {
            "#".to_owned()
        };
        let categorized = self.path.join("bucket").join(&category).join(&filename);
        if categorized.exists() {
            return Some(categorized);
        }

        None
    }

    pub fn load_manifest(&self, name: &str) -> Option<Manifest> {
        let path = self.path_of_manifest(name)?;
        crate::infra::json::read(&path).ok()
    }

    /// Path to `<bucket>/deprecated/<name>.json`, if the manifest was
    /// deprecated rather than deleted.
    ///
    /// `app_status` in Scoop's lib/core.ps1 looks for the deprecated manifest
    /// recursively, and the file is sanitized so that characters invalid in a
    /// path never match.
    pub fn path_of_deprecated_manifest(&self, name: &str) -> Option<PathBuf> {
        let deprecated_dir = self.path.join("deprecated");
        if !deprecated_dir.exists() {
            return None;
        }

        let filename = format!("{}.json", sanitize_manifest_name(name));
        walkdir::WalkDir::new(&deprecated_dir)
            .into_iter()
            .filter_map(|e| e.ok())
            .find(|e| e.file_type().is_file() && e.file_name() == filename.as_str())
            .map(|e| e.path().to_owned())
    }

    pub fn is_deprecated(&self, name: &str) -> bool {
        self.path_of_deprecated_manifest(name).is_some()
    }

    pub fn load_deprecated_manifest(&self, name: &str) -> Option<Manifest> {
        let path = self.path_of_deprecated_manifest(name)?;
        crate::infra::json::read(&path).ok()
    }

    pub(crate) fn manifest_dir(&self) -> PathBuf {
        let bucket_dir = self.path.join("bucket");
        if bucket_dir.is_dir() {
            bucket_dir
        } else {
            self.path.clone()
        }
    }

    pub fn manifest_paths(&self) -> Vec<PathBuf> {
        let bucket_dir = self.path.join("bucket");
        let is_flat = !bucket_dir.is_dir();
        let search_dir = if is_flat {
            self.path.clone()
        } else {
            bucket_dir
        };

        let Ok(entries) = std::fs::read_dir(&search_dir) else {
            return Vec::new();
        };

        let mut paths = Vec::new();
        for entry in entries.filter_map(|e| e.ok()) {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if ft.is_file() {
                if is_manifest_json(&path) {
                    paths.push(path);
                }
            } else if ft.is_dir() {
                if is_flat {
                    let name = entry.file_name();
                    let name_lossy = name.to_string_lossy();
                    if matches!(
                        name_lossy.to_ascii_lowercase().as_str(),
                        ".git" | "deprecated" | "bin" | "scripts"
                    ) {
                        continue;
                    }
                }
                if let Ok(sub_entries) = std::fs::read_dir(&path) {
                    for sub in sub_entries.filter_map(|e| e.ok()) {
                        let Ok(sub_ft) = sub.file_type() else {
                            continue;
                        };
                        if sub_ft.is_file() {
                            let sub_path = sub.path();
                            if is_manifest_json(&sub_path) {
                                paths.push(sub_path);
                            }
                        }
                    }
                }
            }
        }
        paths
    }
}

fn is_manifest_json(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        && path
            .file_name()
            .is_some_and(|name| !name.eq_ignore_ascii_case("package.json"))
}

pub fn added_buckets(session: &crate::session::Session) -> Result<Vec<Bucket>> {
    let buckets_dir = session
        .config()
        .root_path
        .as_ref()
        .map(|p| p.join("buckets"));

    let buckets_dir = match buckets_dir {
        Some(p) if p.exists() => p,
        _ => return Ok(vec![]),
    };

    let mut buckets = Vec::new();
    for entry in std::fs::read_dir(&buckets_dir).map_err(crate::Error::Io)? {
        let entry = entry.map_err(crate::Error::Io)?;
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false)
            && let Ok(bucket) = Bucket::from(&entry.path())
        {
            buckets.push(bucket);
        }
    }

    Ok(buckets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket_with(root: &Path) -> Bucket {
        Bucket::from(root).unwrap()
    }

    fn write(root: &Path, rel: &str, contents: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    #[test]
    fn finds_deprecated_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        write(&root, "bucket/app.json", r#"{"version":"1.0"}"#);
        write(&root, "deprecated/app.json", r#"{"version":"0.9"}"#);

        let bucket = bucket_with(&root);
        assert!(bucket.is_deprecated("app"));
        assert_eq!(
            bucket.load_deprecated_manifest("app").unwrap().version(),
            "0.9"
        );
    }

    #[test]
    fn active_manifest_is_not_deprecated() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        write(&root, "bucket/app.json", r#"{"version":"1.0"}"#);

        assert!(!bucket_with(&root).is_deprecated("app"));
    }

    #[test]
    fn no_deprecated_dir_means_not_deprecated() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        write(&root, "bucket/app.json", r#"{"version":"1.0"}"#);
        assert!(!bucket_with(&root).is_deprecated("anything"));
    }

    #[test]
    fn finds_deprecated_manifest_in_subdirectory() {
        // Scoop searches the deprecated dir recursively.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        write(
            &root,
            "deprecated/a/nested/app.json",
            r#"{"version":"0.5"}"#,
        );
        assert!(bucket_with(&root).is_deprecated("app"));
    }

    #[test]
    fn sanitizes_names_like_scoop() {
        // etalon lib/core.ps1:406 strips / \ ? : * < > |
        assert_eq!(sanitize_manifest_name("a/b"), "ab");
        assert_eq!(sanitize_manifest_name("a\\b"), "ab");
        assert_eq!(sanitize_manifest_name("a:b*c?d<e>f|g"), "abcdefg");
        assert_eq!(sanitize_manifest_name("plain-name"), "plain-name");
    }
}
