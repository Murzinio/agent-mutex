pub mod engine;

use std::{ffi::OsString, path::PathBuf};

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
