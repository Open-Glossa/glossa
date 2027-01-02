//! The change files in the synced copy (ADR 0013). Each device writes only its own, in a directory
//! named by its ID: numbered change files, snapshots that stand for all the changes up to a number,
//! and a marker saying it joined. A forgotten device has a marker in `forgotten/`.
//!
//! This is the folder's side of syncing. What the changes do to the library is the caller's.

use super::blob::Key;
use crate::sealed;
use crate::task::{Fault, Host, Res, Task};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::collections::{BTreeMap, BTreeSet};

const FORMAT: i64 = 1;
const KIND_CHANGE: u8 = b'C';
const KIND_SNAPSHOT: u8 = b'S';
const KIND_JOIN: u8 = b'J';
const FORGOTTEN: &str = "forgotten";
const JOINED: &str = "joined";
/// Where a new marker is written before it is renamed over the old one.
const JOINED_TMP: &str = "joined.new";

#[derive(Deserialize, Default)]
pub struct Spec {
    /// This device, or the one the work is about.
    #[serde(default)]
    device: String,
    /// The device's name, or for a change file its file name.
    #[serde(default)]
    name: String,
    #[serde(default)]
    seq: u64,
    /// The database schema this app has.
    #[serde(default)]
    schema: i64,
    /// The last change file of each device that is already in the library.
    #[serde(default)]
    cursors: BTreeMap<String, u64>,
    /// Devices whose names are known, so their markers need not be read.
    #[serde(default)]
    named: BTreeSet<String>,
}

fn change_name(seq: u64) -> String {
    format!("{seq:08}.chg")
}

fn snap_name(seq: u64) -> String {
    format!("snap-{seq:08}.snap")
}

fn number(digits: &str) -> Option<u64> {
    (digits.len() == 8 && digits.bytes().all(|c| c.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

fn is_device(name: &str) -> bool {
    name.len() == 26
        && name
            .bytes()
            .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
}

/// A device's files.
#[derive(Serialize, Default)]
struct Files {
    changes: BTreeSet<u64>,
    /// In rising order.
    snaps: Vec<u64>,
    max_seq: u64,
    bytes: i64,
}

async fn files(host: &Host, device: &str) -> Res<Files> {
    let mut out = Files::default();
    for (name, size) in host.files(device).await? {
        if let Some(n) = name.strip_suffix(".chg").and_then(number) {
            out.changes.insert(n);
            out.max_seq = out.max_seq.max(n);
        } else if let Some(n) = name
            .strip_prefix("snap-")
            .and_then(|s| s.strip_suffix(".snap"))
            .and_then(number)
        {
            out.snaps.push(n);
        } else {
            continue;
        }
        out.bytes += size;
    }
    out.snaps.sort_unstable();
    Ok(out)
}

async fn forgotten(host: &Host) -> Res<BTreeSet<String>> {
    let all = host.entries(FORGOTTEN).await?;
    Ok(all.into_iter().map(|e| e.0).collect())
}

async fn devices(host: &Host) -> Res<Vec<String>> {
    let mut out: Vec<String> = host
        .entries("")
        .await?
        .into_iter()
        .filter(|(name, _, dir)| *dir && is_device(name))
        .map(|e| e.0)
        .collect();
    out.sort();
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Unit {
    /// A change file's number, or a snapshot's last covered number.
    seq: u64,
    snapshot: bool,
}

/// The files not applied yet, in order, of a device applied up to cursor. A device that is new to
/// another's files starts from its newest snapshot; one that is behind a compaction jumps to it.
fn plan(f: &Files, cursor: u64) -> Result<Vec<Unit>, u64> {
    let mut out = Vec::new();
    let mut next = cursor + 1;
    if cursor == 0
        && let Some(&top) = f.snaps.last()
    {
        out.push(Unit {
            seq: top,
            snapshot: true,
        });
        next = top + 1;
    }
    loop {
        if f.changes.contains(&next) {
            out.push(Unit {
                seq: next,
                snapshot: false,
            });
            next += 1;
        } else if let Some(&through) = f.snaps.iter().rev().find(|&&s| s >= next) {
            out.push(Unit {
                seq: through,
                snapshot: true,
            });
            next = through + 1;
        } else if f.max_seq >= next {
            return Err(next);
        } else {
            return Ok(out);
        }
    }
}

/// What the core reads of a file's text; the rest is the caller's.
#[derive(Deserialize)]
struct Head {
    #[serde(default)]
    format: i64,
    #[serde(default)]
    device: String,
    #[serde(default)]
    device_name: String,
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    schema: i64,
}

#[derive(Serialize)]
struct Fetched {
    device: String,
    seq: u64,
    snapshot: bool,
    body: Box<RawValue>,
}

fn refused(r: sealed::Refused, what: &str) -> Fault {
    Fault::new("refused", format!("{} {what}", r as u32))
}

/// Every file the library has not applied, opened and checked. Nothing is given unless all of them
/// can be.
async fn fetch(host: Host, key: Key, spec: Spec) -> Res<Vec<u8>> {
    let gone = forgotten(&host).await?;
    if gone.contains(&spec.device) {
        return Err(Fault::new("forgotten", ""));
    }
    let mut units = Vec::new();
    for dev in devices(&host).await? {
        if gone.contains(&dev) {
            continue;
        }
        let f = files(&host, &dev).await?;
        let cursor = spec.cursors.get(&dev).copied().unwrap_or(0);
        let wanted = plan(&f, cursor)
            .map_err(|next| Fault::new("missing", format!("{dev}/{}", change_name(next))))?;
        units.extend(wanted.into_iter().map(|u| (dev.clone(), u)));
    }
    let mut out = Vec::new();
    for (dev, u) in units {
        let (kind, name) = if u.snapshot {
            (KIND_SNAPSHOT, format!("{dev}/{}", snap_name(u.seq)))
        } else {
            (KIND_CHANGE, format!("{dev}/{}", change_name(u.seq)))
        };
        let Some(raw) = host.read(name.clone()).await? else {
            return Err(Fault::new("missing", name));
        };
        let plain =
            sealed::open(&key, &raw, kind, dev.as_bytes(), u.seq).map_err(|r| refused(r, &name))?;
        let corrupt = || Fault::new("corrupt", name.clone());
        let body: Box<RawValue> = serde_json::from_slice(&plain).map_err(|_| corrupt())?;
        let head: Head = serde_json::from_str(body.get()).map_err(|_| corrupt())?;
        if head.device != dev || head.seq != u.seq {
            return Err(corrupt());
        }
        if head.format > FORMAT || head.schema > spec.schema {
            return Err(Fault::new("newer", name));
        }
        out.push(Fetched {
            device: dev,
            seq: u.seq,
            snapshot: u.snapshot,
            body,
        });
    }
    json(&out)
}

fn json<T: Serialize>(v: &T) -> Res<Vec<u8>> {
    serde_json::to_vec(v).map_err(|e| Fault::new("io", e.to_string()))
}

fn seal(key: &Key, kind: u8, device: &str, seq: u64, plain: &[u8]) -> Res<Vec<u8>> {
    let mut nonce = [0; 24];
    getrandom::fill(&mut nonce).map_err(|e| Fault::new("io", e.to_string()))?;
    sealed::seal(key, &nonce, kind, device.as_bytes(), seq, plain)
        .ok_or_else(|| Fault::new("io", "sync: could not seal a file"))
}

/// Writes one of this device's files, which must not be there yet.
async fn write(
    host: &Host,
    key: &Key,
    kind: u8,
    device: &str,
    seq: u64,
    name: &str,
    plain: &[u8],
) -> Res<()> {
    let data = seal(key, kind, device, seq, plain)?;
    let path = format!("{device}/{name}");
    if host.create_new(path.clone(), data).await? {
        Ok(())
    } else {
        Err(Fault::new("exists", path))
    }
}

/// The name in a device's marker, if it has one that can be read.
async fn joined_as(host: &Host, key: &Key, device: &str) -> Option<String> {
    let raw = host.read(format!("{device}/{JOINED}")).await.ok()??;
    let plain = sealed::open(key, &raw, KIND_JOIN, device.as_bytes(), 0).ok()?;
    let head: Head = serde_json::from_slice(&plain).ok()?;
    (head.device == device).then_some(head.device_name)
}

/// Leaves this device's marker, so the others list it (and can forget it) as soon as it has joined.
/// Doing it again is harmless, and a forgotten device is not brought back. plain is the marker.
async fn join(host: Host, key: Key, spec: Spec, plain: Vec<u8>) -> Res<Vec<u8>> {
    let device = &spec.device;
    if forgotten(&host).await?.contains(device) {
        return Ok(Vec::new());
    }
    // What a write cut short left behind. Listings ignore it anyway, so failing is no matter.
    if let Ok(all) = host.files(device).await {
        for (name, _) in all {
            if name == JOINED_TMP || name.starts_with(".tmp-") {
                let _ = host.remove(format!("{device}/{name}")).await;
            }
        }
    }
    match joined_as(&host, &key, device).await {
        Some(had) if had == spec.name => {}
        None => {
            let data = seal(&key, KIND_JOIN, device, 0, &plain)?;
            host.create(format!("{device}/{JOINED}"), data).await?;
        }
        // Renamed since it joined: written under another name and renamed over the old marker, so
        // another device listing the folder always finds one.
        Some(_) => {
            write(&host, &key, KIND_JOIN, device, 0, JOINED_TMP, &plain).await?;
            let tmp = format!("{device}/{JOINED_TMP}");
            if let Err(e) = host
                .replace(tmp.clone(), format!("{device}/{JOINED}"))
                .await
            {
                let _ = host.remove(tmp).await;
                return Err(e);
            }
        }
    }
    Ok(Vec::new())
}

/// Writes a snapshot that covers this device's change files up to seq, then removes them and the
/// older snapshots.
async fn compact(host: Host, key: Key, spec: Spec, plain: Vec<u8>) -> Res<Vec<u8>> {
    let (device, seq) = (&spec.device, spec.seq);
    let own = files(&host, device).await?;
    host.remove(format!("{device}/{}", snap_name(seq))).await?;
    write(
        &host,
        &key,
        KIND_SNAPSHOT,
        device,
        seq,
        &snap_name(seq),
        &plain,
    )
    .await?;
    for &n in own.changes.iter().filter(|&&n| n <= seq) {
        host.remove(format!("{device}/{}", change_name(n))).await?;
    }
    for &s in own.snaps.iter().filter(|&&s| s < seq) {
        host.remove(format!("{device}/{}", snap_name(s))).await?;
    }
    Ok(Vec::new())
}

#[derive(Serialize)]
struct Device {
    id: String,
    /// From its marker, for a device not named by the caller.
    name: String,
    files: usize,
    bytes: i64,
}

#[derive(Serialize)]
struct Usage {
    devices: Vec<Device>,
    bytes: i64,
    blob_bytes: i64,
}

/// The devices that have written to the synced copy, and the space it takes.
async fn usage(host: Host, key: Key, spec: Spec) -> Res<Vec<u8>> {
    let gone = forgotten(&host).await?;
    let mut out = Usage {
        devices: Vec::new(),
        bytes: 0,
        blob_bytes: 0,
    };
    for id in devices(&host).await? {
        if gone.contains(&id) {
            continue;
        }
        let f = files(&host, &id).await?;
        let name = match spec.named.contains(&id) {
            true => String::new(),
            false => joined_as(&host, &key, &id).await.unwrap_or_default(),
        };
        out.bytes += f.bytes;
        out.devices.push(Device {
            id,
            name,
            files: f.changes.len() + f.snaps.len(),
            bytes: f.bytes,
        });
    }
    for (name, size, dir) in host.entries("").await? {
        if !dir {
            out.bytes += size;
        } else if name == "blobs" {
            for (_, size, _) in host.entries("blobs").await.unwrap_or_default() {
                out.bytes += size;
                out.blob_bytes += size;
            }
        }
    }
    json(&out)
}

/// Removes a device's files and leaves the marker that tells every device to ignore it.
async fn forget(host: Host, device: String) -> Res<Vec<u8>> {
    host.create(format!("{FORGOTTEN}/{device}"), b"forgotten".to_vec())
        .await?;
    host.remove_all(device).await?;
    Ok(Vec::new())
}

pub fn start(work: &str, key: Key, spec: &Spec, data: Vec<u8>) -> Option<Task> {
    let spec = Spec {
        device: spec.device.clone(),
        name: spec.name.clone(),
        seq: spec.seq,
        schema: spec.schema,
        cursors: spec.cursors.clone(),
        named: spec.named.clone(),
    };
    Some(match work {
        "folder.look" => Task::new(async move |h| {
            let gone = forgotten(&h).await?;
            json(&(gone, devices(&h).await?))
        }),
        "folder.files" => Task::new(async move |h| json(&files(&h, &spec.device).await?)),
        "folder.fetch" => Task::new(move |h| fetch(h, key, spec)),
        "folder.write" => Task::new(async move |h| {
            write(
                &h,
                &key,
                KIND_CHANGE,
                &spec.device,
                spec.seq,
                &change_name(spec.seq),
                &data,
            )
            .await?;
            Ok(Vec::new())
        }),
        "folder.join" => Task::new(move |h| join(h, key, spec, data)),
        "folder.joined_as" => Task::new(async move |h| {
            let name = joined_as(&h, &key, &spec.device).await;
            Ok(name.unwrap_or_default().into_bytes())
        }),
        "folder.compact" => Task::new(move |h| compact(h, key, spec, data)),
        "folder.usage" => Task::new(move |h| usage(h, key, spec)),
        "folder.forget" => Task::new(move |h| forget(h, spec.device)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_stands_for_what_was_compacted() {
        let f = Files {
            changes: [6, 7].into(),
            snaps: vec![3, 5],
            max_seq: 7,
            bytes: 0,
        };
        let unit = |seq, snapshot| Unit { seq, snapshot };
        let from_five = vec![unit(5, true), unit(6, false), unit(7, false)];
        assert_eq!(plan(&f, 0), Ok(from_five.clone()));
        assert_eq!(plan(&f, 2), Ok(from_five));
        assert_eq!(plan(&f, 7), Ok(vec![]));
        let gap = Files {
            changes: [3].into(),
            max_seq: 3,
            ..Files::default()
        };
        assert_eq!(plan(&gap, 1), Err(2));
    }
}
