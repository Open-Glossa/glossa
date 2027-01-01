//! The Secret Service over D-Bus, with the collection, attributes and labels go-keyring used.

use std::collections::HashMap;
use zbus::blocking::{Connection, Proxy, proxy::Builder};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const NAME: &str = "org.freedesktop.secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
const LOGIN: &str = "/org/freedesktop/secrets/collection/login";
const DEFAULT: &str = "/org/freedesktop/secrets/aliases/default";

/// (session, parameters, value, content type)
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

struct Keyring {
    conn: Connection,
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Keyring {
    fn open() -> Result<Keyring, String> {
        Ok(Keyring {
            conn: Connection::session().map_err(text)?,
        })
    }

    fn proxy<'a>(&self, path: &'a str, interface: &'a str) -> Result<Proxy<'a>, String> {
        Builder::new(&self.conn)
            .destination(NAME)
            .and_then(|b| b.path(path))
            .and_then(|b| b.interface(interface))
            .map(|b| b.cache_properties(CacheProperties::No))
            .and_then(|b| b.build())
            .map_err(text)
    }

    fn service(&self) -> Result<Proxy<'static>, String> {
        self.proxy("/org/freedesktop/secrets", SERVICE)
    }

    /// The "login" collection where there is one, else the default.
    fn collection(&self) -> Result<&'static str, String> {
        let all: Vec<OwnedObjectPath> = self
            .service()?
            .get_property("Collections")
            .unwrap_or_default();
        Ok(if all.iter().any(|p| p.as_str() == LOGIN) {
            LOGIN
        } else {
            DEFAULT
        })
    }

    /// Shows the keyring's question, if it has one, and waits for the answer.
    fn prompt(&self, path: &ObjectPath<'_>) -> Result<Option<OwnedValue>, String> {
        if path.as_str() == "/" {
            return Ok(None);
        }
        let prompt = self.proxy(path.as_str(), PROMPT)?;
        let mut answers = prompt.receive_signal("Completed").map_err(text)?;
        prompt.call_method("Prompt", &("",)).map_err(text)?;
        let answer = answers.next().ok_or("the keyring did not answer")?;
        let (_dismissed, result): (bool, OwnedValue) = answer.body().deserialize().map_err(text)?;
        Ok(Some(result))
    }

    fn unlock(&self, path: &str) -> Result<(), String> {
        let object = ObjectPath::try_from(path).map_err(text)?;
        let (mut unlocked, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = self
            .service()?
            .call("Unlock", &(vec![object],))
            .map_err(text)?;
        if let Some(result) = self.prompt(&prompt)?
            && let Ok(more) = Vec::<OwnedObjectPath>::try_from(result)
        {
            unlocked.extend(more);
        }
        if unlocked.len() != 1 || (path != DEFAULT && unlocked[0].as_str() != path) {
            return Err(format!("failed to unlock correct collection '{path}'"));
        }
        Ok(())
    }

    fn find(&self, service: &str, name: &str) -> Result<Option<OwnedObjectPath>, String> {
        let collection = self.collection()?;
        self.unlock(collection)?;
        let search = HashMap::from([("username", name), ("service", service)]);
        let found: Vec<OwnedObjectPath> = self
            .proxy(collection, COLLECTION)?
            .call("SearchItems", &(search,))
            .map_err(text)?;
        Ok(found.into_iter().next())
    }

    fn session(&self) -> Result<OwnedObjectPath, String> {
        let (_, session): (OwnedValue, OwnedObjectPath) = self
            .service()?
            .call("OpenSession", &("plain", Value::from("")))
            .map_err(text)?;
        Ok(session)
    }

    fn close(&self, session: &OwnedObjectPath) {
        if let Ok(p) = self.proxy(session.as_str(), "org.freedesktop.Secret.Session") {
            let _ = p.call_method("Close", &());
        }
    }
}

pub fn get(service: &str, name: &str) -> Result<Option<String>, String> {
    let ring = Keyring::open()?;
    let Some(item) = ring.find(service, name)? else {
        return Ok(None);
    };
    let session = ring.session()?;
    let read = || -> Result<Secret, String> {
        ring.unlock(item.as_str())?;
        ring.proxy(item.as_str(), ITEM)?
            .call("GetSecret", &(&session,))
            .map_err(text)
    };
    let secret = read();
    ring.close(&session);
    String::from_utf8(secret?.2)
        .map(Some)
        .map_err(|_| "the saved secret is not text".into())
}

pub fn set(service: &str, name: &str, value: &str) -> Result<(), String> {
    let ring = Keyring::open()?;
    let session = ring.session()?;
    let write = || -> Result<(), String> {
        let collection = ring.collection()?;
        ring.unlock(collection)?;
        let label = format!("Password for '{name}' on '{service}'");
        let attributes = HashMap::from([("username", name), ("service", service)]);
        let properties = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Value::from(label)),
            (
                "org.freedesktop.Secret.Item.Attributes",
                Value::from(attributes),
            ),
        ]);
        let secret: Secret = (
            session.clone(),
            Vec::new(),
            value.as_bytes().to_vec(),
            "text/plain; charset=utf8".to_string(),
        );
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = ring
            .proxy(collection, COLLECTION)?
            .call("CreateItem", &(properties, secret, true))
            .map_err(text)?;
        ring.prompt(&prompt)?;
        Ok(())
    };
    let done = write();
    ring.close(&session);
    done
}

pub fn delete(service: &str, name: &str) -> Result<(), String> {
    let ring = Keyring::open()?;
    let Some(item) = ring.find(service, name)? else {
        return Ok(());
    };
    let prompt: OwnedObjectPath = ring
        .proxy(item.as_str(), ITEM)?
        .call("Delete", &())
        .map_err(text)?;
    ring.prompt(&prompt)?;
    Ok(())
}
