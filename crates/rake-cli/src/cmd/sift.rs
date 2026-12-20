use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::{Parser, ValueEnum};
use crossterm::style::{Stylize, style};
use rake_core::infra::fs;
use rake_core::operations::sift::{SiftAction, SiftOptions, sift_cache};
use rake_core::session::Session;
use rake_domain::sift::{SiftSelectBy, SiftTransferMode};

use crate::util::human_size;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TransferModeArg {
    Move,
    Copy,
}

impl From<TransferModeArg> for SiftTransferMode {
    fn from(arg: TransferModeArg) -> Self {
        match arg {
            TransferModeArg::Move => SiftTransferMode::Move,
            TransferModeArg::Copy => SiftTransferMode::Copy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SelectByArg {
    Version,
    Mtime,
}

impl From<SelectByArg> for SiftSelectBy {
    fn from(arg: SelectByArg) -> Self {
        match arg {
            SelectByArg::Version => SiftSelectBy::Version,
            SelectByArg::Mtime => SiftSelectBy::Mtime,
        }
    }
}

/// Deduplicate Scoop cache and optionally sync newest archives to a destination folder
#[derive(Debug, Parser)]
pub struct Args {
    /// Destination archive directory (overrides sift.dest_dir; defaults to cleaning cache_dir in place when unset)
    pub dest: Option<String>,

    /// Only deduplicate cache_dir in place (ignores sift.dest_dir setting)
    #[arg(long, conflicts_with = "dest")]
    pub cache_only: bool,

    /// Override cache directory (defaults to Scoop's cache path)
    #[arg(long)]
    pub cache_dir: Option<String>,

    /// Show planned actions without modifying any files
    #[arg(short = 'n', long)]
    pub dry_run: bool,

    /// How to transfer the newest artifact (move or copy)
    #[arg(short = 'm', long, value_enum)]
    pub mode: Option<TransferModeArg>,

    /// Criterion for picking the newest artifact (version or mtime)
    #[arg(long, value_enum)]
    pub select_by: Option<SelectByArg>,

    /// Send removed files to the Windows Recycle Bin instead of deleting permanently
    #[arg(
        long,
        num_args = 0..=1,
        default_missing_value = "true",
        require_equals = true,
        action = clap::ArgAction::Set
    )]
    pub recycle_bin: Option<bool>,

    /// Remove older versions and duplicates inside the destination directory
    #[arg(
        long,
        num_args = 0..=1,
        default_missing_value = "true",
        require_equals = true,
        action = clap::ArgAction::Set
    )]
    pub dedupe_dest: Option<bool>,
}

fn resolve_dest_dir(args: &Args, cfg_dest_dir: &str) -> Result<Option<PathBuf>> {
    if args.cache_only {
        Ok(None)
    } else if let Some(raw) = args.dest.as_deref() {
        Ok(Some(fs::expand_env_and_tilde(raw)?))
    } else if !cfg_dest_dir.trim().is_empty() {
        Ok(Some(fs::expand_env_and_tilde(cfg_dest_dir)?))
    } else {
        Ok(None)
    }
}

pub fn execute(args: Args, session: &Session) -> Result<()> {
    let loaded = rake_core::settings::load()?;
    for warning in loaded.warnings() {
        eprintln!("warning: {warning}");
    }
    let cfg = &loaded.settings.sift;

    let cache_dir = match args.cache_dir.as_deref() {
        Some(raw) => fs::expand_env_and_tilde(raw)?,
        None => session
            .config()
            .cache_path
            .clone()
            .unwrap_or_else(|| PathBuf::from("cache")),
    };

    let dest_dir = resolve_dest_dir(&args, &cfg.dest_dir)?;

    let options = SiftOptions {
        cache_dir,
        dest_dir,
        transfer_mode: args.mode.map(Into::into).unwrap_or(cfg.transfer_mode),
        select_by: args.select_by.map(Into::into).unwrap_or(cfg.select_by),
        use_recycle_bin: args.recycle_bin.unwrap_or(cfg.use_recycle_bin),
        dedupe_dest: args.dedupe_dest.unwrap_or(cfg.dedupe_dest),
        dry_run: args.dry_run,
    };

    let report = sift_cache(&options)?;

    println!("[cache] {}", report.cache_dir.display());
    match &report.dest_dir {
        Some(dest) => println!(
            "[dest]  {} (mode: {})",
            dest.display(),
            report.transfer_mode
        ),
        None => println!("[mode]  cache-only"),
    }
    if report.dry_run {
        println!(
            "{}",
            "[dry-run] preview only — no files were modified".yellow()
        );
    }
    println!();

    for action in &report.actions {
        match action {
            SiftAction::DeletedCache {
                name,
                size,
                recycled,
            } => {
                let verb = if *recycled { "recycle" } else { "delete" };
                println!(
                    " {} [{verb}][cache] {name} ({})",
                    style("-").red(),
                    human_size(*size)
                );
            }
            SiftAction::DeletedDest {
                name,
                size,
                recycled,
            } => {
                let verb = if *recycled { "recycle" } else { "delete" };
                println!(
                    " {} [{verb}][dest]  {name} ({})",
                    style("-").red(),
                    human_size(*size)
                );
            }
            SiftAction::Moved { name, size } => {
                println!(
                    " {} [move]           {name} ({})",
                    style("→").cyan(),
                    human_size(*size)
                );
            }
            SiftAction::Copied { name, size } => {
                println!(
                    " {} [copy]           {name} ({})",
                    style("+").green(),
                    human_size(*size)
                );
            }
            SiftAction::RemovedDuplicateCache {
                name,
                size,
                recycled,
            } => {
                let verb = if *recycled { "recycle" } else { "delete" };
                println!(
                    " {} [{verb}][dup]   {name} ({})",
                    style("-").yellow(),
                    human_size(*size)
                );
            }
            SiftAction::SkippedDestNewer {
                dest_name,
                cache_name,
            } => {
                println!(
                    " {} [skip]           dest already newer: {dest_name} (cache: {cache_name})",
                    style("!").yellow()
                );
            }
            SiftAction::Error { path, message } => {
                eprintln!(" {} {}: {message}", style("✗").red(), path.display());
            }
        }
    }

    let s = &report.stats;
    println!();
    println!("Scanned cache:     {}", s.cache_scanned);
    if report.dest_dir.is_some() {
        println!("Scanned dest:      {}", s.dest_scanned);
    }
    println!("Deleted cache:     {}", s.cache_deleted);
    if report.dest_dir.is_some() {
        println!("Deleted dest:      {}", s.dest_deleted);
        if report.transfer_mode == SiftTransferMode::Move || s.moved > 0 {
            println!("Moved newest:      {}", s.moved);
        }
        if report.transfer_mode == SiftTransferMode::Copy || s.copied > 0 {
            println!("Copied newest:     {}", s.copied);
        }
        println!("Already synced:    {}", s.skipped_same);
        if s.skipped_dest_newer > 0 {
            println!("Dest newer (skip): {}", s.skipped_dest_newer);
        }
    }
    println!("Freed space:       {}", human_size(s.freed_bytes));

    if s.errors > 0 {
        bail!("{} error(s) occurred while sifting cache", s.errors);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sift_flags_and_modes() {
        let a = Args::try_parse_from(["sift", r"D:\Zips"]).unwrap();
        assert_eq!(a.dest.as_deref(), Some(r"D:\Zips"));
        assert!(!a.cache_only);
        assert!(!a.dry_run);

        let b =
            Args::try_parse_from(["sift", "-n", "--mode", "copy", "--select-by", "mtime"]).unwrap();
        assert!(b.dry_run);
        assert_eq!(b.mode, Some(TransferModeArg::Copy));
        assert_eq!(b.select_by, Some(SelectByArg::Mtime));

        let c = Args::try_parse_from([
            "sift",
            "--cache-only",
            "--recycle-bin",
            "--dedupe-dest=false",
        ])
        .unwrap();
        assert!(c.cache_only);
        assert_eq!(c.recycle_bin, Some(true));
        assert_eq!(c.dedupe_dest, Some(false));

        assert!(Args::try_parse_from(["sift", "--cache-only", r"D:\Zips"]).is_err());
    }

    #[test]
    fn resolves_unset_dest_dir_to_in_place_cache_only() {
        let bare = Args::try_parse_from(["sift"]).unwrap();
        assert_eq!(resolve_dest_dir(&bare, "").unwrap(), None);
        assert_eq!(resolve_dest_dir(&bare, "   ").unwrap(), None);
        assert_eq!(
            resolve_dest_dir(&bare, r"D:\Zips").unwrap(),
            Some(PathBuf::from(r"D:\Zips"))
        );

        let explicit = Args::try_parse_from(["sift", r"E:\Archives"]).unwrap();
        assert_eq!(
            resolve_dest_dir(&explicit, r"D:\Zips").unwrap(),
            Some(PathBuf::from(r"E:\Archives"))
        );

        let cache_only = Args::try_parse_from(["sift", "--cache-only"]).unwrap();
        assert_eq!(resolve_dest_dir(&cache_only, r"D:\Zips").unwrap(), None);
    }
}
