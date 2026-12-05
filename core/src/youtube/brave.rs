// reads brave's current music.youtube.com session straight out of its cookie store, so refreshing never means copying a header

#[derive(Clone)]
pub struct BraveCookie {
    pub cookie: String,
    pub sapisid: String,
    pub profile: String,
}

// a future {:?} should name the profile, never the session
impl std::fmt::Debug for BraveCookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BraveCookie")
            .field("cookie", &"<redacted>")
            .field("sapisid", &"<redacted>")
            .field("profile", &self.profile)
            .finish()
    }
}

#[cfg(not(target_os = "macos"))]
pub fn read_cookies() -> Result<Vec<BraveCookie>, String> {
    Err("Refresh from Brave is only available on macOS.".to_string())
}

#[cfg(target_os = "macos")]
pub use mac::read_cookies;

#[cfg(target_os = "macos")]
mod mac {
    use super::BraveCookie;
    use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
    use cbc::Decryptor;
    use pbkdf2::pbkdf2_hmac;
    use rusqlite::{backup::Backup, Connection, OpenFlags};
    use sha1::Sha1;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use zeroize::Zeroizing;

    const KEYCHAIN_SERVICE: &str = "Brave Safe Storage";
    const KEYCHAIN_ACCOUNT: &str = "Brave";
    const SALT: &[u8] = b"saltysalt";
    const ROUNDS: u32 = 1003;
    // chrome's linux/mac key is 16 bytes and the iv is sixteen ascii spaces
    const IV: [u8; 16] = [b' '; 16];
    const WINDOWS_EPOCH_OFFSET_SECS: i64 = 11_644_473_600;

    fn trim_newlines(mut bytes: Vec<u8>) -> Vec<u8> {
        while bytes.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
            bytes.pop();
        }
        bytes
    }

    fn read_keychain() -> Result<Zeroizing<Vec<u8>>, String> {
        let direct = Command::new("security")
            .args([
                "find-generic-password",
                "-w",
                "-s",
                KEYCHAIN_SERVICE,
                "-a",
                KEYCHAIN_ACCOUNT,
            ])
            .output()
            .ok();
        if let Some(output) = &direct {
            let secret = trim_newlines(output.stdout.clone());
            let code = output.status.code();
            if output.status.success() && !secret.is_empty() {
                return Ok(Zeroizing::new(secret));
            }
            // 51 is errSecInteractionNotAllowed, 128 errSecAuthFailed, and an empty answer often means the same
            let worth_a_prompt = matches!(code, Some(51) | Some(128)) || secret.is_empty();
            if !worth_a_prompt {
                return Err("Allow Keychain access to Brave Safe Storage and try again.".to_string());
            }
        }

        let gui = Command::new("osascript")
            .arg("-e")
            .arg("do shell script \"security find-generic-password -w -s \\\"Brave Safe Storage\\\" -a Brave\"")
            .output()
            .map_err(|_| "Allow Keychain access to Brave Safe Storage and try again.".to_string())?;
        let secret = trim_newlines(gui.stdout);
        if gui.status.success() && !secret.is_empty() {
            Ok(Zeroizing::new(secret))
        } else {
            Err("Allow Keychain access to Brave Safe Storage and try again.".to_string())
        }
    }

    fn derive_key(password: &[u8]) -> Zeroizing<[u8; 16]> {
        let mut key = Zeroizing::new([0u8; 16]);
        pbkdf2_hmac::<Sha1>(password, SALT, ROUNDS, &mut *key);
        key
    }

    fn brave_root() -> Result<PathBuf, String> {
        let home = dirs::home_dir().ok_or_else(|| "Couldn't find your home folder.".to_string())?;
        Ok(home.join("Library/Application Support/BraveSoftware/Brave-Browser"))
    }

    // default first, then whatever brave last used, then the other profiles that have a cookie store
    fn profile_order(root: &Path) -> Vec<String> {
        let mut names = vec!["Default".to_string()];
        if let Ok(raw) = fs::read_to_string(root.join("Local State")) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(last) = value
                    .get("profile")
                    .and_then(|p| p.get("last_used"))
                    .and_then(|v| v.as_str())
                {
                    if last != "Default" {
                        names.push(last.to_string());
                    }
                }
            }
        }
        let mut others: Vec<String> = fs::read_dir(root)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
                    .filter(|name| name.starts_with("Profile "))
                    .collect()
            })
            .unwrap_or_default();
        others.sort();
        for name in others {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    struct TempStore(PathBuf);

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    // sqlite's backup api folds wal content in without ever opening the live store for writing
    fn snapshot_store(source: &Path, dir: &Path) -> Result<PathBuf, String> {
        let target = dir.join("Cookies");
        let from = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| "Couldn't open Brave's cookie store.".to_string())?;
        let mut to = Connection::open(&target)
            .map_err(|_| "Couldn't read Brave's cookie store.".to_string())?;
        {
            let backup = Backup::new(&from, &mut to)
                .map_err(|_| "Couldn't read Brave's cookie store.".to_string())?;
            backup
                .run_to_completion(100, Duration::from_millis(0), None)
                .map_err(|_| "Couldn't read Brave's cookie store.".to_string())?;
        }
        Ok(target)
    }

    struct CookieRow {
        host: String,
        name: String,
        value: String,
        encrypted: Vec<u8>,
        expires: i64,
        last_access: i64,
        creation: i64,
    }

    fn read_rows(db: &Path) -> Result<Vec<CookieRow>, String> {
        let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| "Couldn't read Brave's cookie store.".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT host_key, name, value, encrypted_value, path, expires_utc, last_access_utc, creation_utc \
                 FROM cookies WHERE host_key IN ('.youtube.com','music.youtube.com') AND path = '/' \
                 ORDER BY last_access_utc DESC",
            )
            .map_err(|_| "Couldn't read Brave's cookie store.".to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(CookieRow {
                    host: row.get(0)?,
                    name: row.get(1)?,
                    value: row.get(2)?,
                    encrypted: row.get(3)?,
                    expires: row.get(5)?,
                    last_access: row.get(6)?,
                    creation: row.get(7)?,
                })
            })
            .map_err(|_| "Couldn't read Brave's cookie store.".to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| "Couldn't read Brave's cookie store.".to_string())
    }

    fn decrypt_value(encrypted: &[u8], key: &[u8; 16], host: &str) -> Option<String> {
        if encrypted.len() < 3 {
            return None;
        }
        let prefix = &encrypted[..3];
        // v20 is app-bound and needs brave's own key, so the row is left out rather than guessed at
        if prefix != b"v10".as_slice() && prefix != b"v11".as_slice() {
            return None;
        }
        let mut body = Zeroizing::new(encrypted[3..].to_vec());
        if body.is_empty() || body.len() % 16 != 0 {
            return None;
        }
        let decryptor = Decryptor::<aes::Aes128>::new_from_slices(key, &IV).ok()?;
        let clear = decryptor.decrypt_padded_mut::<Pkcs7>(&mut body).ok()?;
        let clear = Zeroizing::new(clear.to_vec());
        // newer stores prefix the value with the host's sha256 so a copied row can't be used elsewhere
        let host_hash = Sha256::digest(host.as_bytes());
        let value = if clear.len() > 32 && &clear[..32] == host_hash.as_slice() {
            &clear[32..]
        } else {
            &clear[..]
        };
        String::from_utf8(value.to_vec()).ok()
    }

    fn is_google_auth_name(name: &str) -> bool {
        name.starts_with("__Secure-")
            || matches!(name, "SID" | "HSID" | "SSID" | "APISID" | "SAPISID")
    }

    fn better_row(new: &CookieRow, old: &CookieRow) -> bool {
        if is_google_auth_name(&new.name) {
            let new_youtube = new.host == ".youtube.com";
            let old_youtube = old.host == ".youtube.com";
            if new_youtube != old_youtube {
                return new_youtube;
            }
        }
        (new.last_access, new.creation) > (old.last_access, old.creation)
    }

    // one value per name, google auth names preferring the .youtube.com row, then the freshest
    fn cookie_header(rows: Vec<CookieRow>, key: &[u8; 16]) -> Option<(String, String)> {
        let mut best: BTreeMap<String, CookieRow> = BTreeMap::new();
        for row in rows {
            match best.get(&row.name) {
                Some(old) if !better_row(&row, old) => {}
                _ => {
                    best.insert(row.name.clone(), row);
                }
            }
        }

        let mut values = BTreeMap::new();
        for (name, row) in best {
            let value = if !row.value.is_empty() {
                row.value
            } else {
                let Some(value) = decrypt_value(&row.encrypted, key, &row.host) else { continue };
                value
            };
            if !value.is_empty() {
                values.insert(name, value);
            }
        }

        let sapisid = values
            .get("__Secure-3PAPISID")
            .filter(|value| !value.is_empty())
            .or_else(|| values.get("SAPISID"))?
            .clone();
        let header = values
            .iter()
            .map(|(name, value)| format!("{}={}", name, value))
            .collect::<Vec<_>>()
            .join("; ");
        Some((header, sapisid))
    }

    pub fn read_cookies() -> Result<Vec<BraveCookie>, String> {
        let root = brave_root()?;
        let password = read_keychain()?;
        let key = derive_key(&password);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let expired_before = (now + WINDOWS_EPOCH_OFFSET_SECS) * 1_000_000;
        let mut candidates = Vec::new();
        let mut last_error: Option<String> = None;

        for profile in profile_order(&root) {
            let source = root.join(&profile).join("Cookies");
            if !source.is_file() {
                continue;
            }
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "mochy-brave-{}-{}",
                std::process::id(),
                nanos
            ));
            let temp = fs::DirBuilder::new()
                .mode(0o700)
                .create(&dir)
                .ok()
                .map(|_| TempStore(dir.clone()));

            // a backup is the safe path because it folds in wal content; when it is unavailable,
            // read the live store read-only instead of losing the whole profile
            let backup_result = temp
                .as_ref()
                .map(|_| snapshot_store(&source, &dir).and_then(|db| read_rows(&db)));
            let rows = match backup_result {
                Some(Ok(rows)) if !rows.is_empty() => rows,
                Some(Ok(empty)) => match read_rows(&source) {
                    Ok(direct) if !direct.is_empty() => direct,
                    _ => empty,
                },
                Some(Err(backup_err)) => match read_rows(&source) {
                    Ok(direct) => direct,
                    Err(direct_err) => {
                        last_error = Some(format!("{profile}: {backup_err} / {direct_err}"));
                        drop(temp);
                        continue;
                    }
                },
                None => match read_rows(&source) {
                    Ok(direct) => direct,
                    Err(direct_err) => {
                        last_error = Some(format!("{profile}: no temp store / {direct_err}"));
                        drop(temp);
                        continue;
                    }
                },
            };
            let rows = rows
                .into_iter()
                .filter(|row| row.expires == 0 || row.expires >= expired_before)
                .collect::<Vec<_>>();
            let count = rows.len();
            if let Some((cookie, sapisid)) = cookie_header(rows, &key) {
                candidates.push(BraveCookie {
                    cookie,
                    sapisid,
                    profile,
                });
            } else {
                last_error = Some(format!(
                    "{profile}: {count} cookies but no usable __Secure-3PAPISID/SAPISID"
                ));
            }
            drop(temp);
        }

        if candidates.is_empty() {
            let detail = last_error.map(|error| format!(" ({error})")).unwrap_or_default();
            return Err(format!(
                "Brave doesn't have a working music.youtube.com session. Sign in at music.youtube.com in Brave and try again.{detail}"
            ));
        }
        Ok(candidates)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use aes::cipher::BlockEncryptMut;
        use cbc::Encryptor;

        fn test_key() -> [u8; 16] {
            *b"0123456789abcdef"
        }

        fn encrypt(clear: &[u8], key: &[u8; 16]) -> Vec<u8> {
            let encryptor = Encryptor::<aes::Aes128>::new_from_slices(key, &IV).expect("key and iv");
            let mut buf = vec![0u8; clear.len() + 16];
            buf[..clear.len()].copy_from_slice(clear);
            let written = encryptor
                .encrypt_padded_mut::<Pkcs7>(&mut buf, clear.len())
                .expect("padding");
            written.to_vec()
        }

        fn stored(encrypted: Vec<u8>) -> Vec<u8> {
            let mut out = b"v10".to_vec();
            out.extend_from_slice(&encrypted);
            out
        }

        #[test]
        fn decrypts_a_value_with_the_host_hash_prefix() {
            let host = ".youtube.com";
            let mut clear = Sha256::digest(host.as_bytes()).to_vec();
            clear.extend_from_slice(b"COOKIE_VALUE");
            let encrypted = stored(encrypt(&clear, &test_key()));
            assert_eq!(
                decrypt_value(&encrypted, &test_key(), host).as_deref(),
                Some("COOKIE_VALUE")
            );
        }

        #[test]
        fn decrypts_an_older_value_without_the_host_hash() {
            let encrypted = stored(encrypt(b"OLD_VALUE", &test_key()));
            assert_eq!(
                decrypt_value(&encrypted, &test_key(), "music.youtube.com").as_deref(),
                Some("OLD_VALUE")
            );
        }

        fn row(host: &str, name: &str, value: &str, last_access: i64, creation: i64) -> CookieRow {
            CookieRow {
                host: host.to_string(),
                name: name.to_string(),
                value: value.to_string(),
                encrypted: Vec::new(),
                expires: 0,
                last_access,
                creation,
            }
        }

        #[test]
        fn header_prefers_youtube_for_auth_and_newest_for_the_rest() {
            let rows = vec![
                row(".youtube.com", "__Secure-3PAPISID", "SECURE", 5, 1),
                row("music.youtube.com", "__Secure-3PAPISID", "WRONG", 9, 2),
                row(".youtube.com", "PREF", "old", 1, 1),
                row("music.youtube.com", "PREF", "new", 2, 2),
            ];
            let (header, sapisid) = cookie_header(rows, &test_key()).expect("a header");
            assert_eq!(sapisid, "SECURE");
            assert_eq!(header, "PREF=new; __Secure-3PAPISID=SECURE");
        }

        #[test]
        fn a_profile_without_a_sapisid_is_skipped() {
            let rows = vec![row(".youtube.com", "PREF", "x", 1, 1)];
            assert!(cookie_header(rows, &test_key()).is_none());
        }
    }
}
