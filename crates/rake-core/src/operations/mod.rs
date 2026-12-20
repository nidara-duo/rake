#[cfg(feature = "experimental-lifecycle")]
pub(crate) mod activation;
pub mod bucket;
pub mod cache;
pub mod checkup;
#[cfg(feature = "experimental-lifecycle")]
pub mod cleanup;
#[cfg(all(test, feature = "experimental-lifecycle"))]
mod cleanup_tests;
pub mod download;
#[cfg(feature = "experimental-lifecycle")]
pub mod hold;
#[cfg(feature = "experimental-lifecycle")]
pub mod install;
#[cfg(all(test, feature = "experimental-lifecycle"))]
mod install_tests;
#[cfg(feature = "experimental-lifecycle")]
pub(crate) mod installer;
pub mod query;
#[cfg(feature = "experimental-lifecycle")]
pub mod reset;
pub(crate) mod search_index;
pub mod self_update;
pub mod sift;
pub mod status;
#[cfg(feature = "experimental-lifecycle")]
pub mod uninstall;
#[cfg(feature = "experimental-lifecycle")]
pub mod update;
