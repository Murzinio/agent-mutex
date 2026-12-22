use serde::{Deserialize, Serialize};
use std::{io::Write, path::Path};
#[derive(Clone, Serialize, Deserialize)]
pub struct Preferences
{
    pub topmost: bool,
    pub notify: bool,
}
impl Default for Preferences
{
    fn default() -> Self
    {
        Self {
            topmost: false,
            notify: true,
        }
    }
}
pub fn load(path: &Path) -> Result<Preferences, String>
{
    match std::fs::read(path)
    {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
            format!("Could not read preferences; current settings remain active: {e}")
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Preferences::default()),
        Err(e) => Err(format!(
            "Could not read preferences; current settings remain active: {e}"
        )),
    }
}
pub fn save(path: &Path, prefs: &Preferences) -> Result<(), String>
{
    let parent = path.parent().ok_or("Invalid preferences path")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut tmp, prefs).map_err(|e| e.to_string())?;
    tmp.flush()
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| {
        format!(
            "Could not save this preference; it applies until exit: {}",
            e.error
        )
    })?;
    Ok(())
}
#[cfg(test)]
mod tests
{
    use super::*;
    #[test]
    fn atomic_save_and_parse_error()
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        save(
            &path,
            &Preferences {
                topmost: true,
                notify: false,
            },
        )
        .unwrap();
        let p = load(&path).unwrap();
        assert!(p.topmost && !p.notify);
        std::fs::write(&path, b"{").unwrap();
        assert!(load(&path).is_err());
    }
}
