//! API keys and tokens in the system keychain: Windows Credential Manager, the macOS Keychain and
//! the Secret Service on Linux. Nothing here writes to a database or file.
//!
//! Entries are read and written exactly as the Go program did (github.com/zalando/go-keyring), so
//! that the keys and sign-ins people saved with it are still there. Android keeps secrets in its
//! own key store, which the app passes to Go.

/// Where one secret is: a service name ("glossa") and a short name such as "apibible.key".
/// Ok(None) means nothing is stored.
pub fn get(service: &str, name: &str) -> Result<Option<String>, String> {
    os::get(service, name)
}

pub fn set(service: &str, name: &str, value: &str) -> Result<(), String> {
    os::set(service, name, value)
}

/// Deleting what is not there succeeds.
pub fn delete(service: &str, name: &str) -> Result<(), String> {
    os::delete(service, name)
}

/// Reads from `service` and, when a name is not there, from `legacy` (the name secrets were filed
/// under before the app was renamed), saving what it finds under the new one.
pub fn get_migrating(service: &str, legacy: &str, name: &str) -> Result<Option<String>, String> {
    if let Some(v) = get(service, name)? {
        return Ok(Some(v));
    }
    if legacy.is_empty() {
        return Ok(None);
    }
    let found = get(legacy, name)?;
    if let Some(v) = &found {
        // If saving fails, the value is still returned and found again next time.
        let _ = set(service, name, v);
    }
    Ok(found)
}

/// Removes the name from both, so a deleted secret does not come back from `legacy`.
pub fn delete_migrating(service: &str, legacy: &str, name: &str) -> Result<(), String> {
    delete(service, name)?;
    if legacy.is_empty() {
        return Ok(());
    }
    delete(legacy, name)
}

#[cfg(target_os = "linux")]
#[path = "keychain_linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "keychain_macos.rs"]
mod os;
#[cfg(windows)]
#[path = "keychain_windows.rs"]
mod os;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod os {
    const NONE: &str = "this device's keychain is not available here";

    pub fn get(_: &str, _: &str) -> Result<Option<String>, String> {
        Err(NONE.into())
    }

    pub fn set(_: &str, _: &str, _: &str) -> Result<(), String> {
        Err(NONE.into())
    }

    pub fn delete(_: &str, _: &str) -> Result<(), String> {
        Err(NONE.into())
    }
}
