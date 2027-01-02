//! The accounts the Gospels share (gospels.tsv, made by internal/bible/gospelsgen).
use super::numbering::format_range;
use serde::Serialize;
use std::sync::LazyLock;

struct Event {
    title: &'static str,
    /// [first, last] verse of each account.
    accounts: Vec<(i64, i64)>,
}

static EVENTS: LazyLock<Vec<Event>> = LazyLock::new(|| {
    include_str!("gospels.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('\t'))
        .map(|(title, list)| Event {
            title,
            accounts: list
                .split_whitespace()
                .filter_map(|f| {
                    let (a, b) = f.split_once('-')?;
                    Some((a.parse().ok()?, b.parse().ok()?))
                })
                .collect(),
        })
        .collect()
});

/// An event one passage tells and where else the Gospels tell it.
#[derive(Serialize)]
pub struct Account {
    title: &'static str,
    /// The part of the passage that tells it.
    here: String,
    /// The same account elsewhere.
    others: Option<Vec<String>>,
}

/// The accounts told in the verses start to end, in the order they come.
pub fn parallels(start: i64, end: i64) -> Vec<Account> {
    let mut all = Vec::new();
    for e in EVENTS.iter() {
        for (i, &(first, last)) in e.accounts.iter().enumerate() {
            if last < start || first > end {
                continue;
            }
            let others: Vec<String> = e
                .accounts
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, &(a, b))| format_range(a, b))
                .collect();
            all.push((
                first,
                Account {
                    title: e.title,
                    here: format_range(first, last),
                    others: (!others.is_empty()).then_some(others),
                },
            ));
        }
    }
    all.sort_by_key(|(first, _)| *first);
    all.into_iter().map(|(_, a)| a).collect()
}
