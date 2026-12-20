use std::path::{Path, PathBuf};

use crate::Result;

pub fn ensure_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    Ok(())
}

pub fn remove_dir(path: &Path) -> Result<()> {
    if path.exists() {
        remove_dir_all::remove_dir_all(path)?;
    }
    Ok(())
}

pub fn remove_symlink(path: &Path) -> Result<()> {
    if path.exists() || path.is_symlink() {
        // Scoop sets +R on junctions — clear read-only first via attrib
        let _ = std::process::Command::new("attrib")
            .args(["-R", "/L"])
            .arg(path)
            .output();
        std::fs::remove_dir(path).or_else(|_| std::fs::remove_file(path))?;
    }
    Ok(())
}

#[cfg(feature = "experimental-lifecycle")]
pub fn create_junction(target: &Path, link: &Path) -> Result<()> {
    junction::create(target, link).map_err(|e| crate::Error::Io(std::io::Error::other(e)))?;
    // Scoop sets +R on junctions to prevent accidental deletion
    let _ = std::process::Command::new("attrib")
        .args(["+R", "/L"])
        .arg(link)
        .output();
    Ok(())
}

pub fn empty_dir(path: &Path) -> Result<()> {
    if path.exists() {
        remove_dir_all::remove_dir_contents(path)?;
    }
    Ok(())
}

pub fn copy_dir(src: &Path, dest: &Path) -> Result<()> {
    ensure_dir(dest)?;
    for entry in walkdir::WalkDir::new(src) {
        let entry = entry.map_err(std::io::Error::other)?;
        let relative = entry.path().strip_prefix(src).unwrap();
        let target = dest.join(relative);
        if entry.file_type().is_dir() {
            ensure_dir(&target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[allow(unsafe_code)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Expand leading `~` and Windows `%VAR%` environment variables in a user-supplied path.
#[allow(unsafe_code)]
pub fn expand_env_and_tilde(raw: &str) -> Result<PathBuf> {
    use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;

    let trimmed = raw.trim();
    let with_home = if trimmed == "~" {
        dirs::home_dir()
            .ok_or_else(|| crate::Error::Custom("cannot locate home directory".to_owned()))?
            .to_string_lossy()
            .into_owned()
    } else if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        dirs::home_dir()
            .ok_or_else(|| crate::Error::Custom("cannot locate home directory".to_owned()))?
            .join(rest)
            .to_string_lossy()
            .into_owned()
    } else {
        trimmed.to_owned()
    };

    let wide_in = to_wide_null(&with_home);
    // SAFETY: `wide_in` is NUL-terminated; passing null/0 queries the required buffer length.
    let needed = unsafe { ExpandEnvironmentStringsW(wide_in.as_ptr(), std::ptr::null_mut(), 0) };
    if needed == 0 {
        return Err(crate::Error::Io(std::io::Error::last_os_error()));
    }

    let mut wide_out = vec![0u16; needed as usize];
    // SAFETY: `wide_in` is NUL-terminated and `wide_out` has space for `needed` UTF-16 units.
    let written =
        unsafe { ExpandEnvironmentStringsW(wide_in.as_ptr(), wide_out.as_mut_ptr(), needed) };
    if written == 0 {
        return Err(crate::Error::Io(std::io::Error::last_os_error()));
    }

    let len = wide_out
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(wide_out.len());
    Ok(PathBuf::from(String::from_utf16_lossy(&wide_out[..len])))
}

/// Move a file to `dst`, replacing any existing file and allowing cross-volume moves.
#[allow(unsafe_code)]
pub fn move_file_replace(src: &Path, dst: &Path) -> Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_COPY_ALLOWED, MOVEFILE_REPLACE_EXISTING, MoveFileExW,
    };

    let src_w = to_wide_null(&src.to_string_lossy());
    let dst_w = to_wide_null(&dst.to_string_lossy());
    // SAFETY: Both `src_w` and `dst_w` are valid NUL-terminated UTF-16 strings.
    let ok = unsafe {
        MoveFileExW(
            src_w.as_ptr(),
            dst_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_COPY_ALLOWED,
        )
    };
    if ok == 0 {
        return Err(crate::Error::Io(std::io::Error::last_os_error()));
    }
    Ok(())
}

fn strip_verbatim_prefix(raw: &str) -> String {
    if let Some(unc) = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\unc\"))
    {
        format!(r"\\{unc}")
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        stripped.to_owned()
    } else {
        raw.to_owned()
    }
}

/// Normalize a path for `SHFileOperationW` (`FOF_ALLOWUNDO`): resolve to an
/// absolute path and strip Windows `\\?\` / `\\?\UNC\` verbatim prefixes, which
/// `SHFileOperationW` rejects.
fn recycle_bin_path(path: &Path) -> Result<String> {
    let abs = std::path::absolute(path)?;
    Ok(strip_verbatim_prefix(&abs.to_string_lossy()))
}

/// Send a file to the Windows Recycle Bin without confirmation UI.
#[allow(unsafe_code)]
pub fn delete_to_recycle_bin(path: &Path) -> Result<()> {
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };

    let normalized = recycle_bin_path(path)?;
    let from: Vec<u16> = normalized.encode_utf16().chain([0, 0]).collect();
    // SAFETY: `SHFILEOPSTRUCTW` is a plain C struct where zero-initialization is valid.
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16;

    // SAFETY: `from` stays alive for the duration of the call, is double-NUL-terminated,
    // and holds an absolute non-verbatim path as required by `FOF_ALLOWUNDO`.
    let res = unsafe { SHFileOperationW(&mut op) };
    if res != 0 {
        return Err(crate::Error::Io(std::io::Error::from_raw_os_error(res)));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err(crate::Error::Io(std::io::Error::other(format!(
            "move to Recycle Bin was aborted for '{normalized}'"
        ))));
    }
    Ok(())
}

/// Delete a file permanently or send it to the Windows Recycle Bin.
pub fn delete_file(path: &Path, use_recycle_bin: bool) -> Result<()> {
    if use_recycle_bin {
        delete_to_recycle_bin(path)
    } else {
        std::fs::remove_file(path)?;
        Ok(())
    }
}

/// Reject a manifest-supplied name that could escape the directory it will be
/// joined onto.
///
/// Manifest `bin` and `persist` entries are untrusted third-party input, and
/// `Path::join` does not constrain them: joining `"..\..\Startup\evil"` onto an
/// app directory yields a path that still *reads* as being inside it, because the
/// `..` components are unresolved. `create_dir_all` then happily creates the
/// directory outside, and a junction or a data move follows.
///
/// Comparing path strings against a prefix is therefore not enough — the check has
/// to look at the components themselves, which is what this does.
///
/// `is_absolute()` alone is *also* not enough on Windows: `/etc/passwd` has no drive
/// prefix, so it is not "absolute", yet joining it onto `C:\apps\demo` yields
/// `C:/etc/passwd`, which escapes. Rooted paths are therefore rejected as well, by
/// refusing every component that is not a plain `Normal`.
pub fn validate_relative_path(field: &str, name: &str) -> Result<()> {
    let path = Path::new(name);

    let escapes = path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)));

    if escapes {
        return Err(crate::Error::Io(std::io::Error::other(format!(
            "manifest supplied an unsafe {field}: '{name}' (absolute paths, rooted paths and '..' are not allowed)"
        ))));
    }

    Ok(())
}

#[cfg(test)]
mod path_guard_tests {
    use super::*;

    #[test]
    fn refuses_parent_dir() {
        assert!(validate_relative_path("bin name", "..\\..\\Startup\\evil").is_err());
        assert!(validate_relative_path("persist source", "../../etc/passwd").is_err());
        assert!(validate_relative_path("persist target", "a/../../b").is_err());
    }

    #[test]
    fn refuses_absolute() {
        assert!(validate_relative_path("persist source", "C:\\Windows\\System32\\evil").is_err());
    }

    /// A rooted path is not `is_absolute()` on Windows — it has no drive prefix — yet
    /// joining it onto `C:\apps\demo` produces `C:/etc/passwd`, which escapes. Found by
    /// this test rather than by reading, so it is worth stating explicitly.
    #[test]
    fn refuses_rooted_paths_that_are_not_absolute() {
        assert!(
            !Path::new("/etc/passwd").is_absolute(),
            "premise of the test"
        );
        assert!(validate_relative_path("persist source", "/etc/passwd").is_err());
        assert!(validate_relative_path("persist source", r"\Windows\evil").is_err());
        assert!(validate_relative_path("persist source", "sub/../../escape").is_err());
    }

    #[test]
    fn refuses_unc_prefix() {
        assert!(validate_relative_path("persist source", r"\\server\share\evil").is_err());
    }

    /// The reason a string-prefix check is not enough: the joined path still starts
    /// with the base directory as a string while resolving outside it.
    #[test]
    fn joined_path_still_looks_contained() {
        let base = Path::new("/root/apps/evil/current");
        let joined = base.join("..\\..\\..\\Startup\\pwned");
        assert!(
            joined.starts_with(base),
            "premise of the test: the string prefix matches"
        );
        assert!(
            validate_relative_path("persist source", "..\\..\\..\\Startup\\pwned").is_err(),
            "yet the component check still refuses it"
        );
    }

    #[test]
    fn accepts_ordinary_relative_paths() {
        for good in [
            "git",
            "config",
            "sub\\dir\\file",
            "a/b/c",
            "file.with.dots",
            "..leading-dots-name",
            "name..",
        ] {
            assert!(
                validate_relative_path("persist source", good).is_ok(),
                "{good} should be allowed"
            );
        }
    }

    #[test]
    fn expand_env_and_tilde_expands_home_and_userprofile() {
        let home = dirs::home_dir().expect("home dir");
        assert_eq!(expand_env_and_tilde("~").unwrap(), home);
        assert_eq!(
            expand_env_and_tilde("~/scoop/cache").unwrap(),
            home.join("scoop").join("cache")
        );
        if let Ok(profile) = std::env::var("USERPROFILE") {
            assert_eq!(
                expand_env_and_tilde(r"%USERPROFILE%\scoop\cache").unwrap(),
                PathBuf::from(profile).join("scoop").join("cache")
            );
        }
    }

    #[test]
    fn move_file_replace_moves_and_overwrites_existing_dest() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src.bin");
        let dst = tmp.path().join("dst.bin");
        std::fs::write(&src, b"new").unwrap();
        std::fs::write(&dst, b"old").unwrap();

        move_file_replace(&src, &dst).unwrap();

        assert!(!src.exists());
        assert_eq!(std::fs::read(&dst).unwrap(), b"new");
    }

    #[test]
    fn strip_verbatim_prefix_handles_drive_unc_and_plain_paths() {
        assert_eq!(
            strip_verbatim_prefix(r"\\?\C:\scoop\cache\app.zip"),
            r"C:\scoop\cache\app.zip"
        );
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\server\share\app.zip"),
            r"\\server\share\app.zip"
        );
        assert_eq!(
            strip_verbatim_prefix(r"\\?\unc\server\share\app.zip"),
            r"\\server\share\app.zip"
        );
        assert_eq!(
            strip_verbatim_prefix(r"C:\scoop\cache\app.zip"),
            r"C:\scoop\cache\app.zip"
        );
    }

    #[test]
    fn recycle_bin_path_strips_verbatim_prefix_from_canonicalized_path() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("old.zip");
        std::fs::write(&file, b"x").unwrap();

        let canon = std::fs::canonicalize(&file).unwrap();
        let normalized = recycle_bin_path(&canon).unwrap();

        assert!(
            !normalized.starts_with(r"\\?\"),
            "verbatim prefix must be stripped: {normalized}"
        );
        assert!(Path::new(&normalized).is_absolute());
        assert!(Path::new(&normalized).exists());
    }
}
