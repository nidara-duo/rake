use anyhow::Result;
use clap::Parser;
use comfy_table::presets::NOTHING;
use comfy_table::{Attribute, Cell, Color, Table};
use rake_core::operations::query;
use rake_core::session::Session;
use rake_domain::package::PackageStatus;

/// Search available packages from synced buckets
#[derive(Debug, Parser)]
pub struct Args {
    /// Query string (regex supported; omit to list all packages)
    query: Vec<String>,

    /// Use exact matching instead of regex
    #[arg(short = 'e', long)]
    explicit: bool,

    /// Search through package descriptions as well
    #[arg(short = 'D', long)]
    with_description: bool,
}

pub fn execute(args: Args, session: &Session) -> Result<()> {
    let installed = query::query_installed(session)?;
    let matches = query::search_synced(session, &args.query, args.explicit, args.with_description)?;

    if matches.is_empty() {
        if !crate::util::has_buckets(session) {
            println!("No buckets added yet — add the default set with: rake bucket add main");
            return Ok(());
        }
        println!("No results found.");
        return Ok(());
    }

    let installed_map: std::collections::HashMap<String, (String, bool)> = installed
        .into_iter()
        .filter(|p| matches!(p.status, PackageStatus::Installed(_)))
        .filter_map(|p| {
            let state = match &p.status {
                PackageStatus::Installed(s) => s,
                _ => return None,
            };
            Some((
                p.name().to_ascii_lowercase(),
                (state.version.clone(), state.held),
            ))
        })
        .collect();

    let mut table = Table::new();
    table.load_preset(NOTHING);

    let header = ["Name", "Version", "Bucket", "Binaries", "Info"]
        .into_iter()
        .map(|h| Cell::new(h).add_attribute(Attribute::Bold).fg(Color::Green));
    table.set_header(header);

    for m in &matches {
        let pkg = &m.package;
        let name_lower = pkg.name().to_ascii_lowercase();
        let installed_info = installed_map.get(&name_lower);

        let name_cell = match installed_info {
            Some(_) => Cell::new(pkg.name()).fg(Color::Blue),
            None => Cell::new(pkg.name()),
        };

        let version_cell = match installed_info {
            Some((installed_ver, _held)) if installed_ver == pkg.version() => {
                Cell::new(pkg.version()).add_attribute(Attribute::Dim)
            }
            Some((installed_ver, _held)) => {
                Cell::new(format!("{} [installed: {}]", pkg.version(), installed_ver))
            }
            None => Cell::new(pkg.version()),
        };

        let bins_cell = if m.matched_bins.is_empty() {
            Cell::new("")
        } else {
            Cell::new(m.matched_bins.join(" | ")).add_attribute(Attribute::Dim)
        };

        let info_cell = match installed_info {
            Some((_ver, held)) if *held => Cell::new("held").fg(Color::Yellow),
            Some(_) => Cell::new("installed").fg(Color::Blue),
            None => Cell::new(""),
        };

        table.add_row(vec![
            name_cell,
            version_cell,
            Cell::new(pkg.bucket()),
            bins_cell,
            info_cell,
        ]);
    }

    println!("{table}");
    Ok(())
}
