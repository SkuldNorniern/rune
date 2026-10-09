//! Application state and the commands that change it.

mod controller;

pub use controller::{AppController, Command, Snapshot, TabSnapshot, Viewport, WorkspaceSnapshot};
