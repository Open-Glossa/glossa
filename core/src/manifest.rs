//! What a plugin declares and asks to show: plugin.json, its permissions, its forms and its words. Go reads the
//! JSON into its own types and sends them here to be checked. Every message is in plain words for the person.

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};

/// The version of the glossa object that plugins are written against.
const API_VERSION: i64 = 1;

/// The ids of the plugins that ship with OpenGlossa. Only those plugins may use them.
const BUILT_IN_IDS: &[&str] = &[
    "any",
    "readwise",
    "obsidian",
    "zotero",
    "calibre",
    "bookfusion",
    "sync",
    "foldersync",
    "googledrive",
    "audio",
    "lectionaries",
];

const MENU_PLACES: &[&str] = &["note", "sermon", "highlight", "book", "work", "library"];
const COMMAND_WRITES: &[&str] = &[
    "items.write",
    "books.add",
    "links",
    "reading",
    "highlights.edit",
];
const MAX_COMMANDS: usize = 20;
const MAX_COMMAND_ARGS: usize = 12;
const MAX_COMMAND_DESCRIPTION: usize = 300;
const MAX_OAUTH_SCOPES: usize = 20;
/// The most one plugin's download may be.
const MAX_STORE_ZIP_BYTES: i64 = 20 << 20;

/// The permissions that are one word, with what the install screen says about each.
const PLAIN_PERMS: &[(&str, &str)] = &[
    (
        "items.read",
        "Read your notes, sermons, documents and highlights, and your books' titles and authors.",
    ),
    (
        "items.write",
        "Read, add and edit your notes and sermons, but not delete them.",
    ),
    (
        "links",
        "Remember what each note or book is linked to in the other app.",
    ),
    (
        "folder",
        "Read and write files in one folder you choose, but not delete or rename them.",
    ),
    ("folder:read", "Read files in one folder you choose."),
    ("books.add", "Add books to your library."),
    (
        "books.file",
        "Read your book files and send them. OpenGlossa asks you before it sends a personal copy, and never sends one the licence says you can't keep.",
    ),
    (
        "text.read",
        "Read Bible and book text in your library, where the licence allows it.",
    ),
    (
        "folder:sync",
        "Add, replace and delete OpenGlossa's encrypted sync files in one folder you choose. It can't read what is in them.",
    ),
    (
        "secret",
        "Save one key or password in your device's password store.",
    ),
    ("settings", "Save its own settings."),
    (
        "sync",
        "Sync when you press Sync now, and when OpenGlossa opens.",
    ),
    ("cite", "Offer sources for you to cite."),
    (
        "reading",
        "See and set where you are in your books, and how long you read.",
    ),
    (
        "highlights.edit",
        "Edit your highlights and move them to the bin.",
    ),
    (
        "lectionary",
        "Show appointed readings in your reading plans, the Bible and your sermons.",
    ),
    (
        "net:loopback:ask",
        "Talk to one program on this device, at the address you type.",
    ),
    (
        "auth:oauth",
        "Sign you in to one online account through your web browser. It never sees your password.",
    ),
];

/// The permissions a sync plugin may not have: it sees encrypted files and their names, never the person's items.
const SYNC_REFUSED: &[&str] = &[
    "items.read",
    "items.write",
    "links",
    "sync",
    "cite",
    "audio",
    "folder",
    "folder:read",
    "books.add",
    "books.file",
    "text.read",
    "reading",
    "highlights.edit",
    "lectionary",
];

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

static ID: LazyLock<Regex> = LazyLock::new(|| regex(r"^[a-z0-9]+(-[a-z0-9]+)*$"));
static SEMVER: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$",
    )
});
static SPDX: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^[A-Za-z0-9.+-]+( (AND|OR|WITH) [A-Za-z0-9.+-]+)*$"));
/// A host name. Its last label is letters, so an IP address never matches.
static HOST: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^([a-z0-9]([a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,}$"));
static FIELD_ID: LazyLock<Regex> = LazyLock::new(|| regex(r"^[a-z][a-zA-Z0-9]*$"));
static COMMAND_ID: LazyLock<Regex> = LazyLock::new(|| regex(r"^[a-z][a-z0-9]*(_[a-z0-9]+)*$"));
static SHA256: LazyLock<Regex> = LazyLock::new(|| regex(r"^[0-9a-f]{64}$"));
/// Printable ASCII without space, quote or backslash.
static SCOPE: LazyLock<Regex> = LazyLock::new(|| regex(r"^[\x21\x23-\x5b\x5d-\x7e]{1,200}$"));
/// What the interface's own tests keep out of OpenGlossa's words; plugin words get the same check.
static JARGON: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"[a-z]+_[a-z]+|(?-u:\b)[a-z]+\.[a-z_]+\(|(?-u:\b)(undefined|null|NaN)(?-u:\b)|\[object|<[a-zA-Z/!]|&[a-z]+;",
    )
});

/// Go sends an empty list or map as null.
fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Manifest {
    id: String,
    name: String,
    version: String,
    author: String,
    licence: String,
    min_glossa: String,
    api_version: i64,
    kind: String,
    #[serde(deserialize_with = "nullable")]
    permissions: Vec<String>,
    main: String,
    theme: String,
    icon: String,
    description: String,
    sends: String,
    links: String,
    #[serde(deserialize_with = "nullable")]
    menus: Vec<Menu>,
    #[serde(deserialize_with = "nullable")]
    commands: Vec<Command>,
    settings: Option<Card>,
    sync: Option<SyncWords>,
    oauth: Option<OAuth>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Menu {
    id: String,
    label: String,
    #[serde(rename = "where", deserialize_with = "nullable")]
    places: Vec<String>,
    when: String,
    action: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Choice {
    value: String,
    label: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Field {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    label: String,
    help: String,
    scope: String,
    #[serde(deserialize_with = "nullable")]
    options: Vec<Choice>,
    default: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Button {
    id: String,
    label: String,
    when: String,
    action: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Card {
    #[serde(deserialize_with = "nullable")]
    fields: Vec<Field>,
    #[serde(deserialize_with = "nullable")]
    buttons: Vec<Button>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SyncWords {
    button: String,
    open_label: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Command {
    id: String,
    description: String,
    writes: bool,
    #[serde(deserialize_with = "nullable")]
    args: BTreeMap<String, Arg>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Arg {
    #[serde(rename = "type")]
    kind: String,
    description: String,
    #[serde(rename = "enum", deserialize_with = "nullable")]
    choices: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OAuth {
    provider: String,
    auth_url: String,
    token_url: String,
    revoke_url: String,
    #[serde(deserialize_with = "nullable")]
    scopes: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    api_hosts: Vec<String>,
    #[serde(rename = "clientId")]
    client_id: String,
    #[serde(rename = "clientIdField")]
    client_id_field: String,
    client_secret_field: String,
}

/// A dialog a plugin asks OpenGlossa to show, as far as it is checked.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Dialog {
    title: String,
    intro: String,
    #[serde(deserialize_with = "nullable")]
    fields: Vec<DialogField>,
    ok: String,
    cancel: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DialogField {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    label: String,
    help: String,
    #[serde(deserialize_with = "nullable")]
    options: Vec<Choice>,
    #[serde(deserialize_with = "nullable")]
    rows: Vec<MapRow>,
    empty_label: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct MapRow {
    id: String,
    label: String,
    #[serde(deserialize_with = "nullable")]
    options: Vec<Choice>,
}

/// One plugin or theme the store's list names.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StoreEntry {
    id: String,
    name: String,
    kind: String,
    version: String,
    author: String,
    licence: String,
    #[serde(deserialize_with = "nullable")]
    permissions: Vec<String>,
    sha256: String,
    size: i64,
    min_glossa: String,
}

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
    DescribeSignIn {
        oauth: Box<OAuth>,
    },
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
        Request::DescribeSignIn { oauth } => reply.lines = oauth.describe(),
    }
    reply
}

/// s in double quotes, escaped the way Go's %q does it.
pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0b' => out.push_str("\\v"),
            ' '..='~' => out.push(c),
            c if c < ' ' || c == '\x7f' => out.push_str(&format!("\\x{:02x}", c as u32)),
            // A letter before it keeps a combining mark from counting as one that stands alone.
            c if format!("a{c}").escape_debug().count() == 2 => out.push(c),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push('"');
    out
}

/// What is wrong with a piece of text a plugin wants shown: it is not empty, short enough, and in plain words.
fn words(what: &str, text: &str, max: usize) -> Option<String> {
    let t = text.trim();
    let n = t.chars().count();
    if t.is_empty() {
        Some(format!("{what} is empty."))
    } else if n > max {
        Some(format!(
            "{what} is too long: {n} characters, and {max} is the most."
        ))
    } else if JARGON.is_match(t) {
        Some(format!("{what} has code or markup in it. Use plain words."))
    } else {
        None
    }
}

#[derive(Default)]
struct Perm {
    kind: String,
    host: String,
    port: Option<u16>,
}

impl Perm {
    fn parse(s: &str) -> Result<Perm, String> {
        let plain = |kind: &str| Perm {
            kind: kind.into(),
            ..Perm::default()
        };
        if PLAIN_PERMS.iter().any(|(k, _)| *k == s) {
            return Ok(plain(s));
        }
        // audio:<host> lets a plugin add recordings to the Bible audio player, streamed from that host.
        if let Some(rest) = s.strip_prefix("audio:") {
            if !HOST.is_match(rest.strip_prefix("*.").unwrap_or(rest)) {
                return Err(format!(
                    "{}: audio needs a host name such as audio.example.com or *.example.com",
                    quote(s)
                ));
            }
            return Ok(Perm {
                host: rest.into(),
                ..plain("audio")
            });
        }
        if let Some(rest) = s.strip_prefix("net:loopback:") {
            return match rest.parse::<u16>() {
                Ok(p) if p > 0 && p.to_string() == rest => Ok(Perm {
                    port: Some(p),
                    ..plain("net:loopback")
                }),
                _ => Err(format!(
                    "{}: the port must be a number from 1 to 65535",
                    quote(s)
                )),
            };
        }
        if let Some(rest) = s.strip_prefix("net:") {
            if !HOST.is_match(rest) {
                return Err(format!(
                    "{}: net needs one exact host name such as api.example.com (no scheme, port, path or wildcard)",
                    quote(s)
                ));
            }
            return Ok(Perm {
                host: rest.into(),
                ..plain("net")
            });
        }
        Err(format!("{} is not a permission OpenGlossa knows", quote(s)))
    }

    /// One permission in plain words, as the install screen shows it.
    fn describe(&self) -> String {
        if let Some((_, words)) = PLAIN_PERMS.iter().find(|(k, _)| *k == self.kind) {
            return (*words).into();
        }
        match self.kind.as_str() {
            "audio" => match self.host.strip_prefix("*.") {
                Some(rest) => format!(
                    "Play recordings in the Bible audio player from any address under {rest}."
                ),
                None => format!(
                    "Play recordings in the Bible audio player from {}.",
                    self.host
                ),
            },
            "net" => format!("Talk to {}.", self.host),
            _ => format!(
                "Talk to a program on this device (port {}).",
                self.port.unwrap_or_default()
            ),
        }
    }
}

/// The permissions of a manifest, as its checks ask about them. One that cannot be read grants nothing, and so does
/// the whole list, as NewPerms does.
struct Granted {
    kinds: HashSet<String>,
    hosts: HashSet<String>,
}

impl Granted {
    fn new(list: &[String]) -> Granted {
        let mut granted = Granted {
            kinds: HashSet::new(),
            hosts: HashSet::new(),
        };
        for s in list {
            let Ok(p) = Perm::parse(s) else { break };
            match p.kind.as_str() {
                "net" => {
                    granted.hosts.insert(p.host);
                }
                "net:loopback" => {}
                _ => {
                    granted.kinds.insert(p.kind);
                }
            }
        }
        granted
    }

    fn has(&self, kind: &str) -> bool {
        self.kinds.contains(kind)
    }
}

/// A relative path with no "..", no drive and no leading slash.
fn safe_file_name(f: &str) -> bool {
    !f.contains(['\\', ':', '\0']) && f.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

fn version_numbers(v: &str) -> [u64; 3] {
    let v = v.strip_prefix('v').unwrap_or(v);
    let v = v.split(['+', '-']).next().unwrap_or_default();
    let mut out = [0; 3];
    for (slot, s) in out.iter_mut().zip(v.splitn(3, '.')) {
        // A number too big to hold counts as the biggest.
        let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        *slot = s.parse().unwrap_or(if digits { u64::MAX } else { 0 });
    }
    out
}

/// A development build is never too old.
fn too_old(version: &str, min: &str) -> bool {
    !version.is_empty()
        && !version.contains("-dev")
        && version_numbers(version) < version_numbers(min)
}

impl Manifest {
    fn problems(
        &self,
        built_in: bool,
        version: &str,
        cite_reserved: bool,
        cite_offer: bool,
    ) -> Vec<String> {
        let mut out = Vec::new();
        let id = &self.id;
        if id.is_empty() {
            out.push("plugin.json has no id.".into());
        } else if !ID.is_match(id) || id.len() > 40 {
            out.push(format!(
                "The id {} is not allowed: use lowercase letters, digits and single dashes, up to 40 characters.",
                quote(id)
            ));
        } else if !built_in && BUILT_IN_IDS.contains(&id.as_str()) {
            out.push(format!(
                "The id {} belongs to a plugin that comes with OpenGlossa. Choose another.",
                quote(id)
            ));
        }
        if self.name.trim().is_empty() {
            out.push("plugin.json has no name.".into());
        } else {
            out.extend(words("The name", &self.name, 40));
        }
        if !SEMVER.is_match(&self.version) {
            out.push(format!(
                "The version {} is not a version number like 1.0.0.",
                quote(&self.version)
            ));
        }
        if self.author.trim().is_empty() {
            out.push("plugin.json has no author.".into());
        }
        if !SPDX.is_match(&self.licence) {
            out.push(format!(
                "The licence {} is not an SPDX name such as MIT or Apache-2.0.",
                quote(&self.licence)
            ));
        }
        let min = &self.min_glossa;
        if !SEMVER.is_match(min) {
            out.push(format!(
                "minGlossa {} is not a version number like 0.7.0.",
                quote(min)
            ));
        } else if too_old(version, min) {
            out.push(format!(
                "This plugin needs OpenGlossa {min} or newer. This is OpenGlossa {version}."
            ));
        }
        if self.api_version != API_VERSION {
            out.push(format!(
                "This plugin was written for plugin API {}. This OpenGlossa uses API {API_VERSION}.",
                self.api_version
            ));
        }
        if !self.description.is_empty() {
            out.extend(words("The description", &self.description, 300));
        }
        if !self.sends.is_empty() {
            out.extend(words("What it sends", &self.sends, 400));
        }
        let kind = self.kind.as_str();
        match kind {
            "connection" | "tool" | "sync" => {
                if self.main.is_empty() {
                    out.push(format!("A {kind} plugin needs a main file (a .js file)."));
                } else if !self.main.ends_with(".js") {
                    out.push(format!(
                        "main must be a .js file, not {}.",
                        quote(&self.main)
                    ));
                }
                if !self.theme.is_empty() {
                    out.push("Only a theme has a theme file.".into());
                }
            }
            "theme" => {
                if self.theme.is_empty() {
                    out.push("A theme needs a theme file (a .css file).".into());
                } else if !self.theme.ends_with(".css") {
                    out.push(format!(
                        "theme must be a .css file, not {}.",
                        quote(&self.theme)
                    ));
                }
                if !self.main.is_empty() {
                    out.push("A theme has no code, so it has no main file.".into());
                }
                if !self.permissions.is_empty() {
                    out.push("A theme asks for no permissions.".into());
                }
            }
            "" => out.push("plugin.json has no kind (connection, tool, sync or theme).".into()),
            _ => out.push(format!(
                "The kind {} is not one OpenGlossa knows (connection, tool, sync or theme).",
                quote(kind)
            )),
        }
        for f in [&self.main, &self.theme, &self.icon] {
            if !f.is_empty() && !safe_file_name(f) {
                out.push(format!(
                    "The file name {} is not allowed: use a plain path inside the plugin folder.",
                    quote(f)
                ));
            }
        }
        self.check_permissions(cite_reserved, cite_offer, &mut out);
        self.check_sign_in(&mut out);
        self.check_interface(&mut out);
        out
    }

    fn check_permissions(&self, cite_reserved: bool, cite_offer: bool, out: &mut Vec<String>) {
        let mut seen = HashSet::new();
        for s in &self.permissions {
            if !seen.insert(s.as_str()) {
                out.push(format!("The permission {} is listed twice.", quote(s)));
                continue;
            }
            let p = match Perm::parse(s) {
                Ok(p) => p,
                Err(e) => {
                    out.push(format!("{e}."));
                    continue;
                }
            };
            if p.kind == "cite" {
                if cite_reserved {
                    out.push(format!(
                        "A plugin that offers sources to cite uses its id as the start of their keys, and {} is already used for OpenGlossa's own sources. Choose another id.",
                        quote(&self.id)
                    ));
                } else if !cite_offer {
                    out.push("OpenGlossa can cite sources only from the plugins its writing format knows (Zotero), so a plugin cannot offer sources yet.".into());
                }
            }
            if self.kind == "sync" && SYNC_REFUSED.contains(&p.kind.as_str()) {
                out.push(format!(
                    "A sync plugin only sees OpenGlossa's encrypted sync files and their names, so it cannot ask for {}.",
                    quote(s)
                ));
            } else if self.kind != "sync" && p.kind == "folder:sync" {
                out.push("Only a sync plugin can ask for \"folder:sync\".".into());
            }
        }
        if seen.contains("links") {
            if self.links != "device" && self.links != "library" {
                out.push("A plugin with the links permission says whether its links are kept on this device or in the library: \"links\": \"device\" or \"library\".".into());
            }
        } else if !self.links.is_empty() {
            out.push(
                "plugin.json says how links are kept but does not ask for the links permission."
                    .into(),
            );
        }
    }

    fn check_sign_in(&self, out: &mut Vec<String>) {
        let perms = Granted::new(&self.permissions);
        let asks = perms.has("auth:oauth");
        let d = match (&self.oauth, asks) {
            (Some(d), true) => d,
            (None, true) => {
                out.push("A plugin with the auth:oauth permission declares its provider in \"oauth\" (authUrl, tokenUrl, scopes, apiHosts).".into());
                return;
            }
            (Some(_), false) => {
                out.push("plugin.json has an \"oauth\" part but does not ask for the auth:oauth permission.".into());
                return;
            }
            (None, false) => return,
        };
        if self.main.is_empty() {
            out.push("Signing in needs code to use it.".into());
        }
        if !d.provider.is_empty() {
            out.extend(words("The sign-in provider", &d.provider, 40));
        }
        if let Err(e) = web_address("page (authUrl)", &d.auth_url) {
            out.push(e);
        }
        let mut reached = |what: &str, url: &str, why: &str| match web_address(what, url) {
            Err(e) => out.push(e),
            Ok(host) => {
                let asked = host.to_ascii_lowercase();
                if !perms.hosts.contains(&asked) {
                    out.push(format!("OpenGlossa talks to {host} to {why}, so the plugin must also ask for net:{asked}."));
                }
            }
        };
        reached(
            "token address (tokenUrl)",
            &d.token_url,
            "finish signing in",
        );
        if !d.revoke_url.is_empty() {
            reached("sign-out address (revokeUrl)", &d.revoke_url, "sign out");
        }
        if d.scopes.is_empty() {
            out.push("The sign-in lists no scopes. Say what the plugin may ask for.".into());
        }
        if d.scopes.len() > MAX_OAUTH_SCOPES {
            out.push(format!(
                "The sign-in lists {} scopes, and {MAX_OAUTH_SCOPES} is the most.",
                d.scopes.len()
            ));
        }
        let mut seen = HashSet::new();
        for s in &d.scopes {
            if !SCOPE.is_match(s) {
                out.push(format!(
                    "The scope {} is not allowed: it is one word of up to 200 characters, with no spaces or quotes.",
                    quote(s)
                ));
            } else if seen.contains(s) {
                out.push(format!("The scope {} is listed twice.", quote(s)));
            }
            seen.insert(s);
        }
        if d.api_hosts.is_empty() {
            out.push(
                "The sign-in names no apiHosts: the hosts that may be sent requests signed in."
                    .into(),
            );
        }
        for h in &d.api_hosts {
            if !HOST.is_match(h) {
                out.push(format!(
                    "The apiHosts entry {} is not a host name such as api.example.com.",
                    quote(h)
                ));
            } else if !perms.hosts.contains(h) {
                out.push(format!(
                    "The apiHosts entry {} must also be asked for as net:{h}.",
                    quote(h)
                ));
            }
        }
        if d.client_id.is_empty() && d.client_id_field.is_empty() {
            out.push("The sign-in needs a client id: a clientIdField the person fills in, or a clientId shipped with the plugin.".into());
        }
        if d.client_id.len() > 300 || d.client_id.contains([' ', '\t', '\r', '\n', '"', '\\']) {
            out.push("The shipped clientId is not a plain code of up to 300 characters.".into());
        }
        for (id, want, what) in [
            (&d.client_id_field, "text", "client id"),
            (&d.client_secret_field, "secret", "client secret"),
        ] {
            if id.is_empty() {
                continue;
            }
            match self.settings.iter().flat_map(|c| &c.fields).find(|f| f.id == *id) {
                Some(f) if f.kind != want => out.push(format!(
                    "The settings field {} is the {what}, so its type must be {want}.",
                    quote(id)
                )),
                Some(_) => {}
                None => out.push(format!(
                    "The sign-in uses a settings field {} for the {what}, and the settings card has none.",
                    quote(id)
                )),
            }
        }
    }

    fn check_interface(&self, out: &mut Vec<String>) {
        if self.kind == "theme" {
            if !self.menus.is_empty() || self.settings.is_some() || !self.commands.is_empty() {
                out.push("A theme has no menus, commands or settings card.".into());
            }
            return;
        }
        if self.kind == "sync" {
            if !self.menus.is_empty() || self.sync.is_some() {
                out.push("A sync plugin has no menu entries and no sync words: it is only a place to keep files.".into());
            }
            if !self.links.is_empty() {
                out.push("A sync plugin keeps no links.".into());
            }
            if !self.commands.is_empty() {
                out.push("A sync plugin adds no commands.".into());
            }
        }
        self.check_commands(out);
        let perms = Granted::new(&self.permissions);
        let places = MENU_PLACES.join(", ");
        let mut ids = HashSet::new();
        for e in &self.menus {
            let label = quote(&e.label);
            if !FIELD_ID.is_match(&e.id) {
                out.push(format!("A menu entry has a bad id {}.", quote(&e.id)));
            } else if ids.contains(&e.id) {
                out.push(format!("Two menu entries share the id {}.", quote(&e.id)));
            }
            ids.insert(&e.id);
            out.extend(words(&format!("The menu entry {label}"), &e.label, 40));
            if e.places.is_empty() {
                out.push(format!(
                    "The menu entry {label} does not say where it goes ({places})."
                ));
            }
            for w in &e.places {
                if !MENU_PLACES.contains(&w.as_str()) {
                    out.push(format!(
                        "The menu entry {label} goes in {}, which is not a place ({places}).",
                        quote(w)
                    ));
                }
            }
            if !e.when.is_empty() && e.when != "ready" {
                out.push(format!(
                    "The menu entry {label} has the condition {}; only \"ready\" is known.",
                    quote(&e.when)
                ));
            }
            if !e.action.is_empty() {
                if e.action != "sync" {
                    out.push(format!(
                        "The menu entry {label} has the action {}; only \"sync\" is known.",
                        quote(&e.action)
                    ));
                } else if !perms.has("sync") {
                    out.push(format!("The menu entry {label} syncs, so the plugin must ask for the sync permission."));
                } else if e.places != ["work"] {
                    out.push(format!(
                        "The menu entry {label} syncs, so it can only go in work (Documents)."
                    ));
                }
            }
        }
        if let Some(sync) = &self.sync {
            for (what, text) in [
                ("The sync button", &sync.button),
                ("The sync switch", &sync.open_label),
            ] {
                if !text.is_empty() {
                    out.extend(words(what, text, 60));
                }
            }
            if !perms.has("sync") {
                out.push("It sets the words of the sync, so the plugin must ask for the sync permission.".into());
            }
        }
        let Some(card) = &self.settings else { return };
        let mut ids = HashSet::new();
        for f in &card.fields {
            let label = quote(&f.label);
            if !FIELD_ID.is_match(&f.id) {
                out.push(format!("A settings field has a bad id {}.", quote(&f.id)));
            }
            if !ids.insert(&f.id) {
                out.push(format!(
                    "Two settings fields share the id {}.",
                    quote(&f.id)
                ));
            }
            out.extend(words(&format!("The field {label}"), &f.label, 60));
            if !f.help.is_empty() {
                out.extend(words(&format!("The help for {label}"), &f.help, 300));
            }
            if !matches!(f.scope.as_str(), "" | "device" | "library") {
                out.push(format!(
                    "The field {label} has the scope {}; use device or library.",
                    quote(&f.scope)
                ));
            }
            let needs = |perm: &str, why: &str, out: &mut Vec<String>| {
                if !perms.has(perm) {
                    out.push(format!(
                        "The field {label} {why}, so the plugin must ask for the {perm} permission."
                    ));
                }
            };
            match f.kind.as_str() {
                "text" | "checkbox" => {
                    needs("settings", "is kept as a setting", out);
                    if f.kind == "checkbox" && !matches!(f.default.as_str(), "" | "true") {
                        out.push(format!("The default of the tick box {label} can only be \"true\"."));
                    }
                }
                "select" => {
                    needs("settings", "is kept as a setting", out);
                    if f.options.is_empty() {
                        out.push(format!("The choice {label} has no options."));
                    }
                    if !f.default.is_empty() && !f.options.iter().any(|o| o.value == f.default) {
                        out.push(format!("The default of the choice {label} is not one of its options."));
                    }
                    for o in &f.options {
                        out.extend(words(&format!("The option {}", quote(&o.label)), &o.label, 60));
                    }
                }
                "secret" => needs("secret", "holds a key", out),
                "folder" => {
                    if !perms.has("folder") && !perms.has("folder:read") && !perms.has("folder:sync") {
                        needs("folder", "picks a folder", out);
                    }
                }
                "loopback" => {
                    needs("net:loopback:ask", "takes the address of a program on this computer", out);
                    if f.scope == "library" {
                        out.push(format!("The address {label} is on this computer, so its scope is the device."));
                    }
                }
                _ => out.push(format!(
                    "The field {label} has the type {} (use text, secret, select, checkbox, folder or loopback).",
                    quote(&f.kind)
                )),
            }
        }
        for b in &card.buttons {
            let label = quote(&b.label);
            if !FIELD_ID.is_match(&b.id) {
                out.push(format!("A button has a bad id {}.", quote(&b.id)));
            }
            out.extend(words(&format!("The button {label}"), &b.label, 40));
            if !matches!(b.when.as_str(), "" | "ready" | "notReady") {
                out.push(format!(
                    "The button {label} has the condition {}; use ready or notReady.",
                    quote(&b.when)
                ));
            }
            if !b.action.is_empty() && b.action != "syncAll" {
                out.push(format!(
                    "The button {label} has the action {}; only \"syncAll\" is known.",
                    quote(&b.action)
                ));
            } else if !b.action.is_empty() && !perms.has("sync") {
                out.push(format!(
                    "The button {label} syncs, so the plugin must ask for the sync permission."
                ));
            }
        }
        if (!self.menus.is_empty() || !card.buttons.is_empty()) && self.main.is_empty() {
            out.push("Menu entries and buttons need code to answer them.".into());
        }
    }

    fn check_commands(&self, out: &mut Vec<String>) {
        if self.commands.is_empty() {
            return;
        }
        if self.main.is_empty() {
            out.push("Commands need code to answer them.".into());
        }
        if self.commands.len() > MAX_COMMANDS {
            out.push(format!(
                "A plugin adds at most {MAX_COMMANDS} commands, and this one has {}.",
                self.commands.len()
            ));
        }
        let can_write = self
            .permissions
            .iter()
            .any(|p| COMMAND_WRITES.contains(&p.as_str()));
        let mut seen = HashSet::new();
        for c in &self.commands {
            let id = quote(&c.id);
            if !COMMAND_ID.is_match(&c.id) || c.id.len() > 40 {
                out.push(format!(
                    "The command id {id} is not allowed: use lowercase words joined by underscores, up to 40 characters."
                ));
            } else if seen.contains(&c.id) {
                out.push(format!("Two commands share the id {id}."));
            }
            seen.insert(&c.id);
            let d = c.description.trim();
            let n = d.chars().count();
            if d.is_empty() {
                out.push(format!("The command {id} has no description."));
            } else if n > MAX_COMMAND_DESCRIPTION {
                out.push(format!(
                    "The description of the command {id} is too long: {n} characters, and {MAX_COMMAND_DESCRIPTION} is the most."
                ));
            } else if d.contains(['<', '>']) {
                out.push(format!(
                    "The description of the command {id} has markup in it. Use plain words."
                ));
            }
            if c.writes && !can_write {
                out.push(format!(
                    "The command {id} says it writes, but the plugin has no permission that can change your library ({}).",
                    COMMAND_WRITES.join(", ")
                ));
            }
            if c.args.len() > MAX_COMMAND_ARGS {
                out.push(format!(
                    "The command {id} has {} arguments, and {MAX_COMMAND_ARGS} is the most.",
                    c.args.len()
                ));
            }
            for (name, a) in &c.args {
                let argument = format!("The argument {} of the command {id}", quote(name));
                if !COMMAND_ID.is_match(name) || name.len() > 40 {
                    out.push(format!(
                        "{argument} is not allowed: use lowercase words joined by underscores."
                    ));
                }
                if !matches!(a.kind.as_str(), "string" | "number" | "integer" | "boolean") {
                    out.push(format!(
                        "{argument} has the type {} (use string, number, integer or boolean).",
                        quote(&a.kind)
                    ));
                }
                if !a.choices.is_empty() && a.kind != "string" {
                    out.push(format!("{argument} has choices, so its type is string."));
                }
                let n = a.description.trim().chars().count();
                if n == 0 || n > 200 {
                    out.push(format!(
                        "{argument} needs a description of up to 200 characters."
                    ));
                }
            }
        }
    }
}

/// The host of a sign-in address as written, or what is wrong with it. Anything unusual is refused: the address must
/// be https, with a plain host name, no name or password, no other port and no # part.
fn web_address(what: &str, raw: &str) -> Result<String, String> {
    let not_one = || format!("The sign-in {what} {} is not a web address.", quote(raw));
    if raw.is_empty() || raw.chars().any(|c| c.is_ascii_control()) {
        return Err(not_one());
    }
    let (before, fragment) = raw.split_once('#').unwrap_or((raw, ""));
    let Some((scheme, rest)) = before.split_once(':') else {
        return Err(not_one());
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(format!("The sign-in {what} must start with https://."));
    }
    let Some(rest) = rest.strip_prefix("//") else {
        return Err(not_one());
    };
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let path = tail.split('?').next().unwrap_or_default();
    // Every % in the path starts two hex digits.
    let bytes = path.as_bytes();
    let bad_escape = (0..bytes.len()).any(|i| {
        bytes[i] == b'%'
            && !bytes
                .get(i + 1..i + 3)
                .is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit))
    });
    if bad_escape {
        return Err(not_one());
    }
    if authority.contains('@') {
        return Err(format!(
            "The sign-in {what} may not have a name or password in it."
        ));
    }
    if !fragment.is_empty() {
        return Err(format!("The sign-in {what} may not have a # part."));
    }
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(not_one());
    }
    if !HOST.is_match(&host.to_ascii_lowercase()) {
        return Err(format!(
            "The sign-in {what} needs a host name such as accounts.example.com."
        ));
    }
    if !matches!(port, "" | "443") {
        return Err(format!("The sign-in {what} may not use another port."));
    }
    Ok(host.into())
}

impl OAuth {
    fn provider_name(&self) -> String {
        if !self.provider.is_empty() {
            return self.provider.clone();
        }
        // An address that passed the checks: https, then the host.
        match web_address("", &self.auth_url) {
            Ok(host) => host,
            Err(_) => "the provider".into(),
        }
    }

    /// The install screen's lines about what a plugin may ask its provider for, one per scope.
    fn describe(&self) -> Vec<String> {
        let provider = self.provider_name();
        self.scopes
            .iter()
            .map(|s| {
                let words = match s.as_str() {
                    "https://www.googleapis.com/auth/drive.file" => {
                        "see and change only the files in your Google Drive that it creates or that you pick for it."
                    }
                    "https://www.googleapis.com/auth/drive.appdata" => "keep its own hidden data in your Google Drive.",
                    "https://www.googleapis.com/auth/drive.readonly" => {
                        "see all the files in your Google Drive, without changing them."
                    }
                    "https://www.googleapis.com/auth/drive" => "see, change and delete all the files in your Google Drive.",
                    "openid" => "know who you are, so you stay signed in.",
                    "email" => "see your email address.",
                    "profile" => "see your name and picture.",
                    _ => return format!("Once you sign in to {provider}, ask for the permission {s}."),
                };
                format!("Once you sign in to {provider}: {words}")
            })
            .collect()
    }
}

impl StoreEntry {
    /// What is wrong with an entry, so that it cannot be listed.
    fn problem(&self, url_ok: bool) -> Option<String> {
        let why = if !ID.is_match(&self.id) || self.id.len() > 40 {
            "its id is not allowed".into()
        } else if BUILT_IN_IDS.contains(&self.id.as_str()) {
            "its id belongs to a plugin that comes with OpenGlossa".into()
        } else if self.name.trim().is_empty() || self.name.len() > 40 {
            "it has no usable name".into()
        } else if !matches!(self.kind.as_str(), "connection" | "tool" | "sync" | "theme") {
            format!("its kind {} is not one OpenGlossa knows", quote(&self.kind))
        } else if !SEMVER.is_match(&self.version) {
            format!(
                "its version {} is not a version number",
                quote(&self.version)
            )
        } else if !SEMVER.is_match(&self.min_glossa) {
            format!(
                "its minimum OpenGlossa version {} is not a version number",
                quote(&self.min_glossa)
            )
        } else if self.author.trim().is_empty() {
            "it has no author".into()
        } else if !SPDX.is_match(&self.licence) {
            "its licence is not an SPDX name".into()
        } else if !SHA256.is_match(&self.sha256) {
            "its SHA-256 is not valid".into()
        } else if self.size < 1 || self.size > MAX_STORE_ZIP_BYTES {
            "its size is not valid".into()
        } else if self.kind == "theme" && !self.permissions.is_empty() {
            "a theme asks for nothing, but this one lists permissions".into()
        } else if !url_ok {
            "its download address is not one the store uses".into()
        } else {
            return self.permissions.iter().find_map(|p| Perm::parse(p).err());
        };
        Some(why)
    }

    /// How the unpacked plugin differs from what the list promised: its id, kind, version and permissions.
    fn differs(&self, m: &Manifest) -> Option<String> {
        let sorted = |list: &[String]| {
            let mut list = list.to_vec();
            list.sort();
            list
        };
        if m.id != self.id {
            Some(format!(
                "the download is a different plugin from the one listed ({}, not {})",
                m.id, self.id
            ))
        } else if m.kind != self.kind {
            Some(format!(
                "the download is a different kind from the one listed ({}, not {})",
                m.kind, self.kind
            ))
        } else if m.version != self.version {
            Some(format!(
                "the download is version {}, not the version {} that is listed",
                m.version, self.version
            ))
        } else if sorted(&m.permissions) != sorted(&self.permissions) {
            Some("the download asks for different permissions from the ones listed".into())
        } else {
            None
        }
    }
}

impl Dialog {
    fn check(&self) -> Result<(), String> {
        let plain = |what: &str, text: &str, max| words(what, text, max).map_or(Ok(()), Err);
        let options = |list: &[Choice]| {
            list.iter()
                .try_for_each(|o| plain(&format!("The option {}", quote(&o.label)), &o.label, 80))
        };
        plain("The form's title", &self.title, 60)?;
        if !self.intro.is_empty() {
            plain("The form's introduction", &self.intro, 300)?;
        }
        for s in [&self.ok, &self.cancel] {
            if !s.is_empty() {
                plain("A button", s, 30)?;
            }
        }
        if self.fields.is_empty() || self.fields.len() > 12 {
            return Err("a form has from 1 to 12 fields".into());
        }
        let mut seen = HashSet::new();
        for f in &self.fields {
            if !FIELD_ID.is_match(&f.id) || !seen.insert(&f.id) {
                return Err(format!(
                    "the form has a missing, bad or repeated field id {}",
                    quote(&f.id)
                ));
            }
            let label = quote(&f.label);
            plain(&format!("The field {label}"), &f.label, 60)?;
            if !f.help.is_empty() {
                plain(&format!("The help for {label}"), &f.help, 300)?;
            }
            match f.kind.as_str() {
                "text" | "checkbox" | "date" => {}
                "select" | "mapping" => {
                    if f.options.len() > 200 || f.options.is_empty() && f.kind == "select" {
                        return Err(format!("the choice {label} needs from 1 to 200 options"));
                    }
                    options(&f.options)?;
                    if f.kind == "select" {
                        continue;
                    }
                    if f.rows.is_empty() || f.rows.len() > 60 {
                        return Err(format!("the mapping {label} needs from 1 to 60 rows"));
                    }
                    if !f.empty_label.is_empty() {
                        plain("The empty choice", &f.empty_label, 40)?;
                    }
                    for row in &f.rows {
                        if row.id.is_empty() || words("A row", &row.label, 80).is_some() {
                            return Err(format!("a row of {label} has no id or no plain label"));
                        }
                        if row.options.len() > 200 || row.options.is_empty() && f.options.is_empty()
                        {
                            return Err(format!(
                                "the row {} needs from 1 to 200 options",
                                quote(&row.label)
                            ));
                        }
                        options(&row.options)?;
                    }
                }
                _ => {
                    return Err(format!(
                        "the field {label} has the type {} (use select, text, checkbox, date or mapping)",
                        quote(&f.kind)
                    ));
                }
            }
        }
        Ok(())
    }
}
