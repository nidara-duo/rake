use std::io::Write;
use std::path::Path;

use anyhow::Result;
use clap::Parser;
use crossterm::style::Stylize;
use rake_core::operations::{download, query};
use rake_core::session::Session;
use rake_domain::arch::Arch;
use rake_domain::manifest::License;
use rake_domain::package::{PackageStatus, parse_app_spec};

use crate::util::human_size;

/// Show package(s) basic information
#[derive(Debug, Parser)]
#[clap(arg_required_else_help = true)]
pub struct Args {
    /// Package name (or bucket/name)
    query: String,

    /// Architecture override (32bit, 64bit, arm64)
    #[arg(short = 'a', long)]
    pub arch: Option<Arch>,

    /// Fetch remote download size and show local cache status
    #[arg(
        short = 's',
        long,
        num_args = 0..=1,
        default_missing_value = "true",
        require_equals = true,
        action = clap::ArgAction::Set
    )]
    pub size: Option<bool>,

    /// Show verbose details (sizes, manifest path, URLs, license URL, env, shortcuts, suggestions)
    #[arg(short = 'v', long)]
    pub verbose: bool,
}

fn resolve_show_size(flag: Option<bool>, verbose: bool, show_size_by_default: bool) -> bool {
    flag.unwrap_or(verbose || show_size_by_default)
}

pub async fn execute(args: Args, session: &Session) -> Result<()> {
    let loaded = rake_core::settings::load()?;
    for warning in loaded.warnings() {
        eprintln!("warning: {warning}");
    }

    let show_size = resolve_show_size(
        args.size,
        args.verbose,
        loaded.settings.info.show_size_by_default,
    );

    let (_, raw_app_name, _) = parse_app_spec(&args.query);
    let app_name_lower = raw_app_name.to_ascii_lowercase();
    let packages = query::find_all_synced_by_name(session, &args.query)?;
    let installed = query::query_installed(session)?;

    if packages.is_empty() {
        if !crate::util::has_buckets(session) {
            eprintln!("No buckets added yet — add the default set with: rake bucket add main");
            return Ok(());
        }
        eprintln!("Could not find package for query '{}'.", args.query);
        return Ok(());
    }

    // Scoop substitutes $dir / $original_dir / $persist_dir into notes before
    // displaying them (libexec/scoop-info.ps1, via lib/core.ps1 `substitute`).
    // Without this, notes that point at those paths print the raw placeholder.
    let substitutions = note_substitutions(session, &app_name_lower);
    let cache_root = session
        .config()
        .cache_path
        .as_ref()
        .cloned()
        .unwrap_or_else(|| std::path::PathBuf::from("cache"));

    for (idx, pkg) in packages.iter().enumerate() {
        if idx > 0 {
            println!();
        }

        // Match on this package's own bucket: an app present in two buckets
        // must not report the other bucket's installed state.
        let state = installed.iter().find(|p| {
            p.name().eq_ignore_ascii_case(app_name_lower.as_str())
                && p.bucket().eq_ignore_ascii_case(pkg.bucket())
                && matches!(p.status, PackageStatus::Installed(_))
        });

        // Architecture precedence: explicit --arch -> installed arch -> host arch.
        let arch = args
            .arch
            .or_else(|| {
                state.and_then(|p| match &p.status {
                    PackageStatus::Installed(s) => s.arch.parse().ok(),
                    PackageStatus::NotInstalled => None,
                })
            })
            .unwrap_or_else(Arch::current);

        let version_display = match state {
            Some(state) if let PackageStatus::Installed(s) = &state.status => {
                if s.version == pkg.version() {
                    s.version.clone()
                } else {
                    format!("{} (Update to {} available)", s.version, pkg.version())
                }
            }
            _ => pkg.version().to_owned(),
        };

        print_field("Name", pkg.name());
        if let Some(ref desc) = pkg.manifest.description {
            print_field("Description", desc);
        }
        print_field("Version", &version_display);
        print_field("Source", pkg.bucket());
        if let Some(ref hp) = pkg.manifest.homepage {
            print_field("Website", hp);
        }
        if let Some(ref lic) = pkg.manifest.license {
            let value = if args.verbose
                && let License::Full {
                    identifier,
                    url: Some(url),
                } = lic
            {
                format!("{identifier} ({url})")
            } else {
                lic.identifier().to_owned()
            };
            print_field("License", &value);
        }
        if let Some(ref deps) = pkg.manifest.depends {
            print_field("Dependencies", &deps.as_slice().join(" | "));
        }
        if args.verbose {
            let qualified = format!("{}/{}", pkg.bucket(), pkg.name());
            if let Ok(Some(path)) = query::find_manifest_path(session, &qualified) {
                print_field("Manifest", &path.display().to_string());
            }
        }
        if args.verbose {
            let urls = download::resolve_urls(pkg, arch);
            if !urls.is_empty() {
                print_field("URLs", &urls.join("\n"));
            }
        }
        if let Some(bins) = pkg.manifest.resolve_bin(arch) {
            let shims: Vec<&str> = bins
                .as_slice()
                .iter()
                .map(|b| match b.as_slice() {
                    [first, ..] => first.as_str(),
                    [] => "",
                })
                .collect();
            if !shims.is_empty() {
                print_field("Binaries", &shims.join(" | "));
            }
        }
        if let Some(shortcuts) = pkg.manifest.resolve_shortcuts(arch) {
            let names: Vec<&str> = shortcuts
                .iter()
                .filter_map(|s| s.get(1).map(String::as_str))
                .collect();
            if !names.is_empty() {
                print_field("Shortcuts", &names.join(" | "));
            }
        }
        if let Some(env_set) = pkg.manifest.resolve_env_set(arch) {
            let mut entries: Vec<(&String, &String)> = env_set.iter().collect();
            entries.sort_by_key(|(k, _)| k.to_ascii_lowercase());
            let lines: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| format!("{k} = {}", substitute(v, &substitutions)))
                .collect();
            if !lines.is_empty() {
                print_field("Environment", &lines.join("\n"));
            }
        }
        if let Some(env_add_path) = pkg.manifest.resolve_env_add_path(arch) {
            let dir_val = substitutions
                .iter()
                .find(|(k, _)| *k == "$dir")
                .map(|(_, v)| v.as_str())
                .unwrap_or("<root>");
            let paths: Vec<String> = env_add_path
                .iter()
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .map(|p| {
                    if p == "." {
                        dir_val.to_owned()
                    } else {
                        format!(r"{dir_val}\{p}")
                    }
                })
                .collect();
            if !paths.is_empty() {
                print_field("Path Added", &paths.join("\n"));
            }
        }
        if let Some(ref suggest) = pkg.manifest.suggest {
            let mut keys: Vec<&String> = suggest.keys().collect();
            keys.sort();
            let mut items = Vec::new();
            for key in keys {
                if let Some(vals) = suggest.get(key) {
                    items.extend(vals.iter().map(String::as_str));
                }
            }
            if !items.is_empty() {
                print_field("Suggestions", &items.join(" | "));
            }
        }
        // Scoop joins all note lines into a single Notes field
        // (libexec/scoop-info.ps1: `-join "`n"`). Printing one labelled row per
        // entry duplicated the "Notes" label for every line.
        if let Some(ref notes) = pkg.manifest.notes {
            let joined = substitute(&notes.as_slice().join("\n"), &substitutions);
            if !joined.is_empty() {
                print_field("Notes", &joined);
            }
        }

        if show_size {
            let _ = std::io::stdout().flush();

            let urls = download::resolve_urls(pkg, arch);
            let mut cached_count = 0usize;
            let mut cached_bytes = 0u64;
            for url in &urls {
                if let Some(cache_path) = download::find_cached_file(&cache_root, pkg, url)
                    && let Ok(meta) = cache_path.metadata()
                {
                    cached_count += 1;
                    cached_bytes += meta.len();
                }
            }

            let dl_fut = async {
                if urls.is_empty() {
                    Ok("(none)".to_owned())
                } else {
                    let size =
                        download::calculate_download_size(session, std::slice::from_ref(pkg), arch)
                            .await?;
                    Ok::<String, rake_core::Error>(format_download_size(
                        size.total,
                        size.estimated,
                        urls.len(),
                        cached_count,
                        cached_bytes,
                    ))
                }
            };

            let inst_fut = async {
                let inst_pkg = state?;
                let root = session.config().root_path.clone()?;
                let cache_root = cache_root.clone();
                let name = inst_pkg.name().to_owned();
                let version = inst_pkg.version().to_owned();
                tokio::task::spawn_blocking(move || {
                    format_installed_size(&root, &cache_root, &name, &version)
                })
                .await
                .ok()
                .flatten()
            };

            let (dl_res, installed_size) = tokio::join!(dl_fut, inst_fut);
            let download_size = dl_res?;

            println!();
            print_field("Download size", &download_size);
            if let Some(installed_size) = installed_size {
                print_field("Installed size", &installed_size);
            }
        }
    }

    Ok(())
}

fn format_download_size(
    total: u64,
    estimated: bool,
    url_count: usize,
    cached_count: usize,
    cached_bytes: u64,
) -> String {
    if url_count == 0 {
        return "(none)".to_owned();
    }

    let size_part = if total > 0 {
        if estimated {
            format!("{} (estimated)", human_size(total))
        } else {
            human_size(total)
        }
    } else {
        "Unknown".to_owned()
    };

    let cache_part = if cached_count == 0 {
        String::new()
    } else if cached_count >= url_count {
        " (all cached)".to_owned()
    } else {
        format!(" ({} cached)", human_size(cached_bytes))
    };

    format!("{size_part}{cache_part}")
}

fn format_installed_size(
    root: &Path,
    cache_root: &Path,
    app_name: &str,
    current_version: &str,
) -> Option<String> {
    let app_dir = root.join("apps").join(app_name);
    if !app_dir.is_dir() {
        return None;
    }

    let mut current_size = 0u64;
    let mut old_size = 0u64;
    if let Ok(entries) = std::fs::read_dir(&app_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().eq_ignore_ascii_case("current") {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                let sz = dir_size(&path);
                if name.to_string_lossy() == current_version {
                    current_size += sz;
                } else {
                    old_size += sz;
                }
            }
        }
    }

    let persist_dir = root.join("persist").join(app_name);
    let persist_size = if persist_dir.is_dir() {
        dir_size(&persist_dir)
    } else {
        0
    };

    let cache_size = matching_cache_size(cache_root, app_name);

    if old_size == 0 && persist_size == 0 && cache_size == 0 {
        return Some(human_size(current_size));
    }

    let mut lines = Vec::new();
    for (label, bytes) in [
        ("Current version:  ", current_size),
        ("Old versions:     ", old_size),
        ("Persisted data:   ", persist_size),
        ("Cached downloads: ", cache_size),
    ] {
        if bytes > 0 {
            lines.push(format!("{label}{}", human_size(bytes)));
        }
    }
    let total = current_size + old_size + persist_size + cache_size;
    lines.push(format!("Total:            {}", human_size(total)));

    Some(lines.join("\n"))
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let child = entry.path();
        if ft.is_dir() {
            total += dir_size(&child);
        } else if ft.is_file() {
            total += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    total
}

fn matching_cache_size(cache_root: &Path, app_name: &str) -> u64 {
    let prefix = format!("{}#", app_name.to_ascii_lowercase());
    let Ok(entries) = std::fs::read_dir(cache_root) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(&prefix)
        })
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

fn print_field(key: &str, value: &str) {
    let styled = key.bold();
    let pad = 15usize.saturating_sub(key.len());
    let padding = " ".repeat(pad);
    let mut lines = value.lines();
    if let Some(first) = lines.next() {
        println!("{}{} {}", styled, padding, first);
        let indent = " ".repeat(key.len() + pad + 1);
        for line in lines {
            println!("{indent}{line}");
        }
    }
}

/// Build the `$dir` / `$original_dir` / `$persist_dir` substitution table for
/// an installed app. Empty strings are used for apps that are not installed,
/// which matches Scoop: the placeholders simply disappear.
fn note_substitutions(session: &Session, query: &str) -> Vec<(&'static str, String)> {
    let Some(root) = session.config().root_path.as_ref() else {
        return Vec::new();
    };

    let app_dir = root.join("apps").join(query);
    let persist_dir = root.join("persist").join(query);

    // `$dir` is the version directory that `current` points at, which is what
    // notes are actually written against at install time.
    let version_dir = std::fs::read_link(app_dir.join("current"))
        .map(|target| target.to_string_lossy().to_string())
        .unwrap_or_else(|_| app_dir.join("current").to_string_lossy().to_string());

    vec![
        ("$original_dir", version_dir.clone()),
        ("$dir", version_dir),
        ("$persist_dir", persist_dir.to_string_lossy().to_string()),
    ]
}

/// Replace `$`-placeholders, longest first so `$original_dir` is not clobbered
/// by a `$dir` match. Mirrors `substitute` in Scoop's lib/core.ps1.
fn substitute(text: &str, substitutions: &[(&str, String)]) -> String {
    let mut out = text.to_owned();
    for (key, value) in substitutions {
        if out.contains(key) {
            out = out.replace(key, value);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subs() -> Vec<(&'static str, String)> {
        vec![
            ("$original_dir", r"C:\scoop\apps\demo\1.0".to_owned()),
            ("$dir", r"C:\scoop\apps\demo\1.0".to_owned()),
            ("$persist_dir", r"C:\scoop\persist\demo".to_owned()),
        ]
    }

    #[test]
    fn notes_render_as_one_block_with_single_label() {
        let joined = ["first line", "second line", "third line"].join("\n");
        let out = substitute(&joined, &subs());
        assert_eq!(out.lines().count(), 3, "all note lines are preserved");
    }

    #[test]
    fn substitutes_persist_dir() {
        let out = substitute("Data lives in $persist_dir/data", &subs());
        assert_eq!(out, r"Data lives in C:\scoop\persist\demo/data");
    }

    #[test]
    fn longest_placeholder_wins_for_original_dir() {
        let out = substitute("$original_dir/config", &subs());
        assert_eq!(out, r"C:\scoop\apps\demo\1.0/config");
    }

    #[test]
    fn leaves_text_without_placeholders_untouched() {
        assert_eq!(substitute("plain note", &subs()), "plain note");
    }

    #[test]
    fn parses_info_flags_and_bucket_spec() {
        let a = Args::try_parse_from(["info", "-s", "-a", "64bit", "extras/vscode"]).unwrap();
        assert_eq!(a.query, "extras/vscode");
        assert_eq!(a.size, Some(true));
        assert_eq!(a.arch, Some(Arch::Amd64));
        assert!(!a.verbose);

        // Regression: `-s` must not greedily consume the positional package name.
        let s_before_pkg = Args::try_parse_from(["info", "-s", "main/git"]).unwrap();
        assert_eq!(s_before_pkg.query, "main/git");
        assert_eq!(s_before_pkg.size, Some(true));

        let b = Args::try_parse_from(["info", "-s=false", "-v", "git"]).unwrap();
        assert_eq!(b.size, Some(false));
        assert!(b.verbose);

        let c = Args::try_parse_from(["info", "git"]).unwrap();
        assert_eq!(c.size, None);
    }

    #[test]
    fn resolve_show_size_respects_flag_then_verbose_then_setting() {
        assert!(!resolve_show_size(None, false, false));
        assert!(resolve_show_size(None, true, false));
        assert!(resolve_show_size(None, false, true));
        assert!(!resolve_show_size(Some(false), true, true));
        assert!(resolve_show_size(Some(true), false, false));
    }

    #[test]
    fn format_download_size_covers_cache_states() {
        assert_eq!(format_download_size(0, false, 0, 0, 0), "(none)");
        assert_eq!(format_download_size(1024, false, 1, 0, 0), "1.0 KB");
        assert_eq!(
            format_download_size(2048, true, 1, 0, 0),
            "2.0 KB (estimated)"
        );
        assert_eq!(
            format_download_size(1024, false, 1, 1, 1024),
            "1.0 KB (all cached)"
        );
        assert_eq!(
            format_download_size(3072, false, 2, 1, 1024),
            "3.0 KB (1.0 KB cached)"
        );
        assert_eq!(
            format_download_size(0, true, 1, 1, 512),
            "Unknown (all cached)"
        );
    }
}
