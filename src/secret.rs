//! The Notion token in the operating system's own vault: the macOS Keychain, Windows Credential
//! Manager, or the Secret Service (GNOME Keyring, KWallet) on Linux. It is never written to disk
//! by the app.

const SERVICE: &str = "dev.runtion";
const ACCOUNT: &str = "notion-integration-token";

/// The token saved before workspaces had their own; moved to its workspace's entry on first use.
fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| e.to_string())
}

/// Workspace `ws`'s own entry.
fn entry_for(ws: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &format!("{ACCOUNT}:{ws}")).map_err(|e| e.to_string())
}

/// What the vault is called on this system, for the sentence that says where the token goes.
pub fn vault_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "your Mac's Keychain"
    } else if cfg!(windows) {
        "Windows Credential Manager"
    } else {
        "your system keyring"
    }
}

pub fn load() -> Option<String> {
    entry()
        .ok()?
        .get_password()
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

pub fn forget() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn load_for(ws: &str) -> Option<String> {
    entry_for(ws)
        .ok()?
        .get_password()
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

pub fn save_for(ws: &str, token: &str) -> Result<(), String> {
    entry_for(ws)?
        .set_password(token)
        .map_err(|e| e.to_string())
}

pub fn forget_for(ws: &str) -> Result<(), String> {
    match entry_for(ws)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
