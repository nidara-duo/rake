pub(crate) mod activation;
pub mod bucket;
pub mod cache;
pub mod checkup;
pub mod cleanup;
#[cfg(test)]
mod cleanup_tests;
pub mod download;
pub mod hold;
pub mod install;
#[cfg(test)]
mod install_tests;
pub(crate) mod installer;
pub mod query;
pub mod reset;
pub mod self_update;
pub mod sift;
pub mod status;
pub mod uninstall;
pub mod update;
