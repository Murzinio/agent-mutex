pub mod engine;

use std::{ffi::OsString, path::PathBuf};

/// The one source of the version shown in the window and the tray.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The only URL the app opens.
pub const REPOSITORY_URL: &str = "https://github.com/Murzinio/agent-mutex";

/// Open the project page in the default browser.
pub fn open_repository() -> Result<(), String>
{
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, url) = (wide("open"), wide(REPOSITORY_URL));
    // SAFETY: both strings are NUL-terminated and outlive the call; the other pointers may be null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values up to 32 are error codes.
    if result as usize > 32
    {
        Ok(())
    }
    else
    {
        Err("Could not open the browser.".into())
    }
}

/// Parse only supported UI flags; reject unknown and incomplete arguments.
pub fn parse_paths(
    args: impl IntoIterator<Item = OsString>,
    env_lock: Option<OsString>,
    env_queue: Option<OsString>,
) -> Result<(Option<PathBuf>, Option<PathBuf>), String>
{
    let mut args = args.into_iter();
    let mut lock = None;
    let mut queue = None;
    while let Some(arg) = args.next()
    {
        let target = if arg == "--lock-path"
        {
            &mut lock
        }
        else if arg == "--queue-dir"
        {
            &mut queue
        }
        else
        {
            return Err(format!("unknown argument: {}", arg.to_string_lossy()));
        };
        if target.is_some()
        {
            return Err(format!("duplicate argument: {}", arg.to_string_lossy()));
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {}", arg.to_string_lossy()))?;
        if value.is_empty() || value.to_string_lossy().starts_with("--")
        {
            return Err(format!("missing value for {}", arg.to_string_lossy()));
        }
        *target = Some(value);
    }
    match (lock.or(env_lock), queue.or(env_queue))
    {
        (Some(a), Some(b)) => Ok((Some(a.into()), Some(b.into()))),
        (None, None) => Ok((None, None)),
        _ => Err("lock path and queue directory must be supplied together".into()),
    }
}
#[cfg(test)]
mod argument_tests
{
    use super::*;
    #[test]
    fn version_and_link_are_fixed()
    {
        assert_eq!(REPOSITORY_URL, "https://github.com/Murzinio/agent-mutex");
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["version"], VERSION);
    }
    #[test]
    fn rejects_unknown_missing_and_partial_overrides()
    {
        assert!(parse_paths(["--lock-pth".into(), "x".into()], None, None).is_err());
        assert!(parse_paths(["--lock-path".into(), "--queue-dir".into()], None, None).is_err());
        assert!(parse_paths(["--lock-path".into(), "x".into()], None, None).is_err());
        assert!(
            parse_paths(
                [
                    "--lock-path".into(),
                    "x".into(),
                    "--queue-dir".into(),
                    "y".into()
                ],
                None,
                None
            )
            .is_ok()
        );
    }
}

pub mod preferences;
