//! A deterministic engine for tests: records commands, sends nothing on its
//! own. Tests play the engine's part by sending events themselves.

use std::cell::RefCell;
use std::rc::Rc;

use super::{Engine, EngineCapabilities, EngineCommand};

#[derive(Default)]
pub struct FakeEngine {
    commands: Rc<RefCell<Vec<EngineCommand>>>,
}

/// The test's view of what the engine was told.
#[derive(Clone, Default)]
pub struct FakeLog(Rc<RefCell<Vec<EngineCommand>>>);

impl FakeLog {
    /// Everything received since the last call.
    pub fn take(&self) -> Vec<EngineCommand> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

impl FakeEngine {
    pub fn new() -> (Self, FakeLog) {
        let engine = Self::default();
        let log = FakeLog(Rc::clone(&engine.commands));
        (engine, log)
    }
}

impl Engine for FakeEngine {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities::default()
    }

    fn handle(&mut self, command: EngineCommand) {
        self.commands.borrow_mut().push(command);
    }
}
