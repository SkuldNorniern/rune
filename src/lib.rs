//! Rune: a native desktop browser.
//!
//! The [`app::AppController`] owns all browser state. Web engines sit behind
//! the [`engine`] boundary and report back through typed, generation-tagged
//! events; the UI renders controller snapshots and sends commands.

pub mod app;
pub mod browser;
pub mod engine;
pub mod memory;
pub mod paths;
pub mod storage;
pub mod ui;

#[cfg(test)]
mod test_alloc;
