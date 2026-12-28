//! Trusted browser-parent credential management. No password exposure,
//! network/renderer access, import, clipboard operation, or credential lookup
//! in the UI. A native dialog captures a newly entered password, not a saved one.
use std::{io, path::Path, ptr::{null, null_mut}};

use url::Url;
use windows_sys::Win32::Foundation::{HWND, ERROR_CANCELLED, NO_ERROR};
use windows_sys::Win32::Security::Credentials::{
    CREDUI_FLAGS_ALWAYS_SHOW_UI, CREDUI_FLAGS_DO_NOT_PERSIST, CREDUI_FLAGS_EXCLUDE_CERTIFICATES,
    CREDUI_FLAGS_GENERIC_CREDENTIALS, CREDUI_FLAGS_KEEP_USERNAME, CREDUI_INFOW,
    CREDUI_MAX_MESSAGE_LENGTH, CREDUI_MAX_USERNAME_LENGTH, CRED_MAX_STRING_LENGTH,
    CredUIPromptForCredentialsW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW,
};
use zeroize::Zeroizing;

use super::{Secret, Vault, invalid, origin, check_username};

/// Only identifiers enter the management UI, never the password.
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct CredentialKey {
    pub(crate) origin: String,
    pub(crate) username: String,
}

impl CredentialKey {
    /// Manual entry is an origin (scheme/host/port), not a login URL.
    /// Reject paths, userinfo, controls, query strings and fragments so no
    /// misleading target is displayed in a confirmation.
    pub fn manual(site: &str, username: &str) -> io::Result<Self> {
        let url = Url::parse(site).map_err(|_| invalid())?;
        if !site.starts_with("https://") || site.chars().any(|c| c.is_whitespace() || c.is_control())
            || site.contains('@') || site.contains('\\') || url.path() != "/"
            || url.query().is_some() || url.fragment().is_some()
        {
            return Err(invalid());
        }
        // Do not allow silent normalization of path segments into the root.
        let authority = &site["https://".len()..];
        if authority.strip_suffix('/').unwrap_or(authority).contains('/') {
            return Err(invalid());
        }
        check_username(username)?;
        if username.is_empty() || username.encode_utf16().count() > CREDUI_MAX_USERNAME_LENGTH as usize
            || username.chars().any(|c| c.is_control() || invisible(c))
        {
            return Err(invalid());
        }
        Ok(Self { origin: origin(site)?, username: username.to_owned() })
    }
    /// A key exactly as a vault listed it, received from the broker by the sandboxed browser
    /// to show and to name for removal. The broker removes only an entry it finds listed.
    pub fn listed(origin: String, username: String) -> Self {
        Self { origin, username }
    }
    pub fn origin(&self) -> &str { &self.origin }
    pub fn username(&self) -> &str { &self.username }
    /// Escapes control/bidi marks including old records that did not validate
    /// via manual entry. Canonical origin is already serialized as ASCII.
    pub fn display_username(&self) -> String {
        let mut label = String::from("\"");
        for c in self.username.chars() {
            if c.is_control() || invisible(c) {
                label.extend(c.escape_unicode());
            } else {
                if matches!(c, '"' | '\\') { label.push('\\'); }
                label.push(c);
            }
        }
        label.push('"');
        label
    }
}

fn invisible(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// None denotes a private session: fail without creating/opening any files.
pub fn persistent_vault(profile: Option<&Path>) -> io::Result<Vault> {
    let profile = profile.ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "private profile"))?;
    Vault::open(profile)
}

/// Only a successful, explicit prompt result permits storing a newly entered
/// password. Test callbacks use invented data; no native dialog runs in CI.
pub fn save_with_prompt(
    vault: &mut Vault, key: &CredentialKey,
    prompt: impl FnOnce(&CredentialKey) -> io::Result<Option<Secret>>,
) -> io::Result<bool> {
    // Even a legacy key must be valid for a new password entry.
    CredentialKey::manual(key.origin(), key.username())?;
    let Some(secret) = prompt(key)? else { return Ok(false) };
    vault.put(key.origin(), key.username(), secret)?;
    Ok(true)
}

pub fn remove_with_confirmation(
    vault: &mut Vault, key: &CredentialKey,
    confirm: impl FnOnce(&CredentialKey) -> bool,
) -> io::Result<bool> {
    if !confirm(key) { return Ok(false); }
    vault.remove(key.origin(), key.username())
}

fn wide(value: &str) -> Vec<u16> { value.encode_utf16().chain([0]).collect() }

/// Present the masked Win32 credential-entry dialog with no target lookup or
/// OS persistence. Explicit native OK consents to adding/replacing the entry.
/// The browser must pass its actual window as owner, after a chrome-only click.
///
/// Microsoft documents DO_NOT_PERSIST with null target when the caption and
/// message are provided. ALWAYS_SHOW_UI is valid in generic credential mode.
/// https://learn.microsoft.com/windows/win32/api/wincred/nf-wincred-creduipromptforcredentialsw
///
/// # Safety
/// owner must be a valid HWND belonging to the calling browser UI thread.
pub unsafe fn prompt_new_password(owner: HWND, key: &CredentialKey) -> io::Result<Option<Secret>> {
    CredentialKey::manual(key.origin(), key.username())?;
    let caption = wide("Nimbo — cofre local (não é login)");
    let message = wide(&format!(
        "Guardar ou substituir a senha no cofre local deste perfil?\nSite: {}\nUsuário: {}\nNão será enviada ao site. Digite uma nova senha; OK salva no Nimbo, Cancelar não altera nada.",
        key.origin(), key.display_username()
    ));
    if message.len() > (CREDUI_MAX_MESSAGE_LENGTH as usize + 1) { return Err(invalid()); }
    let info = CREDUI_INFOW {
        cbSize: std::mem::size_of::<CREDUI_INFOW>() as u32,
        hwndParent: owner, pszMessageText: message.as_ptr(), pszCaptionText: caption.as_ptr(),
        hbmBanner: null_mut(),
    };
    let mut user = vec![0u16; CREDUI_MAX_USERNAME_LENGTH as usize + 1];
    for (dst, src) in user.iter_mut().zip(key.username().encode_utf16()) { *dst = src; }
    // The documented dialog buffer is bounded. No plaintext prefill,
    // undo history, egui events, JS, TTS, debug strings or clipboard bridge.
    let mut password = Zeroizing::new(vec![0u16; CRED_MAX_STRING_LENGTH as usize + 1]);
    let flags = CREDUI_FLAGS_DO_NOT_PERSIST | CREDUI_FLAGS_ALWAYS_SHOW_UI
        | CREDUI_FLAGS_GENERIC_CREDENTIALS | CREDUI_FLAGS_KEEP_USERNAME
        | CREDUI_FLAGS_EXCLUDE_CERTIFICATES;
    // SAFETY: metadata and writable buffers remain live; target and context
    // are null; no save checkbox or OS persistence requested.
    let result = unsafe { CredUIPromptForCredentialsW(&info, null(), null(), 0,
        user.as_mut_ptr(), user.len() as u32, password.as_mut_ptr(), password.len() as u32,
        null_mut(), flags) };
    if result == ERROR_CANCELLED { return Ok(None); }
    if result != NO_ERROR { return Err(io::Error::from_raw_os_error(result as i32)); }
    let user_end = user.iter().position(|&c| c == 0).ok_or_else(invalid)?;
    if !user[..user_end].iter().copied().eq(key.username().encode_utf16()) {
        return Err(invalid());
    }
    let end = password.iter().position(|&c| c == 0).ok_or_else(invalid)?;
    // Refuse a maximally filled buffer: the API may have truncated input.
    if end + 1 == password.len() { return Err(invalid()); }
    Secret::from_utf16(&password[..end]).map(Some)
}

/// Explicit destructive operation with No selected by default. No secrets
/// enter this dialog; the full identifier is shown before removal.
///
/// # Safety
/// owner must be a valid HWND belonging to the calling browser UI thread.
pub unsafe fn prompt_remove(owner: HWND, key: &CredentialKey) -> bool {
    let title = wide("Nimbo — excluir credencial do cofre local");
    let text = wide(&format!(
        "Remover a senha guardada para este site e usuário?\nSite: {}\nUsuário: {}\nA senha não poderá ser recuperada pelo Nimbo.",
        key.origin(), key.display_username()
    ));
    // SAFETY: valid owner and live, NUL-terminated strings.
    unsafe { MessageBoxW(owner, text.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES }
}
