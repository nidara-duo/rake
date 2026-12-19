use anyhow::Result;
use clap::{Parser, Subcommand};
use comfy_table::presets::NOTHING;
use comfy_table::{Attribute, Cell, Color, Table};
use crossterm::style::{Stylize, style};
use rake_core::operations::bucket as bucket_ops;
use rake_core::session::Session;

/// Manage buckets
#[derive(Debug, Parser)]
pub struct Args {
    #[command(subcommand)]
    pub command: BucketCommand,
}

#[derive(Debug, Subcommand)]
pub enum BucketCommand {
    /// Add a bucket
    Add(AddArgs),
    /// List all added buckets
    List,
    /// List all known official buckets
    Known,
    /// Remove a bucket
    #[clap(alias = "rm")]
    Remove(RemoveArgs),
    /// Hold a bucket (prevent updating)
    #[cfg(feature = "experimental-lifecycle")]
    Hold(HoldArgs),
    /// Unhold a bucket
    #[cfg(feature = "experimental-lifecycle")]
    Unhold(HoldArgs),
}

#[derive(Debug, Parser)]
pub struct AddArgs {
    /// Bucket name
    pub name: String,
    /// Remote URL (optional — uses known URL if omitted)
    pub url: Option<String>,
}

#[derive(Debug, Parser)]
pub struct RemoveArgs {
    /// Bucket name
    pub name: String,
}

#[cfg(feature = "experimental-lifecycle")]
#[derive(Debug, Parser)]
pub struct HoldArgs {
    /// Bucket name
    pub name: String,
}

pub fn execute(args: Args, session: &Session) -> Result<()> {
    match args.command {
        BucketCommand::Add(a) => add(a, session),
        BucketCommand::List => list(session),
        BucketCommand::Known => known(),
        BucketCommand::Remove(a) => remove(a, session),
        #[cfg(feature = "experimental-lifecycle")]
        BucketCommand::Hold(a) => hold(a, session),
        #[cfg(feature = "experimental-lifecycle")]
        BucketCommand::Unhold(a) => unhold(a, session),
    }
}

fn add(args: AddArgs, session: &Session) -> Result<()> {
    let url = args.url.unwrap_or_default();
    let name_lower = args.name.to_ascii_lowercase();
    print!("Adding bucket '{name_lower}'... ");
    use std::io::Write;
    std::io::stdout().flush()?;
    bucket_ops::bucket_add(session, &name_lower, &url)?;
    println!("done.");
    Ok(())
}

fn list(session: &Session) -> Result<()> {
    let buckets = bucket_ops::bucket_list(session)?;

    if buckets.is_empty() {
        println!("No buckets added.");
        return Ok(());
    }

    for bucket in &buckets {
        if bucket.is_held() {
            print!("{}", style(bucket.name()).green());
            println!(" {}", style("[held]").yellow());
        } else {
            println!("{}", style(bucket.name()).green());
        }

        println!(
            " {} {} {}",
            style("├─").dim(),
            style("manifests:").dim(),
            bucket.manifest_count(),
        );

        let source = bucket.source();
        println!(
            " {} {} {}",
            style("└─").dim(),
            style("source:").dim(),
            source,
        );
    }

    Ok(())
}

fn known() -> Result<()> {
    let mut table = Table::new();
    table.load_preset(NOTHING);
    table.set_header(
        ["Name", "URL"]
            .into_iter()
            .map(|h| Cell::new(h).add_attribute(Attribute::Bold).fg(Color::Green)),
    );

    for (name, url) in bucket_ops::bucket_list_known() {
        table.add_row(vec![Cell::new(name).fg(Color::Green), Cell::new(url)]);
    }

    println!("{table}");
    Ok(())
}

fn remove(args: RemoveArgs, session: &Session) -> Result<()> {
    let name_lower = args.name.to_ascii_lowercase();
    bucket_ops::bucket_remove(session, &name_lower)?;
    println!("Removed bucket '{name_lower}'.");
    Ok(())
}

#[cfg(feature = "experimental-lifecycle")]
fn hold(args: HoldArgs, session: &Session) -> Result<()> {
    let name_lower = args.name.to_ascii_lowercase();
    bucket_ops::bucket_hold(session, &name_lower)?;
    println!("Held bucket '{name_lower}'.");
    Ok(())
}

#[cfg(feature = "experimental-lifecycle")]
fn unhold(args: HoldArgs, session: &Session) -> Result<()> {
    let name_lower = args.name.to_ascii_lowercase();
    bucket_ops::bucket_unhold(session, &name_lower)?;
    println!("Unheld bucket '{name_lower}'.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_add_remove_rm_and_known() {
        assert!(matches!(
            Args::try_parse_from(["bucket", "add", "extras"])
                .unwrap()
                .command,
            BucketCommand::Add(_)
        ));
        assert!(matches!(
            Args::try_parse_from(["bucket", "remove", "extras"])
                .unwrap()
                .command,
            BucketCommand::Remove(_)
        ));
        assert!(matches!(
            Args::try_parse_from(["bucket", "rm", "extras"])
                .unwrap()
                .command,
            BucketCommand::Remove(_)
        ));
        assert!(matches!(
            Args::try_parse_from(["bucket", "known"]).unwrap().command,
            BucketCommand::Known
        ));
    }

    #[cfg(not(feature = "experimental-lifecycle"))]
    #[test]
    fn hold_and_unhold_are_hidden_without_experimental_feature() {
        assert!(Args::try_parse_from(["bucket", "hold", "main"]).is_err());
        assert!(Args::try_parse_from(["bucket", "unhold", "main"]).is_err());
    }
}
