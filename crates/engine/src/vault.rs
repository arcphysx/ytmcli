//! Keeps the sign-in from one start to the next, in the place that the user chose.

use anyhow::{Context, Result, anyhow};
use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::PathBuf,
};
use ytmcli_protocol::system;

/// What an encrypted file starts with.
const MARK: &[u8] = b"ytmcli:1";

/// A file that only the user can read.
pub struct Vault {
    file: PathBuf,
    /// Encrypts the file, so that a copy of it is worth nothing. `None` leaves
    /// that to the permissions of the file.
    key: Option<fn() -> Result<Key>>,
}

pub type Key = [u8; 32];

impl Vault {
    pub fn new(file: PathBuf, key: Option<fn() -> Result<Key>>) -> Self {
        Self { file, key }
    }

    fn cipher(&self) -> Result<Option<RandomizedNonceKey>> {
        let key = self.key.map(|key| key()).transpose()?;
        key.map(|key| RandomizedNonceKey::new(&AES_256_GCM, &key).map_err(|_| anyhow!("unusable key"))).transpose()
    }

    pub fn load(&self) -> Result<Option<String>> {
        let mut data = match fs::read(&self.file) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            data => data?,
        };
        if data.starts_with(MARK) {
            let cipher = self.cipher()?.context("it belongs to another place")?;
            let nonce = data.get(MARK.len()..).and_then(|rest| rest.get(..NONCE_LEN)).context("it is damaged")?;
            let nonce = Nonce::try_assume_unique_for_key(nonce)?;
            let secret = &mut data[MARK.len() + NONCE_LEN..];
            data = cipher
                .open_in_place(nonce, Aad::from(MARK), secret)
                .map_err(|_| anyhow!("the key does not fit"))?
                .into();
        }
        Ok(Some(String::from_utf8(data)?))
    }

    pub fn save(&self, text: &str) -> Result<()> {
        let mut data = text.as_bytes().to_vec();
        if let Some(cipher) = self.cipher()? {
            let nonce = cipher.seal_in_place_append_tag(Aad::from(MARK), &mut data)?;
            data = [MARK, nonce.as_ref(), &data].concat();
        }
        if let Some(folder) = self.file.parent() {
            system::private_folder().recursive(true).create(folder)?;
        }
        // Written aside first, so that a crash can't leave half a file.
        let draft = self.file.with_extension("new");
        let _ = fs::remove_file(&draft);
        system::private_file().open(&draft)?.write_all(&data)?;
        Ok(fs::rename(draft, &self.file)?)
    }
}

/// The key in the macOS keychain, made at the first use.
#[cfg(target_os = "macos")]
pub fn keychain() -> Result<Key> {
    use aws_lc_rs::rand;
    use security_framework::passwords::{get_generic_password, set_generic_password};
    /// How the system says that there is no such entry.
    const NOT_FOUND: i32 = -25300;

    let [service, account] = ytmcli_protocol::paths::KEYCHAIN_ENTRY;
    match get_generic_password(service, account) {
        Ok(key) => key.try_into().map_err(|_| anyhow!("the keychain has something else under this name")),
        Err(error) if error.code() == NOT_FOUND => {
            let mut key = Key::default();
            rand::fill(&mut key)?;
            set_generic_password(service, account, &key).context("the keychain refused")?;
            Ok(key)
        }
        Err(error) => Err(error).context("the keychain refused"),
    }
}

/// A key that lies next to the sign-in. Windows has encrypted it so that only this
/// user on this computer can read it.
#[cfg(windows)]
pub fn windows_key() -> Result<Key> {
    let file = ytmcli_protocol::paths::account()?.join("key");
    match fs::read(&file) {
        Ok(data) => transform(&data, false)?.try_into().map_err(|_| anyhow!("the key is damaged")),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let mut key = Key::default();
            aws_lc_rs::rand::fill(&mut key)?;
            let folder = file.parent().context("the key needs a folder")?;
            system::private_folder().recursive(true).create(folder)?;
            fs::write(file, transform(&key, true)?)?;
            Ok(key)
        }
        Err(error) => Err(error).context("the key can't be read"),
    }
}

/// Lets Windows encrypt something for this user, or decrypt it again.
#[cfg(windows)]
fn transform(data: &[u8], is_secret: bool) -> Result<Vec<u8>> {
    use windows::Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData},
    };
    let (quiet, mut result) = (CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB::default());
    let data = CRYPT_INTEGER_BLOB { cbData: data.len().try_into()?, pbData: data.as_ptr().cast_mut() };
    // SAFETY: Windows only reads the data. It hands over the result, which is freed once it is copied.
    unsafe {
        match is_secret {
            true => CryptProtectData(&data, None, None, None, None, quiet, &mut result),
            false => CryptUnprotectData(&data, None, None, None, None, quiet, &mut result),
        }
        .context("Windows refused")?;
        let copy = std::slice::from_raw_parts(result.pbData, result.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(result.pbData.cast())));
        Ok(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_in_is_kept_for_the_user_alone() {
        let folder = std::env::temp_dir().join(format!("ytmcli-vault-{}", std::process::id()));
        let file = folder.join("inside/session");
        let vault = |key| Vault::new(file.clone(), key);
        assert_eq!(vault(None).load().unwrap(), None);

        vault(None).save("a secret").unwrap();
        assert_eq!(vault(None).load().unwrap().as_deref(), Some("a secret"));
        #[cfg(unix)]
        for (path, mode) in [(file.as_path(), 0o600), (file.parent().unwrap(), 0o700)] {
            let permissions = fs::metadata(path).unwrap().permissions();
            assert_eq!(std::os::unix::fs::PermissionsExt::mode(&permissions) & 0o777, mode);
        }

        vault(Some(|| Ok([7; 32]))).save("a secret").unwrap();
        assert!(!fs::read(&file).unwrap().windows(6).any(|part| part == b"secret"));
        assert_eq!(vault(Some(|| Ok([7; 32]))).load().unwrap().as_deref(), Some("a secret"));
        assert!(vault(Some(|| Ok([8; 32]))).load().is_err());
        assert!(vault(None).load().is_err());
        assert!(vault(Some(|| Err(anyhow!("no")))).load().is_err());
        for size in 0..MARK.len() + NONCE_LEN + 4 {
            fs::write(&file, &[MARK, &[1; 20]].concat()[..size]).unwrap();
            assert!(vault(Some(|| Ok([7; 32]))).load().is_err() || size < MARK.len());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_protects_the_key() {
        let hidden = transform(b"a secret", true).unwrap();
        assert!(!hidden.windows(6).any(|part| part == b"secret"));
        assert_eq!(transform(&hidden, false).unwrap(), b"a secret");
        assert!(transform(b"a secret", false).is_err());
    }
}
