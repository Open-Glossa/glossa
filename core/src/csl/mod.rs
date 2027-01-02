//! OpenGlossa's Citation Style Language processor. It is written from the CSL 1.0.2 specification
//! (https://docs.citationstyles.org/en/stable/specification.html) alone; no code from any other
//! processor was read or used. Go (internal/csl)
//! reaches it through ffi.rs.
//!
//! Clusters are given in document order. A note style gives each cluster a note number and the
//! processor works out first, subsequent, ibid, ibid-with-locator and near-note positions.
mod chars;
mod cite;
mod dates;
mod disambig;
mod eval;
mod ffi;
mod item;
mod library;
mod locale;
mod names;
mod processor;
mod punct;
mod rich;
mod sorting;
mod style;
mod text;
mod xml;

pub(crate) use cite::{Book, Manual};
pub(crate) use library::{find as find_style, is_bundled};

/// What a style file says about itself, or why it cannot be used.
pub(crate) fn style_meta(xml: &str) -> Result<style::Style, String> {
    style::Style::load(xml)
}
