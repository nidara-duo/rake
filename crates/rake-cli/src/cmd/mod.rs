use anyhow::Result;
use clap::{Parser, Subcommand};
use rake_core::session::Session;

#[cfg(feature = "experimental-lifecycle")]
mod alias;
mod bucket;
mod cache;
mod cat;
mod checkup;
#[cfg(feature = "experimental-lifecycle")]
mod cleanup;
#[cfg(feature = "experimental-lifecycle")]
mod config;
#[cfg(feature = "experimental-lifecycle")]
mod download;
#[cfg(feature = "experimental-lifecycle")]
mod export_;
#[cfg(feature = "experimental-lifecycle")]
mod hold;
mod home;
#[cfg(feature = "experimental-lifecycle")]
mod import_;
mod info;
#[cfg(feature = "experimental-lifecycle")]
mod install;
mod list;
#[cfg(feature = "experimental-lifecycle")]
mod reset;
mod search;
mod self_;
mod settings;
#[cfg(feature = "experimental-lifecycle")]
mod shim;
mod sift;
mod status;
#[cfg(feature = "experimental-lifecycle")]
mod unhold;
#[cfg(feature = "experimental-lifecycle")]
mod uninstall;
#[cfg(feature = "experimental-lifecycle")]
mod update;
mod which;

#[derive(Parser)]
#[command(
    name = "rake",
    version = env!("CARGO_PKG_VERSION"),
    about = "Fast, safe Scoop companion for Windows (requires Scoop)",
    subcommand_required = true,
    arg_required_else_help = true,
    max_term_width = 100
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Manage scoop aliases
    #[cfg(feature = "experimental-lifecycle")]
    Alias(alias::Args),
    /// Manage buckets
    Bucket(bucket::Args),
    /// Manage download cache
    Cache(cache::Args),
    /// Show content of specified manifest
    Cat(cat::Args),
    /// Check for potential problems
    Checkup(checkup::Args),
    /// Remove old versions of packages
    #[cfg(feature = "experimental-lifecycle")]
    Cleanup(cleanup::Args),
    /// Get or set configuration values
    #[cfg(feature = "experimental-lifecycle")]
    Config(config::Args),
    /// Download packages to cache
    #[cfg(feature = "experimental-lifecycle")]
    Download(download::Args),
    /// Export installed apps, buckets and configs in JSON format
    #[cfg(feature = "experimental-lifecycle")]
    #[clap(name = "export")]
    Export(export_::Args),
    /// Hold package(s) to disable changes
    #[cfg(feature = "experimental-lifecycle")]
    Hold(hold::Args),
    /// Browse the homepage of a package
    Home(home::Args),
    /// Import apps, buckets and configs from a Scoopfile in JSON format
    #[cfg(feature = "experimental-lifecycle")]
    #[clap(name = "import")]
    Import(import_::Args),
    /// Show package(s) basic information
    Info(info::Args),
    /// Install an app
    #[cfg(feature = "experimental-lifecycle")]
    Install(install::Args),
    /// List installed apps
    List(list::Args),
    /// Reset an app to resolve conflicts
    #[cfg(feature = "experimental-lifecycle")]
    Reset(reset::Args),
    /// Search available packages
    Search(search::Args),
    /// Get, set or reset user preferences
    Settings(settings::Args),
    /// Manage Rake itself (install, update, uninstall)
    #[clap(name = "self")]
    Self_(self_::Args),
    /// Manipulate Scoop shims
    #[cfg(feature = "experimental-lifecycle")]
    Shim(shim::Args),
    /// Deduplicate Scoop cache and optionally sync newest archives to a folder
    Sift(sift::Args),
    /// Show status and check for new app versions
    Status(status::Args),
    /// Unhold package(s) to enable changes
    #[cfg(feature = "experimental-lifecycle")]
    Unhold(unhold::Args),
    /// Uninstall an app
    #[cfg(feature = "experimental-lifecycle")]
    #[clap(alias = "rm", alias = "remove")]
    Uninstall(uninstall::Args),
    /// Update installed packages to latest versions
    #[cfg(feature = "experimental-lifecycle")]
    Update(update::Args),
    /// Locate a shim/executable
    Which(which::Args),
}

pub async fn start() -> Result<()> {
    let args = Cli::parse();
    let session = Session::new().await?;

    match args.command {
        #[cfg(feature = "experimental-lifecycle")]
        Command::Alias(args) => alias::execute(args, &session)?,
        Command::Bucket(args) => bucket::execute(args, &session)?,
        Command::Cache(args) => cache::execute(args, &session)?,
        Command::Cat(args) => cat::execute(args, &session)?,
        Command::Checkup(args) => checkup::execute(args, &session)?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Cleanup(args) => cleanup::execute(args, &session)?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Config(args) => config::execute(args, &session)?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Download(args) => download::execute(args, &session)?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Export(args) => export_::execute(args, &session)?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Hold(args) => hold::execute(args, &session)?,
        Command::Home(args) => home::execute(args, &session)?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Import(args) => import_::execute(args, &session)?,
        Command::Info(args) => info::execute(args, &session).await?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Install(args) => install::execute(args, &session).await?,
        Command::List(args) => list::execute(args, &session)?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Reset(args) => reset::execute(args, &session)?,
        Command::Search(args) => search::execute(args, &session)?,
        Command::Settings(args) => settings::execute(args, &session)?,
        Command::Self_(args) => self_::execute(args, &session).await?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Shim(args) => shim::execute(args, &session)?,
        Command::Sift(args) => sift::execute(args, &session)?,
        Command::Status(args) => status::execute(args, &session).await?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Unhold(args) => unhold::execute(args, &session)?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Uninstall(args) => uninstall::execute(args, &session)?,
        #[cfg(feature = "experimental-lifecycle")]
        Command::Update(args) => update::execute(args, &session).await?,
        Command::Which(args) => which::execute(args, &session)?,
    }

    Ok(())
}
