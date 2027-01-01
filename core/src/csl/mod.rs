//! OpenGlossa's Citation Style Language processor. It is written from the CSL 1.0.2 specification
//! (https://docs.citationstyles.org/en/stable/specification.html) alone; no code from any other
//! processor was read or used. The apps reach it from Go (internal/csl) through ffi.rs; the web
//! build still uses the Go code there, so a change to either must be made to both.
//!
//! Clusters are given in document order. A note style gives each cluster a note number and the
//! processor works out first, subsequent, ibid, ibid-with-locator and near-note positions.
mod chars;
mod dates;
mod disambig;
mod eval;
mod ffi;
mod item;
mod locale;
mod names;
mod processor;
mod punct;
mod rich;
mod sorting;
mod style;
mod text;
mod xml;
