// the youtube music account a pasted cookie belongs to, and the signature that turns it into signed requests

use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

// the whole cookie is kept so every request carries the same session, and the sapisid is pulled out once for signing
#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub cookie: String,
    pub sapisid: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub photo: Option<String>,
}

// a future {:?} would otherwise print a live google session, so the secrets are named but never shown
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("cookie", &"<redacted>")
            .field("sapisid", &"<redacted>")
            .field("name", &self.name)
            .field("handle", &self.handle)
            .field("photo", &self.photo)
            .finish()
    }
}

// who the cookie belongs to, for the settings card and the integrations hub
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountInfo {
    pub name: String,
    pub handle: Option<String>,
    pub photo: Option<String>,
}

impl Account {
    // reads the whole Cookie request header the way devtools copies it, quotes and line wrapping included
    pub fn from_cookie(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let cleaned = match trimmed.get(..7) {
            Some(head) if head.eq_ignore_ascii_case("cookie:") => trimmed[7..].trim(),
            _ => trimmed,
        };

        let mut pairs = Vec::new();
        let mut secure_sapisid = None;
        let mut sapisid = None;
        for part in cleaned.split(';') {
            // a wrapped paste carries newlines and tabs, and a control byte would make the header invalid
            let part: String = part.chars().filter(|c| !matches!(c, '\r' | '\n' | '\t')).collect();
            let part = part.trim();
            let Some((key, value)) = part.split_once('=') else { continue };
            let key = key.trim();
            if key.is_empty() {
                continue;
            }
            // google quotes some values in devtools, and the quotes must not reach the request header
            let value = unquote(value.trim());
            pairs.push(format!("{}={}", key, value));
            match key {
                "__Secure-3PAPISID" => secure_sapisid = Some(value.to_string()),
                "SAPISID" => sapisid = Some(value.to_string()),
                _ => {}
            }
        }

        let sapisid = secure_sapisid
            .filter(|v| !v.is_empty())
            .or_else(|| sapisid.filter(|v| !v.is_empty()))
            .ok_or_else(|| {
                "That cookie has no __Secure-3PAPISID. On music.youtube.com, open the Network tab, reload the page and copy the whole Cookie request header.".to_string()
            })?;

        Ok(Self {
            cookie: pairs.join("; "),
            sapisid,
            name: None,
            handle: None,
            photo: None,
        })
    }

    // ytmusicapi's scheme, the lowercase hex sha1 of the time, the sapisid and the origin
    pub fn authorization_at(&self, unix: u64) -> String {
        let message = format!("{} {} https://music.youtube.com", unix, self.sapisid);
        let hash = digest(&SHA1_FOR_LEGACY_USE_ONLY, message.as_bytes());
        let mut hex = String::with_capacity(hash.as_ref().len() * 2);
        for byte in hash.as_ref() {
            let _ = write!(hex, "{:02x}", byte);
        }
        format!("SAPISIDHASH {}_{}", unix, hex)
    }

    pub fn authorization(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.authorization_at(now)
    }

    pub fn info(&self) -> AccountInfo {
        AccountInfo {
            name: self
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| "YouTube Music".to_string()),
            handle: self.handle.clone().filter(|h| !h.trim().is_empty()),
            photo: self.photo.clone(),
        }
    }

    // the cookie is a full google session, so it goes to a private temp beside the target and is renamed over it
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Couldn't save the YouTube Music sign-in ({e})."))?;
        }
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Couldn't save the YouTube Music sign-in ({e})."))?;

        // a crash mid write would otherwise leave half a session behind, so the target only ever sees a complete file
        let temp = unique_path(path, "tmp");
        if let Err(message) = write_private(&temp, body.as_bytes()) {
            let _ = fs::remove_file(&temp);
            return Err(message);
        }
        install(&temp, path)
    }

    // a missing or hand edited file just means signed out, never a startup error
    pub fn load(path: &Path) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // an older build may have left the session world readable, so tighten it before reading it back
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
        let raw = fs::read_to_string(path).ok()?;
        let account: Self = serde_json::from_str(&raw).ok()?;
        (!account.cookie.trim().is_empty() && !account.sapisid.trim().is_empty()).then_some(account)
    }

    // a missing file is already gone, anything else means the session is still on disk
    pub fn remove(path: &Path) -> Result<(), String> {
        let removed = remove_one(path);
        // a save that died mid way can leave this process's temp (and on windows its backup) beside the target
        clean_own_leftovers(path);
        removed
    }
}

// every temp and backup carries its own sequence number, so a stale file from an earlier call can't shadow a new one
static FILE_SEQ: AtomicU64 = AtomicU64::new(0);

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("ytmusic-account.json")
}

fn unique_path(path: &Path, suffix: &str) -> PathBuf {
    let seq = FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(
        ".{}.{}.{}.{}",
        file_name(path),
        std::process::id(),
        seq,
        suffix
    ))
}

fn remove_one(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Couldn't delete the saved cookie ({e}).")),
    }
}

// only files this process named itself are cleaned up, so a running copy's temp is never touched
fn clean_own_leftovers(path: &Path) {
    let Some(parent) = path.parent() else { return };
    let prefix = format!(".{}.{}.", file_name(path), std::process::id());
    let Ok(entries) = fs::read_dir(parent) else { return };
    for entry in entries.flatten() {
        let entry_name = entry.file_name();
        let Some(entry_name) = entry_name.to_str() else { continue };
        if !entry_name.starts_with(&prefix) {
            continue;
        }
        let ours = entry_name.ends_with(".tmp") || (cfg!(windows) && entry_name.ends_with(".bak"));
        if ours {
            let _ = fs::remove_file(entry.path());
        }
    }
}

// the target only ever points at a whole file: unix swaps it in one rename, windows parks the old one first
fn install(temp: &Path, path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        fs::rename(temp, path).map_err(|e| {
            let _ = fs::remove_file(temp);
            format!("Couldn't save the YouTube Music sign-in ({e}).")
        })
    }
    #[cfg(windows)]
    {
        // windows refuses to rename over a name another handle holds, so the old session moves aside first
        let backup = unique_path(path, "bak");
        if path.exists() {
            if let Err(e) = fs::rename(path, &backup) {
                let _ = fs::remove_file(temp);
                return Err(format!("Couldn't save the YouTube Music sign-in ({e})."));
            }
        }
        match fs::rename(temp, path) {
            Ok(()) => {
                let _ = fs::remove_file(&backup);
                Ok(())
            }
            Err(e) => {
                // the backup is the only copy of the session, so it goes back rather than leaving a sign-out
                let _ = fs::rename(&backup, path);
                let _ = fs::remove_file(temp);
                Err(format!("Couldn't save the YouTube Music sign-in ({e})."))
            }
        }
    }
}

fn write_private(path: &Path, body: &[u8]) -> Result<(), String> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("Couldn't save the YouTube Music sign-in ({e})."))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // mode() only applies to a new file, so a stale temp with wider bits gets tightened too
        let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
    }
    file.write_all(body)
        .map_err(|e| format!("Couldn't save the YouTube Music sign-in ({e})."))?;
    file.flush()
        .map_err(|e| format!("Couldn't save the YouTube Music sign-in ({e})."))?;
    // the rename must not land before the bytes do
    file.sync_all()
        .map_err(|e| format!("Couldn't save the YouTube Music sign-in ({e})."))?;
    Ok(())
}

// devtools wraps values in double quotes only when the value itself has spaces or commas
fn unquote(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"' {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(tag: &str) -> PathBuf {
        let seq = FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "mochy-account-{}-{}-{}",
            tag,
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&dir).expect("test dir");
        dir
    }

    fn sample_account() -> Account {
        Account {
            cookie: "__Secure-3PAPISID=TEST_SAPISID".to_string(),
            sapisid: "TEST_SAPISID".to_string(),
            name: Some("Raj".to_string()),
            handle: None,
            photo: None,
        }
    }

    #[test]
    fn parses_a_pasted_cookie_header() {
        let account = Account::from_cookie("Cookie: __Secure-3PAPISID=\"TEST_SAPISID\"; SID=\"abc==\"; HSID=def")
            .expect("cookie parses");
        assert_eq!(account.sapisid, "TEST_SAPISID");
        assert_eq!(account.cookie, "__Secure-3PAPISID=TEST_SAPISID; SID=abc==; HSID=def");
    }

    #[test]
    fn rejects_a_cookie_without_the_sapisid() {
        let message = Account::from_cookie("SID=abc; HSID=def").expect_err("cookie is refused");
        assert!(message.contains("__Secure-3PAPISID"));
    }

    #[test]
    fn debug_never_prints_the_session() {
        let account = Account {
            cookie: "__Secure-3PAPISID=SECRET_COOKIE".to_string(),
            sapisid: "SECRET_SAPISID".to_string(),
            name: Some("Raj".to_string()),
            handle: None,
            photo: None,
        };
        let printed = format!("{:?}", account);
        assert!(!printed.contains("SECRET"));
        assert!(printed.contains("Raj"));
    }

    #[test]
    fn signs_with_the_lowercase_sha1_of_time_sapisid_and_origin() {
        // printf '%s' '1700000000 TEST_SAPISID https://music.youtube.com' | shasum -a 1
        let account = Account {
            cookie: "__Secure-3PAPISID=TEST_SAPISID".to_string(),
            sapisid: "TEST_SAPISID".to_string(),
            name: None,
            handle: None,
            photo: None,
        };
        assert_eq!(
            account.authorization_at(1_700_000_000),
            "SAPISIDHASH 1700000000_71310cf19f96316399a5d529250337b88ddb02c4"
        );
    }

    #[test]
    fn save_leaves_only_the_private_session_file() {
        let dir = test_dir("save");
        let path = dir.join("ytmusic-account.json");
        sample_account().save(&path).expect("the session saves");
        // a second save replaces the old session instead of piling files beside it
        sample_account().save(&path).expect("the session saves again");
        assert_eq!(
            Account::load(&path).expect("the session loads back").cookie,
            "__Secure-3PAPISID=TEST_SAPISID"
        );

        let names: Vec<String> = fs::read_dir(&dir)
            .expect("test dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["ytmusic-account.json".to_string()]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_takes_this_process_leftovers_and_leaves_other_processes_alone() {
        let dir = test_dir("remove");
        let path = dir.join("ytmusic-account.json");
        fs::write(&path, "{}").expect("target");
        let own_temp = unique_path(&path, "tmp");
        fs::write(&own_temp, "{}").expect("own temp");
        let other = dir.join(format!(
            ".ytmusic-account.json.{}.0.tmp",
            std::process::id().wrapping_add(1)
        ));
        fs::write(&other, "{}").expect("other process temp");

        Account::remove(&path).expect("the session removes");
        assert!(!path.exists());
        assert!(!own_temp.exists());
        assert!(other.exists(), "another process's temp is not ours to delete");
        Account::remove(&path).expect("a missing file is fine");
        let _ = fs::remove_dir_all(&dir);
    }
}
