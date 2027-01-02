//! The questions Go asks the core about a plugin, each answered in one reply.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::manifest::{
    Dialog, Manifest, OAuth, Perm, SYNC_REFUSED, StoreEntry, nullable, quote, words,
};
use crate::{netrules, plugin_items, signin};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Request {
    /// version is this OpenGlossa's. The two cite answers come from the citation code.
    Manifest {
        manifest: Box<Manifest>,
        built_in: bool,
        version: String,
        cite_reserved: bool,
        cite_offer: bool,
    },
    Dialog {
        dialog: Box<Dialog>,
    },
    Words {
        what: String,
        text: String,
        max: usize,
    },
    Perm {
        perm: String,
    },
    /// A file name from outside.
    EntryName {
        name: String,
    },
    /// url_ok says whether the store's network rules let the download address through.
    StoreEntry {
        entry: Box<StoreEntry>,
        url_ok: bool,
    },
    /// Whether a downloaded plugin is the one the list promised.
    StoreMatch {
        entry: Box<StoreEntry>,
        manifest: Box<Manifest>,
    },
    /// May a plugin with these permissions send a request to this address? Go parsed it: it is what connects.
    Fetch {
        scheme: String,
        host: String,
        port: String,
        user: bool,
        #[serde(deserialize_with = "nullable")]
        hosts: Vec<String>,
        #[serde(deserialize_with = "nullable")]
        ports: Vec<u16>,
    },
    /// May a connection be made to the address a name led to?
    Dial {
        ip: String,
        port: u16,
        #[serde(deserialize_with = "nullable")]
        ports: Vec<u16>,
    },
    /// May the store read from this address?
    StoreAddress {
        scheme: String,
        /// The host with its port, and the name alone.
        host: String,
        name: String,
        user: bool,
        allow_http: bool,
        #[serde(deserialize_with = "nullable")]
        hosts: Vec<String>,
    },
    /// An address a person typed for a program on this computer, as Go parsed it.
    Loopback {
        host: String,
        port: String,
    },
    /// The method and the header names of a request.
    RequestHead {
        method: String,
        #[serde(deserialize_with = "nullable")]
        headers: BTreeMap<String, String>,
    },
    /// Whether a reply asks the caller to wait, and for how many seconds.
    LimitReply {
        status: i64,
        retry_after: Option<String>,
        body: String,
    },
    /// The scopes one sign-in asks for.
    Scopes {
        #[serde(deserialize_with = "nullable")]
        declared: Vec<String>,
        asked: Option<Vec<Option<String>>>,
    },
    SignedAddress {
        scheme: String,
        host: String,
        #[serde(deserialize_with = "nullable")]
        hosts: Vec<String>,
    },
    /// What the browser came back with.
    Callback {
        code_error: String,
        code: String,
    },
    TokenReply {
        ok: bool,
        status: i64,
        token_error: String,
        access: String,
        token_type: String,
        expires_in: i64,
    },
    Bearer {
        expires_at: i64,
        now: i64,
        stale: bool,
        same: bool,
        can_refresh: bool,
    },
    /// One step of a plugin's call about items or reading (plugin_items.rs).
    Items {
        name: String,
        #[serde(deserialize_with = "nullable")]
        args: Vec<serde_json::Value>,
        #[serde(deserialize_with = "nullable")]
        ran: Vec<plugin_items::Ran>,
    },
    DescribeSignIn {
        oauth: Box<OAuth>,
    },
}

#[derive(Serialize, PartialEq, Debug)]
pub struct Call {
    pub command: &'static str,
    pub params: serde_json::Value,
}

#[derive(Default, Serialize, PartialEq, Debug)]
pub struct Reply {
    /// What is wrong with a manifest.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    /// What is wrong with a dialog, a text or a permission.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// A permission read: its kind, and the host or port it names.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// A sync plugin may not have this permission.
    #[serde(rename = "syncRefused", skip_serializing_if = "std::ops::Not::not")]
    pub sync_refused: bool,
    /// What the install screen says.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// The seconds a service asks to be left alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<u64>,
    /// The command a plugin's call needs next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<Call>,
    /// What the plugin's call gives back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
    /// The place in the results of the failure that is the call's answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<usize>,
    /// How long an access token lasts.
    #[serde(rename = "lifetimeMs", skip_serializing_if = "Option::is_none")]
    pub lifetime_ms: Option<i64>,
}

pub fn check(request: &Request) -> Reply {
    let mut reply = Reply::default();
    match request {
        Request::Manifest {
            manifest,
            built_in,
            version,
            cite_reserved,
            cite_offer,
        } => {
            reply.problems = manifest.problems(*built_in, version, *cite_reserved, *cite_offer);
        }
        Request::Dialog { dialog } => reply.error = dialog.check().err().unwrap_or_default(),
        Request::Words { what, text, max } => {
            reply.error = words(what, text, *max).unwrap_or_default()
        }
        Request::Perm { perm } => match Perm::parse(perm) {
            Ok(p) => {
                reply.lines = vec![p.describe()];
                reply.sync_refused = SYNC_REFUSED.contains(&p.kind.as_str());
                reply.kind = p.kind;
                reply.host = p.host;
                reply.port = p.port;
            }
            Err(e) => {
                reply.error = e;
                reply.lines = vec![format!("Something OpenGlossa doesn't know ({perm}).")];
            }
        },
        Request::EntryName { name } => match crate::unzip::safe_name(name) {
            Some(clean) => reply.lines = vec![clean],
            None => reply.error = format!("the file name {} is not allowed", quote(name)),
        },
        Request::StoreEntry { entry, url_ok } => {
            reply.error = entry.problem(*url_ok).unwrap_or_default()
        }
        Request::StoreMatch { entry, manifest } => {
            reply.error = entry.differs(manifest).unwrap_or_default()
        }
        Request::Fetch {
            scheme,
            host,
            port,
            user,
            hosts,
            ports,
        } => {
            reply.error = netrules::fetch(scheme, host, port, *user, hosts, ports)
                .err()
                .unwrap_or_default();
        }
        Request::Dial { ip, port, ports } => {
            reply.error = netrules::dial(ip, *port, ports).err().unwrap_or_default()
        }
        Request::StoreAddress {
            scheme,
            host,
            name,
            user,
            allow_http,
            hosts,
        } => {
            reply.error = netrules::store_address(scheme, host, name, *user, *allow_http, hosts)
                .err()
                .unwrap_or_default();
        }
        Request::Loopback { host, port } => match netrules::loopback(host, port) {
            Ok((address, number)) => {
                reply.host = address;
                reply.port = number;
            }
            Err(kind) => reply.kind = kind.into(),
        },
        Request::RequestHead { method, headers } => match netrules::request_head(method, headers) {
            Ok((method, keep)) => {
                reply.kind = method;
                reply.lines = keep;
            }
            Err(e) => reply.error = e,
        },
        Request::LimitReply {
            status,
            retry_after,
            body,
        } => {
            reply.wait = netrules::limit_reply(*status, retry_after.as_deref(), body);
        }
        Request::Scopes { declared, asked } => match signin::scopes(declared, asked.as_deref()) {
            Ok(scopes) => reply.lines = scopes,
            Err(e) => reply.error = e,
        },
        Request::SignedAddress {
            scheme,
            host,
            hosts,
        } => {
            reply.error = signin::signed_address(scheme, host, hosts)
                .err()
                .unwrap_or_default();
        }
        Request::Callback { code_error, code } => {
            reply.error = signin::callback(code_error, code).err().unwrap_or_default()
        }
        Request::TokenReply {
            ok,
            status,
            token_error,
            access,
            token_type,
            expires_in,
        } => match signin::token_reply(*ok, *status, token_error, access, token_type) {
            Ok(()) => reply.lifetime_ms = Some(signin::lifetime_ms(*expires_in)),
            Err(signin::Refused::Spent) => reply.kind = "spent".into(),
            Err(signin::Refused::No(code)) => {
                reply.kind = "refused".into();
                reply.error = code;
            }
            Err(signin::Refused::Unreadable) => reply.kind = "unreadable".into(),
        },
        Request::Bearer {
            expires_at,
            now,
            stale,
            same,
            can_refresh,
        } => {
            reply.kind = signin::bearer(*expires_at, *now, *stale, *same, *can_refresh).into();
        }
        Request::Items { name, args, ran } => match plugin_items::run(name, args, ran) {
            Ok(value) => reply.value = Some(value),
            Err(plugin_items::Stop::Need(command, params)) => {
                reply.call = Some(Call { command, params })
            }
            Err(plugin_items::Stop::Failed(at)) => reply.failed = Some(at),
            Err(plugin_items::Stop::Refused(why)) => reply.error = why,
        },
        Request::DescribeSignIn { oauth } => reply.lines = oauth.describe(),
    }
    reply
}
