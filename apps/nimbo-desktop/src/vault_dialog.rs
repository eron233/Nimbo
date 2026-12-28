//! Win32 vault management adapter. The native dialog owns password entry;
//! no password is passed through egui/Servo, copied, logged or auto-filled.
//!
//! The vault lives outside the profile, in `%LOCALAPPDATA%\Nimbo\Cofres`, which the sandboxed
//! browser cannot read: only the broker opens it, so a page that takes over the browser
//! cannot copy the encrypted file and ask Windows to decrypt it. A vault left in a profile
//! by an older version is moved there on first use.
#![allow(unsafe_code)]

use std::{io, path::{Path, PathBuf}};
use nimbo_vault::management::{self, CredentialKey};
use nimbo_vault::Vault;

pub enum Operation {
    List,
    Save(String, String),
    Remove(CredentialKey),
}

pub struct ResultState {
    pub keys: Vec<CredentialKey>,
    pub notice: Option<&'static str>,
}

/// Where the vault of `profile` lives: a folder per profile, outside every profile.
pub fn location(profile: &Path) -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA"))?;
    let folder = PathBuf::from(base).join("Nimbo").join("Cofres").join(format!("{:016x}", crate::sandbox::profile_hash(profile)));
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// Opens the vault of `profile`, moving one left inside the profile by an older version.
fn open(profile: Option<&Path>) -> io::Result<Vault> {
    let profile = profile.ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "private profile"))?;
    open_at(&location(profile)?, profile)
}

/// Opens the vault kept in `folder` for `profile`, after moving an older one out of the profile.
fn open_at(folder: &Path, profile: &Path) -> io::Result<Vault> {
    let mut vault = management::persistent_vault(Some(folder))?;
    if profile.join("credentials.dpapi").is_file() {
        let old = management::persistent_vault(Some(profile))?;
        for key in old.list()? {
            if let Some(secret) = old.get(key.origin(), key.username())? {
                vault.put(key.origin(), key.username(), secret)?;
            }
        }
        // Only after every record was copied; a failure above leaves the old vault in place.
        std::fs::remove_file(profile.join("credentials.dpapi"))?;
        let _ = std::fs::remove_file(profile.join("credentials.lock"));
    }
    Ok(vault)
}

/// `owner` is the window that owns the native prompts; 0 when there is none.
pub fn manage(owner: isize, profile: Option<&Path>, operation: Operation) -> io::Result<ResultState> {
    let mut vault = open(profile)?;
    let mut notice = None;
    // Validate envelope before collecting a password or asking to remove.
    // A corrupt or concurrently locked vault must not be silently reset.
    let keys = vault.list()?;
    if matches!(&operation, Operation::List) { return Ok(ResultState { keys, notice }); }
    if owner == 0 {
        return Err(io::Error::other("native window unavailable"));
    }
    let hwnd = owner as *mut std::ffi::c_void;
    // SAFETY: the HWND belongs to a live browser window, as the caller checked.
    match operation {
        Operation::List => unreachable!(),
        Operation::Save(site, user) => {
            let key = CredentialKey::manual(&site, &user)?;
            if management::save_with_prompt(&mut vault, &key, |key| unsafe { management::prompt_new_password(hwnd, key) })? {
                notice = Some("Credencial guardada no cofre local. Nenhuma senha foi enviada a sites.");
            } else {
                notice = Some("Operação cancelada; o cofre não foi alterado.");
            }
        },
        Operation::Remove(key) => {
            if management::remove_with_confirmation(&mut vault, &key, |key| unsafe { management::prompt_remove(hwnd, key) })? {
                notice = Some("Credencial removida do cofre local.");
            } else {
                notice = Some("Nenhuma credencial foi removida.");
            }
        },
    }
    Ok(ResultState { keys: vault.list()?, notice })
}

/// The broker's side of a vault request from the sandboxed browser. Only an entry that is
/// already in the vault can be named for removal.
pub fn manage_wire(owner: isize, profile: Option<&Path>, operation: crate::broker::VaultOperation) -> io::Result<(Vec<(String, String)>, Option<String>)> {
    use crate::broker::VaultOperation;
    let operation = match operation {
        VaultOperation::List => Operation::List,
        VaultOperation::Save { site, user } => Operation::Save(site, user),
        VaultOperation::Remove { origin, user } => {
            let keys = open(profile)?.list()?;
            let key = keys.into_iter().find(|key| key.origin() == origin && key.username() == user)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "credential"))?;
            Operation::Remove(key)
        },
    };
    let result = manage(owner, profile, operation)?;
    let keys = result.keys.iter().map(|key| (key.origin().to_owned(), key.username().to_owned())).collect();
    Ok((keys, result.notice.map(str::to_owned)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbo_vault::Secret;

    #[test]
    fn an_old_vault_in_the_profile_moves_out_of_reach_of_the_sandbox() {
        let base = std::env::temp_dir().join(format!("nimbo-vault-move-{}", std::process::id()));
        let profile = base.join("perfil");
        let folder = base.join("cofre");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let mut old = management::persistent_vault(Some(&profile)).unwrap();
        old.put("https://example.com/", "maria", Secret::new("sintetica".into()).unwrap()).unwrap();
        drop(old);
        assert!(profile.join("credentials.dpapi").is_file());

        let vault = open_at(&folder, &profile).unwrap();
        let keys = vault.list().unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].username(), "maria");
        assert!(vault.get("https://example.com/", "maria").unwrap().is_some());
        // Nothing the sandboxed browser can read is left in its profile.
        assert!(!profile.join("credentials.dpapi").exists());
        drop(vault);
        // Opening again finds the moved vault and nothing left to move.
        assert_eq!(open_at(&folder, &profile).unwrap().list().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }
}
