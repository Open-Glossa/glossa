//! Reads the secret that cmd/glossa-keyseed saved the way the app saves it (internal/integrations/secrets).
fn main() {
    let service = std::env::var("GLOSSA_KEYRING_SERVICE").expect("set GLOSSA_KEYRING_SERVICE");
    match read(&service, "trial.key") {
        Ok(v) if v == "sk-test-ünï-✓ with spaces" => println!("keys: read the Go app's secret exactly"),
        Ok(v) => println!("keys: WRONG VALUE {v:?}"),
        Err(e) => println!("keys: FAILED {e}"),
    }
}

#[cfg(windows)]
fn read(service: &str, name: &str) -> Result<String, String> {
    // Go files it under the target "service:name", as raw UTF-8. The keyring crate's own defaults are "name.service"
    // and UTF-16, so both have to be overridden.
    let e = keyring::Entry::new_with_target(&format!("{service}:{name}"), service, name).map_err(|e| e.to_string())?;
    String::from_utf8(e.get_secret().map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
fn read(service: &str, name: &str) -> Result<String, String> {
    keyring::Entry::new(service, name).and_then(|e| e.get_password()).map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn read(service: &str, name: &str) -> Result<String, String> {
    use base64::Engine;
    // The Go app writes through /usr/bin/security, which is therefore the program the item trusts. "--native" asks the
    // Keychain directly instead, to see what macOS does then.
    let raw = if std::env::args().any(|a| a == "--native") {
        let b = security_framework::passwords::get_generic_password(service, name).map_err(|e| e.to_string())?;
        String::from_utf8(b).map_err(|e| e.to_string())?
    } else {
        let out = std::process::Command::new("/usr/bin/security").args(["find-generic-password", "-s", service, "-wa", name]).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let enc = raw.strip_prefix("go-keyring-base64:").ok_or("no go-keyring prefix")?;
    String::from_utf8(base64::engine::general_purpose::STANDARD.decode(enc).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
