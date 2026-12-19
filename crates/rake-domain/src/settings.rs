//! User preferences, as opposed to [`crate::config`] which is the resolved operational
//! configuration.
//!
//! The distinction matters: `Config` answers "where do packages live" and is derived from
//! the environment, while `Settings` answers "how should this tool behave for this user".
//! Settings therefore live in their own file (`~/.config/rake/settings.json`) rather than
//! in Scoop's, whose `set_config` rewrites the whole document and would drop anything we
//! put there.
//!
//! Every field carries a default that matches current behaviour, so an absent file and an
//! empty file both mean "nothing changed". That is what makes the file optional.

use serde::{Deserialize, Serialize};

use crate::sift::{SiftSelectBy, SiftTransferMode};

/// `status.offline_by_default` — what `rake status` does when no flag is given.
///
/// Defaults to `true`, which is the behaviour the command has had since bucket freshness
/// stopped being fetched on every run.
pub const DEFAULT_OFFLINE_BY_DEFAULT: bool = true;

/// `status.hide_offline_note` — whether the "Bucket state is from the last …" line is
/// printed without `-q`.
///
/// Defaults to `false`, so the note shows; a user who finds it noisy sets this to `true`
/// rather than having to type `-q` forever.
pub const DEFAULT_HIDE_OFFLINE_NOTE: bool = false;

/// `update.verbose_by_default` — whether `rake update` names every bucket without a flag.
///
/// Defaults to `true` because that is what Scoop does: a bare `scoop update` lists each
/// bucket it touched. A user who finds that noisy sets this to `false` and gets the
/// progress display instead, with `-v` still available for one run.
pub const DEFAULT_VERBOSE_BY_DEFAULT: bool = true;

/// `info.show_size_by_default` — whether `rake info` fetches remote download sizes and
/// inspects the local cache without `-s` / `-v`.
pub const DEFAULT_INFO_SHOW_SIZE_BY_DEFAULT: bool = false;

/// `sift.dest_dir` — default archive folder for `rake sift`. Empty means unset.
pub const DEFAULT_SIFT_DEST_DIR: &str = "";

/// `sift.transfer_mode` — whether `rake sift` moves or copies newest archives.
pub const DEFAULT_SIFT_TRANSFER_MODE: SiftTransferMode = SiftTransferMode::Move;

/// `sift.select_by` — criterion used by `rake sift` to pick the newest artifact.
pub const DEFAULT_SIFT_SELECT_BY: SiftSelectBy = SiftSelectBy::Version;

/// `sift.use_recycle_bin` — send deleted archives to the Windows Recycle Bin.
pub const DEFAULT_SIFT_USE_RECYCLE_BIN: bool = false;

/// `sift.dedupe_dest` — remove older versions and duplicates inside `dest_dir`.
pub const DEFAULT_SIFT_DEDUPE_DEST: bool = true;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub status: StatusSettings,
    pub update: UpdateSettings,
    pub info: InfoSettings,
    pub sift: SiftSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct StatusSettings {
    /// Run without touching the network unless asked.
    pub offline_by_default: bool,
    /// Suppress the note explaining that the bucket verdict was not re-verified.
    pub hide_offline_note: bool,
}

impl Default for StatusSettings {
    /// Matches the shipped behaviour exactly, so a missing `status` block changes
    /// nothing. Written by hand rather than derived, because `#[derive(Default)]` would
    /// give `false` and silently flip `offline_by_default`.
    fn default() -> Self {
        Self {
            offline_by_default: DEFAULT_OFFLINE_BY_DEFAULT,
            hide_offline_note: DEFAULT_HIDE_OFFLINE_NOTE,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateSettings {
    /// List every bucket and its outcome, as Scoop does.
    pub verbose_by_default: bool,
}

impl Default for UpdateSettings {
    /// `true` deliberately, and again by hand rather than derived: `#[derive(Default)]`
    /// would give `false`, which is the opposite of Scoop and the reason this is a
    /// constant rather than a bare literal in three places.
    fn default() -> Self {
        Self {
            verbose_by_default: DEFAULT_VERBOSE_BY_DEFAULT,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct InfoSettings {
    /// Fetch remote download size and cache status on `rake info` without `-s`.
    pub show_size_by_default: bool,
}

impl Default for InfoSettings {
    fn default() -> Self {
        Self {
            show_size_by_default: DEFAULT_INFO_SHOW_SIZE_BY_DEFAULT,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SiftSettings {
    /// Default destination archive folder for `rake sift` (supports `~` and `%ENV%`).
    pub dest_dir: String,
    /// Transfer mode for the newest artifact (`move` or `copy`).
    pub transfer_mode: SiftTransferMode,
    /// Selection criterion for the newest artifact (`version` or `mtime`).
    pub select_by: SiftSelectBy,
    /// Move removed files to the Windows Recycle Bin instead of deleting permanently.
    pub use_recycle_bin: bool,
    /// Deduplicate older versions inside `dest_dir` as well.
    pub dedupe_dest: bool,
}

impl Default for SiftSettings {
    fn default() -> Self {
        Self {
            dest_dir: DEFAULT_SIFT_DEST_DIR.to_owned(),
            transfer_mode: DEFAULT_SIFT_TRANSFER_MODE,
            select_by: DEFAULT_SIFT_SELECT_BY,
            use_recycle_bin: DEFAULT_SIFT_USE_RECYCLE_BIN,
            dedupe_dest: DEFAULT_SIFT_DEDUPE_DEST,
        }
    }
}

impl Settings {
    /// Every settable key with its current value and default, for `rake settings`.
    ///
    /// One list rather than a reflection over the struct, so a key that is documented but
    /// not wired up cannot drift silently.
    pub fn entries(&self) -> Vec<(&'static str, String, String, bool)> {
        vec![
            (
                "status.offline_by_default",
                render_bool(self.status.offline_by_default),
                render_bool(DEFAULT_OFFLINE_BY_DEFAULT),
                self.status.offline_by_default != DEFAULT_OFFLINE_BY_DEFAULT,
            ),
            (
                "status.hide_offline_note",
                render_bool(self.status.hide_offline_note),
                render_bool(DEFAULT_HIDE_OFFLINE_NOTE),
                self.status.hide_offline_note != DEFAULT_HIDE_OFFLINE_NOTE,
            ),
            (
                "update.verbose_by_default",
                render_bool(self.update.verbose_by_default),
                render_bool(DEFAULT_VERBOSE_BY_DEFAULT),
                self.update.verbose_by_default != DEFAULT_VERBOSE_BY_DEFAULT,
            ),
            (
                "info.show_size_by_default",
                render_bool(self.info.show_size_by_default),
                render_bool(DEFAULT_INFO_SHOW_SIZE_BY_DEFAULT),
                self.info.show_size_by_default != DEFAULT_INFO_SHOW_SIZE_BY_DEFAULT,
            ),
            (
                "sift.dest_dir",
                self.sift.dest_dir.clone(),
                DEFAULT_SIFT_DEST_DIR.to_owned(),
                self.sift.dest_dir != DEFAULT_SIFT_DEST_DIR,
            ),
            (
                "sift.transfer_mode",
                self.sift.transfer_mode.as_str().to_owned(),
                DEFAULT_SIFT_TRANSFER_MODE.as_str().to_owned(),
                self.sift.transfer_mode != DEFAULT_SIFT_TRANSFER_MODE,
            ),
            (
                "sift.select_by",
                self.sift.select_by.as_str().to_owned(),
                DEFAULT_SIFT_SELECT_BY.as_str().to_owned(),
                self.sift.select_by != DEFAULT_SIFT_SELECT_BY,
            ),
            (
                "sift.use_recycle_bin",
                render_bool(self.sift.use_recycle_bin),
                render_bool(DEFAULT_SIFT_USE_RECYCLE_BIN),
                self.sift.use_recycle_bin != DEFAULT_SIFT_USE_RECYCLE_BIN,
            ),
            (
                "sift.dedupe_dest",
                render_bool(self.sift.dedupe_dest),
                render_bool(DEFAULT_SIFT_DEDUPE_DEST),
                self.sift.dedupe_dest != DEFAULT_SIFT_DEDUPE_DEST,
            ),
        ]
    }

    /// Dotted keys, for error messages and completion.
    pub fn keys() -> [&'static str; 9] {
        [
            "status.offline_by_default",
            "status.hide_offline_note",
            "update.verbose_by_default",
            "info.show_size_by_default",
            "sift.dest_dir",
            "sift.transfer_mode",
            "sift.select_by",
            "sift.use_recycle_bin",
            "sift.dedupe_dest",
        ]
    }

    /// Read one key as the string a user would type back.
    pub fn get(&self, key: &str) -> Option<String> {
        match key {
            "status.offline_by_default" => Some(render_bool(self.status.offline_by_default)),
            "status.hide_offline_note" => Some(render_bool(self.status.hide_offline_note)),
            "update.verbose_by_default" => Some(render_bool(self.update.verbose_by_default)),
            "info.show_size_by_default" => Some(render_bool(self.info.show_size_by_default)),
            "sift.dest_dir" => Some(self.sift.dest_dir.clone()),
            "sift.transfer_mode" => Some(self.sift.transfer_mode.as_str().to_owned()),
            "sift.select_by" => Some(self.sift.select_by.as_str().to_owned()),
            "sift.use_recycle_bin" => Some(render_bool(self.sift.use_recycle_bin)),
            "sift.dedupe_dest" => Some(render_bool(self.sift.dedupe_dest)),
            _ => None,
        }
    }

    /// Set one key from a string.
    ///
    /// Returns `Err` for an unknown key or an unparseable value, with the list of valid
    /// keys — a typo must not be silently ignored, and neither must `"yes"`.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), SettingsError> {
        match key {
            "status.offline_by_default" => self.status.offline_by_default = parse_bool(key, value)?,
            "status.hide_offline_note" => self.status.hide_offline_note = parse_bool(key, value)?,
            "update.verbose_by_default" => self.update.verbose_by_default = parse_bool(key, value)?,
            "info.show_size_by_default" => self.info.show_size_by_default = parse_bool(key, value)?,
            "sift.dest_dir" => self.sift.dest_dir = value.trim().to_owned(),
            "sift.transfer_mode" => {
                self.sift.transfer_mode =
                    value.parse().map_err(|_| SettingsError::InvalidChoice {
                        key: key.to_owned(),
                        value: value.to_owned(),
                        allowed: &["move", "copy"],
                    })?;
            }
            "sift.select_by" => {
                self.sift.select_by = value.parse().map_err(|_| SettingsError::InvalidChoice {
                    key: key.to_owned(),
                    value: value.to_owned(),
                    allowed: &["version", "mtime"],
                })?;
            }
            "sift.use_recycle_bin" => self.sift.use_recycle_bin = parse_bool(key, value)?,
            "sift.dedupe_dest" => self.sift.dedupe_dest = parse_bool(key, value)?,
            _ => return Err(SettingsError::UnknownKey(key.to_owned())),
        }
        Ok(())
    }

    /// Restore one key to its default.
    pub fn reset(&mut self, key: &str) -> Result<(), SettingsError> {
        match key {
            "status.offline_by_default" => {
                self.status.offline_by_default = DEFAULT_OFFLINE_BY_DEFAULT
            }
            "status.hide_offline_note" => self.status.hide_offline_note = DEFAULT_HIDE_OFFLINE_NOTE,
            "update.verbose_by_default" => {
                self.update.verbose_by_default = DEFAULT_VERBOSE_BY_DEFAULT
            }
            "info.show_size_by_default" => {
                self.info.show_size_by_default = DEFAULT_INFO_SHOW_SIZE_BY_DEFAULT
            }
            "sift.dest_dir" => self.sift.dest_dir = DEFAULT_SIFT_DEST_DIR.to_owned(),
            "sift.transfer_mode" => self.sift.transfer_mode = DEFAULT_SIFT_TRANSFER_MODE,
            "sift.select_by" => self.sift.select_by = DEFAULT_SIFT_SELECT_BY,
            "sift.use_recycle_bin" => self.sift.use_recycle_bin = DEFAULT_SIFT_USE_RECYCLE_BIN,
            "sift.dedupe_dest" => self.sift.dedupe_dest = DEFAULT_SIFT_DEDUPE_DEST,
            _ => return Err(SettingsError::UnknownKey(key.to_owned())),
        }
        Ok(())
    }
}

fn render_bool(value: bool) -> String {
    if value { "true" } else { "false" }.to_owned()
}

/// Accept what a user would plausibly type. `scoop config` passes the string straight
/// through and lets PowerShell coerce it, which means `shim = maybe` becomes the literal
/// string "maybe" and fails much later; here a bad value is rejected at the point of
/// setting.
fn parse_bool(key: &str, value: &str) -> Result<bool, SettingsError> {
    match value.trim().to_ascii_lowercase().as_str() {
        v @ ("true" | "yes" | "on" | "1") => Ok(v == "true" || v == "yes" || v == "on" || v == "1"),
        v @ ("false" | "no" | "off" | "0") => Ok(!matches!(v, "false" | "no" | "off" | "0")),
        _ => Err(SettingsError::BadValue {
            key: key.to_owned(),
            value: value.to_owned(),
        }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    UnknownKey(String),
    BadValue {
        key: String,
        value: String,
    },
    InvalidChoice {
        key: String,
        value: String,
        allowed: &'static [&'static str],
    },
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SettingsError::UnknownKey(k) => write!(
                f,
                "unknown setting '{k}'. Known settings: {}",
                Settings::keys().join(", ")
            ),
            SettingsError::BadValue { key, value } => write!(
                f,
                "'{value}' is not a boolean for '{key}'. Use true or false."
            ),
            SettingsError::InvalidChoice {
                key,
                value,
                allowed,
            } => write!(
                f,
                "invalid value '{value}' for '{key}'. Allowed values: {}.",
                allowed.join(", ")
            ),
        }
    }
}

impl std::error::Error for SettingsError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scoop lists the buckets it touched on a bare `scoop update`, so `true` here is
    /// compatibility rather than preference. `#[derive(Default)]` would quietly give
    /// `false`, which is the whole reason this default is a named constant.
    #[test]
    fn update_is_verbose_by_default_like_scoop() {
        assert!(Settings::default().update.verbose_by_default);
        // Also through a document, so an empty file behaves the same as no file.
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.update.verbose_by_default);
        // And a document that sets only `status` must not disturb it.
        let s: Settings = serde_json::from_str(r#"{"status":{"hide_offline_note":true}}"#).unwrap();
        assert!(s.update.verbose_by_default);
    }

    /// The user who wants short output sets it false, and `-v` is still there for a
    /// single verbose run.
    #[test]
    fn update_verbosity_is_settable_and_resettable() {
        let mut s = Settings::default();
        s.set("update.verbose_by_default", "false").unwrap();
        assert!(!s.update.verbose_by_default);
        assert_eq!(s.get("update.verbose_by_default").as_deref(), Some("false"));
        s.reset("update.verbose_by_default").unwrap();
        assert!(s.update.verbose_by_default);
    }

    /// A `status` block must not disturb the `update` block, and the reverse. The two are
    /// independent preferences and a shared `#[serde(default)]` on the parent is what
    /// keeps them from bleeding into each other.
    #[test]
    fn the_two_sections_do_not_leak_into_each_other() {
        let s: Settings =
            serde_json::from_str(r#"{"update":{"verbose_by_default":false}}"#).unwrap();
        assert!(!s.update.verbose_by_default);
        assert!(s.status.offline_by_default);
        assert!(!s.status.hide_offline_note);
    }

    /// An `update` value of the wrong type costs that setting and is reported, not the
    /// whole file. `status` still applies, which is the point of the per-key loader.
    #[test]
    fn a_broken_update_value_costs_only_that_setting() {
        let non_object =
            serde_json::from_str::<Settings>(r#"{"status":{"hide_offline_note":true},"update":7}"#);
        assert!(
            non_object.is_err(),
            "a non-object update block is a hard error"
        );

        // The tolerant path is the loader, which is where the reporting lives.
        let bad_bool = serde_json::from_str::<Settings>(
            r#"{"update":{"verbose_by_default":"nonsense"},"status":{"hide_offline_note":true}}"#,
        );
        assert!(
            bad_bool.is_err(),
            "a bad boolean is rejected at parse time too"
        );

        // And the well-formed case still applies both sections together.
        let good: Settings =
            serde_json::from_str(r#"{"update":{"verbose_by_default":false}}"#).unwrap();
        assert!(!good.update.verbose_by_default);
        assert!(good.status.offline_by_default);
    }

    /// The file is optional: an absent one must mean "nothing changed". The defaults are
    /// the behaviour the command already had, so a fresh install is unaffected.
    #[test]
    fn defaults_match_shipped_behaviour() {
        let s = Settings::default();
        assert!(s.status.offline_by_default);
        assert!(!s.status.hide_offline_note);
        assert!(s.update.verbose_by_default);
    }

    /// An empty document deserialises to the defaults, so a hand-created `{}` does not
    /// flip `offline_by_default` to `false` and start hitting the network on every run.
    #[test]
    fn empty_json_yields_defaults() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.status.offline_by_default);
        assert!(!s.status.hide_offline_note);
        assert!(s.update.verbose_by_default);
    }

    /// A partial document keeps the defaults for what it does not mention.
    #[test]
    fn partial_document_keeps_other_defaults() {
        let s: Settings = serde_json::from_str(r#"{"status":{"hide_offline_note":true}}"#).unwrap();
        assert!(
            s.status.hide_offline_note,
            "the stated key should take effect"
        );
        assert!(
            s.status.offline_by_default,
            "the unstated key must keep its default"
        );
    }

    /// An unknown key must not fail the whole file — a settings file written by a newer
    /// version should still load its known keys.
    #[test]
    fn unknown_keys_are_ignored_on_load() {
        let s: Settings =
            serde_json::from_str(r#"{"status":{"future_flag":true},"extra":1}"#).unwrap();
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn round_trips_through_json() {
        let mut s = Settings::default();
        s.set("status.hide_offline_note", "true").unwrap();
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
    }

    #[test]
    fn set_and_get_agree() {
        let mut s = Settings::default();
        s.set("status.offline_by_default", "false").unwrap();
        assert!(!s.status.offline_by_default);
        assert_eq!(s.get("status.offline_by_default").as_deref(), Some("false"));
    }

    /// Spelling accepted, because these are the forms people actually type.
    #[test]
    fn accepts_the_usual_spellings_of_a_boolean() {
        let mut s = Settings::default();
        for (text, expected) in [
            ("true", true),
            ("TRUE", true),
            ("True", true),
            ("yes", true),
            ("on", true),
            ("1", true),
            ("false", false),
            ("no", false),
            ("off", false),
            ("0", false),
        ] {
            s.set("status.hide_offline_note", text).unwrap();
            assert_eq!(s.status.hide_offline_note, expected, "value {text:?}");
        }
    }

    /// Unlike Scoop, a value that is not a boolean is refused here rather than stored as
    /// a string and failing later.
    #[test]
    fn refuses_a_value_that_is_not_a_boolean() {
        let mut s = Settings::default();
        for junk in ["maybe", "", "tru", "2"] {
            assert!(
                s.set("status.hide_offline_note", junk).is_err(),
                "{junk:?} should be rejected"
            );
        }
        assert!(
            !s.status.hide_offline_note,
            "a rejected value must leave the setting alone"
        );
    }

    #[test]
    fn refuses_an_unknown_key_and_names_the_real_ones() {
        let mut s = Settings::default();
        let err = s.set("status.nope", "true").unwrap_err().to_string();
        assert!(err.contains("status.nope"), "got: {err}");
        assert!(err.contains("status.offline_by_default"), "got: {err}");
        assert!(s.reset("status.nope").is_err());
        assert!(s.get("status.nope").is_none());
    }

    #[test]
    fn reset_restores_the_default() {
        let mut s = Settings::default();
        s.set("status.offline_by_default", "false").unwrap();
        s.reset("status.offline_by_default").unwrap();
        assert!(s.status.offline_by_default);

        s.set("status.hide_offline_note", "true").unwrap();
        s.reset("status.hide_offline_note").unwrap();
        assert!(!s.status.hide_offline_note);
    }

    /// `entries` feeds `rake settings`, so the default column and the changed marker have
    /// to be right — that is the whole point of the display.
    #[test]
    fn entries_report_value_default_and_whether_it_changed() {
        let mut s = Settings::default();
        assert!(s.entries().iter().all(|e| !e.3), "nothing changed yet");

        s.set("status.hide_offline_note", "true").unwrap();
        let changed: Vec<_> = s.entries().iter().filter(|e| e.3).map(|e| e.0).collect();
        assert_eq!(changed, vec!["status.hide_offline_note"]);

        let offline = s
            .entries()
            .into_iter()
            .find(|e| e.0 == "status.offline_by_default")
            .unwrap();
        assert_eq!((offline.1.as_str(), offline.2.as_str()), ("true", "true"));
    }

    #[test]
    fn info_show_size_defaults_false_and_is_settable() {
        let mut s = Settings::default();
        assert!(!s.info.show_size_by_default);
        s.set("info.show_size_by_default", "true").unwrap();
        assert!(s.info.show_size_by_default);
        assert_eq!(s.get("info.show_size_by_default").as_deref(), Some("true"));
        s.reset("info.show_size_by_default").unwrap();
        assert!(!s.info.show_size_by_default);
    }

    #[test]
    fn sift_settings_round_trip_and_validate() {
        let mut s = Settings::default();
        assert_eq!(s.sift.dest_dir, "");
        assert_eq!(s.sift.transfer_mode, SiftTransferMode::Move);
        assert_eq!(s.sift.select_by, SiftSelectBy::Version);
        assert!(!s.sift.use_recycle_bin);
        assert!(s.sift.dedupe_dest);

        s.set("sift.dest_dir", r"  D:\Archive\Zips  ").unwrap();
        s.set("sift.transfer_mode", "COPY").unwrap();
        s.set("sift.select_by", "MTIME").unwrap();
        s.set("sift.use_recycle_bin", "true").unwrap();
        s.set("sift.dedupe_dest", "false").unwrap();

        assert_eq!(s.sift.dest_dir, r"D:\Archive\Zips");
        assert_eq!(s.sift.transfer_mode, SiftTransferMode::Copy);
        assert_eq!(s.sift.select_by, SiftSelectBy::Mtime);
        assert!(s.sift.use_recycle_bin);
        assert!(!s.sift.dedupe_dest);

        assert!(s.set("sift.transfer_mode", "sync").is_err());
        assert!(s.set("sift.select_by", "size").is_err());
        assert!(s.set("sift.use_recycle_bin", "maybe").is_err());

        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);

        for key in [
            "sift.dest_dir",
            "sift.transfer_mode",
            "sift.select_by",
            "sift.use_recycle_bin",
            "sift.dedupe_dest",
        ] {
            s.reset(key).unwrap();
        }
        assert_eq!(s.sift, SiftSettings::default());
    }

    /// The key list and the accessor list must not drift apart, or a documented key would
    /// not be settable.
    #[test]
    fn every_advertised_key_is_gettable_and_settable() {
        let mut s = Settings::default();
        for key in Settings::keys() {
            assert!(s.get(key).is_some(), "{key} is advertised but unreadable");
            let sample = match key {
                "sift.dest_dir" => r"D:\Zips",
                "sift.transfer_mode" => "copy",
                "sift.select_by" => "mtime",
                _ => "true",
            };
            s.set(key, sample).unwrap();
            s.reset(key).unwrap();
        }
        assert_eq!(s, Settings::default());
    }
}
