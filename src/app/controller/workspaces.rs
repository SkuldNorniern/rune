//! Workspaces: groups of tabs inside one profile. Organisation only; they
//! share the profile's cookies and storage.

use super::{AppController, Workspace};
use crate::browser::{Tab, TabId, WorkspaceId};

impl AppController {
    pub(super) fn add_workspace(&mut self, name: &str) -> WorkspaceId {
        let id = WorkspaceId::new(self.next_workspace);
        self.next_workspace += 1;
        self.workspaces.push(Workspace {
            id,
            name: name.to_string(),
            selected: None,
        });
        id
    }

    pub(super) fn workspace_mut(&mut self, id: WorkspaceId) -> Option<&mut Workspace> {
        self.workspaces.iter_mut().find(|w| w.id == id)
    }

    pub(super) fn workspace_index(&self, id: WorkspaceId) -> Option<usize> {
        self.workspaces.iter().position(|w| w.id == id)
    }

    /// Makes `id` current and shows its remembered tab, or a new one when
    /// it has none.
    pub(super) fn enter_workspace(&mut self, id: WorkspaceId) {
        self.current = id;
        self.selected = None;
        let remembered = self
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .and_then(|w| w.selected)
            .filter(|t| self.tab(*t).is_some_and(|t| t.workspace() == id));
        let target = remembered.or_else(|| self.tabs_in(id).next().map(Tab::id));
        match target {
            Some(tab) => {
                self.select(tab);
            }
            None => self.open_tab(None),
        }
    }

    pub(super) fn create_workspace(&mut self, name: &str) {
        let id = self.add_workspace(name);
        self.switch_workspace(id);
    }

    /// Leaves the current workspace as it is, remembering its selection,
    /// and shows `id`. Nothing is closed or moved.
    pub(super) fn switch_workspace(&mut self, id: WorkspaceId) -> bool {
        if id == self.current || self.workspace_index(id).is_none() {
            return false;
        }
        let leaving = self.current;
        let selected = self.selected;
        if let Some(tab) = selected {
            self.hide(tab);
        }
        if let Some(ws) = self.workspace_mut(leaving) {
            ws.selected = selected;
        }
        self.enter_workspace(id);
        true
    }

    pub(super) fn rename_workspace(&mut self, id: WorkspaceId, name: String) -> bool {
        match self.workspace_mut(id) {
            Some(ws) if ws.name != name => {
                ws.name = name;
                true
            }
            _ => false,
        }
    }

    pub(super) fn delete_workspace(&mut self, id: WorkspaceId, close_tabs: bool) -> bool {
        let Some(index) = self.workspace_index(id) else {
            return false;
        };
        if self.workspaces.len() < 2 {
            return false;
        }
        let fallback = self.workspaces[if index == 0 { 1 } else { index - 1 }].id;
        if self.current == id {
            self.switch_workspace(fallback);
        }
        let tabs: Vec<TabId> = self.tabs_in(id).map(Tab::id).collect();
        for tab in tabs {
            if close_tabs {
                self.remove_tab(tab);
            } else {
                self.place_in(tab, fallback);
            }
        }
        self.workspaces.remove(index);
        true
    }

    pub(super) fn move_tab_to_workspace(&mut self, id: TabId, to: WorkspaceId) -> bool {
        let Some(from) = self.tab(id).map(Tab::workspace) else {
            return false;
        };
        if from == to || self.workspace_index(to).is_none() {
            return false;
        }
        let next = self.neighbour(id);
        if self.selected == Some(id) {
            self.hide(id);
            self.selected = None;
        }
        if let Some(ws) = self.workspace_mut(from)
            && ws.selected == Some(id)
        {
            ws.selected = next;
        }
        self.place_in(id, to);
        if from == self.current && self.selected.is_none() {
            match next {
                Some(next) => {
                    self.select(next);
                }
                None => self.open_tab(None),
            }
        }
        true
    }

    /// Moves a tab to the end of `workspace`'s list. Its view is left as is.
    fn place_in(&mut self, id: TabId, workspace: WorkspaceId) {
        let Some(at) = self.tabs.iter().position(|t| t.id() == id) else {
            return;
        };
        let mut tab = self.tabs.remove(at);
        tab.set_workspace(workspace);
        let end = self
            .tabs
            .iter()
            .rposition(|t| t.workspace() == workspace)
            .map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(end, tab);
        if let Some(ws) = self.workspace_mut(workspace)
            && ws.selected.is_none()
        {
            ws.selected = Some(id);
        }
    }
}
