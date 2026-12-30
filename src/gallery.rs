use crate::design::{Design, MAX_SEED};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

pub const FILE: &str = "gallery.json";
pub const MAX_NAME: usize = 48;
pub const MAX_DESIGNS: usize = 120;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: u16,
    pub name: String,
    pub design: Design,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gallery {
    version: u8,
    pub entries: Vec<Entry>,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

impl Gallery {
    pub fn get(&self, id: u16) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != 1 || self.entries.len() > MAX_DESIGNS {
            return Err(format!(
                "Unsupported gallery version or more than {MAX_DESIGNS} entries."
            ));
        }
        for (i, entry) in self.entries.iter().enumerate() {
            if entry.id == 0
                || entry.design.seed > MAX_SEED
                || self.entries[..i].iter().any(|other| other.id == entry.id)
            {
                return Err("Invalid design ID or seed.".into());
            }
            if entry.name.trim().is_empty()
                || entry.name.chars().count() > MAX_NAME
                || entry.name.chars().any(char::is_control)
            {
                return Err(format!(
                    "Choose a name between 1 and {MAX_NAME} characters."
                ));
            }
            if self.entries[..i]
                .iter()
                .any(|other| other.name.trim().to_lowercase() == entry.name.trim().to_lowercase())
            {
                return Err("That name is taken. Choose a different name for a new design.".into());
            }
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        const LIMIT: u64 = 256 * 1024;
        let file = match File::open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            other => other.map_err(|e| e.to_string())?,
        };
        let mut bytes = Vec::new();
        file.take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > LIMIT {
            return Err("Gallery exceeds 256 KiB.".into());
        }
        let gallery: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        gallery.validate()?;
        Ok(gallery)
    }

    pub fn commit(&mut self, path: &Path, protected: bool, next: Self) -> Result<(), String> {
        if protected && path.try_exists().map_err(|e| e.to_string())? {
            return Err("Move the unreadable gallery aside before saving.".into());
        }
        next.validate()?;
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        pulse_ui::save(path, bytes).map_err(|e| format!("Could not save gallery: {e}"))?;
        *self = next;
        Ok(())
    }

    pub fn put(
        &mut self,
        path: &Path,
        protected: bool,
        id: Option<u16>,
        name: &str,
        design: Design,
    ) -> Result<u16, String> {
        let mut next = self.clone();
        let id = id.unwrap_or_else(|| (1..=u16::MAX).find(|&i| self.get(i).is_none()).unwrap());
        next.entries.retain(|e| e.id != id);
        next.entries.insert(
            0,
            Entry {
                id,
                name: name.trim().to_owned(),
                design,
            },
        );
        self.commit(path, protected, next)?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reopen_update_and_never_replace_a_broken_file() {
        let path = std::path::PathBuf::from("src")
            .join(format!(".gallery-test-{}.json", std::process::id()));
        let mut gallery = Gallery::default();
        let first = Design::default();
        let id = gallery.put(&path, false, None, "Mallow", first).unwrap();
        assert!(
            gallery
                .put(&path, false, None, " mallow ", first.variation())
                .is_err()
        );
        assert_eq!(Gallery::load(&path).unwrap().get(id).unwrap().design, first);
        assert_eq!(gallery.entries.len(), 1);
        let next = first.variation();
        gallery.put(&path, false, Some(id), "Orbit", next).unwrap();
        let loaded = Gallery::load(&path).unwrap();
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.get(id).unwrap().design, next);
        gallery.entries[0].design.seed = MAX_SEED + 1;
        let bytes = serde_json::to_vec(&gallery).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert!(Gallery::load(&path).is_err());
        assert!(gallery.put(&path, true, Some(id), "New", first).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_file(path).unwrap();
    }
}
