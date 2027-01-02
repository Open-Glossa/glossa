//! Sync (ADR 0013). The Go app still runs the engine and the transports; the work moved here runs as
//! a task that stops whenever it needs a file in the synced copy, and goes on with the answer.

mod blob;
mod ffi;
mod task;
