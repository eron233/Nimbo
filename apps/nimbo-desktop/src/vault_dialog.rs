//! Win32 vault management adapter. The native dialog owns password entry;
//! no password is passed through egui/Servo, copied, logged or auto-filled.
#![allow(unsafe_code)]

use std::{io, path::Path};
use nimbo_vault::management::{self, CredentialKey};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

pub enum Operation {
    List,
    Save(String, String),
    Remove(CredentialKey),
}

pub struct ResultState {
    pub keys: Vec<CredentialKey>,
    pub notice: Option<&'static str>,
}

pub fn manage(window: &Window, profile: Option<&Path>, operation: Operation) -> io::Result<ResultState> {
    let mut vault = management::persistent_vault(profile)?;
    let mut notice = None;
    // Validate envelope before collecting a password or asking to remove.
    // A corrupt or concurrently locked vault must not be silently reset.
    let keys = vault.list()?;
    if matches!(&operation, Operation::List) { return Ok(ResultState { keys, notice }); }
    let handle = window.window_handle().map_err(|_| io::Error::other("native window unavailable"))?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return Err(io::Error::other("not a Win32 window"));
    };
    let hwnd = handle.hwnd.get() as *mut std::ffi::c_void;
    // SAFETY: get HWND from the live browser window on the calling UI thread.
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
