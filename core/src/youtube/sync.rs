// which local playlist is which youtube music playlist, kept beside the library so repeat syncs are idempotent

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SyncMap {
    #[serde(default)]
    pub playlists: BTreeMap<String, String>,
}

impl SyncMap {
    pub fn linked_yt(&self, local_id: &str) -> Option<&str> {
        self.playlists.get(local_id).map(String::as_str)
    }

    pub fn linked_local(&self, yt_id: &str) -> Option<&str> {
        self.playlists
            .iter()
            .find(|(_, linked)| linked.as_str() == yt_id)
            .map(|(local, _)| local.as_str())
    }
}

// the ids this side has that the other side doesn't, in the order this side lists them
pub fn missing_ids(local_ids: &[String], present: &HashSet<String>) -> Vec<String> {
    local_ids
        .iter()
        .filter(|id| !present.contains(*id))
        .cloned()
        .collect()
}

// a missing or hand edited mapping just means nothing is linked yet
pub fn load(dir: &Path) -> SyncMap {
    fs::read_to_string(dir.join("ytmusic-sync.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save(dir: &Path, map: &SyncMap) -> Result<(), String> {
    let path = dir.join("ytmusic-sync.json");
    let body = serde_json::to_string_pretty(map)
        .map_err(|e| format!("Couldn't save the YouTube Music links ({e})."))?;
    let temp = dir.join("ytmusic-sync.json.tmp");
    fs::write(&temp, body)
        .map_err(|e| format!("Couldn't save the YouTube Music links ({e})."))?;
    fs::rename(&temp, &path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("Couldn't save the YouTube Music links ({e}).")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mochy-sync-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("test dir");
        dir
    }

    #[test]
    fn a_missing_file_loads_as_nothing_linked() {
        let dir = test_dir("empty");
        assert!(load(&dir).playlists.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_map_roundtrips() {
        let dir = test_dir("roundtrip");
        let mut map = SyncMap::default();
        map.playlists.insert("local-1".into(), "PL1".into());
        map.playlists.insert("local-2".into(), "PL2".into());
        save(&dir, &map).expect("the map saves");
        assert_eq!(load(&dir).playlists, map.playlists);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_ids_keep_local_order_and_skip_shared_ids() {
        let local = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let present: HashSet<String> = ["b".to_string()].into_iter().collect();
        assert_eq!(missing_ids(&local, &present), vec!["a".to_string(), "c".to_string()]);
    }

    #[test]
    fn missing_ids_are_empty_when_everything_matches() {
        let local = vec!["a".to_string(), "b".to_string()];
        let present: HashSet<String> = local.iter().cloned().collect();
        assert!(missing_ids(&local, &present).is_empty());
    }

    #[test]
    fn links_can_be_read_from_both_sides() {
        let mut map = SyncMap::default();
        map.playlists.insert("local-1".into(), "PL1".into());
        assert_eq!(map.linked_yt("local-1"), Some("PL1"));
        assert_eq!(map.linked_yt("local-2"), None);
        assert_eq!(map.linked_local("PL1"), Some("local-1"));
        assert_eq!(map.linked_local("PL9"), None);
    }
}
