use anyhow::Result;
use clap::Parser;
use crossterm::style::Stylize;
use rake_core::operations::query;
use rake_core::session::Session;

/// Show content of specified manifest
#[derive(Debug, Parser)]
#[clap(arg_required_else_help = true)]
pub struct Args {
    /// Name of the package (or bucket/name)
    pub name: String,
}

pub fn execute(args: Args, session: &Session) -> Result<()> {
    let path = query::find_manifest_path(session, &args.name)?;

    let path = match path {
        Some(p) => p,
        None => {
            if !crate::util::has_buckets(session) {
                eprintln!("No buckets added yet — add the default set with: rake bucket add main");
                return Ok(());
            }
            eprintln!("Could not find manifest for '{}'.", args.name);
            return Ok(());
        }
    };

    // Read through the shared helper so a BOM in the manifest does not make `cat`
    // fail where Scoop reads the same file fine.
    let parsed: serde_json::Value = rake_core::infra::json::read(&path)?;
    let pretty = serde_json::to_string_pretty(&parsed)?;

    println!("{}:", path.display().to_string().green());
    println!("{}", pretty);

    Ok(())
}
