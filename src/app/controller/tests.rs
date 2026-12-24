use super::*;
use crate::browser::DEFAULT_PROFILE;
use crate::browser::navigation::NEW_TAB_URL;
use crate::engine::fake::{FakeEngine, FakeLog};

fn controller() -> (AppController, FakeLog) {
    let (engine, log) = FakeEngine::new();
    (AppController::new(Box::new(engine)), log)
}

fn selected(c: &AppController) -> TabId {
    c.selected().expect("a tab is always selected")
}

fn generation_of(log: &FakeLog) -> u64 {
    log.take()
        .into_iter()
        .rev()
        .find_map(|c| match c {
            EngineCommand::Navigate { generation, .. } => Some(generation),
            _ => None,
        })
        .expect("a navigate command")
}

fn go(c: &mut AppController, input: &str) {
    let tab = selected(c);
    c.dispatch(Command::Navigate {
        tab,
        input: input.to_string(),
    });
}

#[test]
fn starts_with_a_new_tab_page_and_no_engine_work() {
    let (c, log) = controller();
    let snap = c.snapshot();
    assert_eq!(snap.tabs.len(), 1);
    assert_eq!(snap.tabs[0].url, NEW_TAB_URL);
    assert_eq!(snap.tabs[0].state, LoadState::Internal);
    assert!(log.take().is_empty());
}

#[test]
fn first_navigation_creates_the_view_once() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "example.com");
    let commands = log.take();
    assert_eq!(
        commands[0],
        EngineCommand::CreateView {
            tab,
            profile: Some(DEFAULT_PROFILE),
        }
    );
    assert!(matches!(
        commands.last(),
        Some(EngineCommand::Navigate { url, .. }) if url == "https://example.com"
    ));
    go(&mut c, "example.org");
    assert!(!log.take().contains(&EngineCommand::CreateView {
        tab,
        profile: Some(DEFAULT_PROFILE),
    }));
}

#[test]
fn late_events_from_older_navigations_are_dropped() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.com");
    let a = generation_of(&log);
    go(&mut c, "b.com");
    go(&mut c, "c.com");
    let current = generation_of(&log);

    let stale = [
        EngineEvent::NavigationCommitted {
            tab,
            generation: a,
            url: "https://a.com".into(),
        },
        EngineEvent::TitleChanged {
            tab,
            generation: a,
            title: "A".into(),
        },
        EngineEvent::NavigationFinished { tab, generation: a },
    ];
    for event in stale {
        assert!(!c.handle_event(event));
    }
    let snap = c.snapshot();
    assert_eq!(snap.tabs[0].url, "https://c.com");
    assert_eq!(snap.tabs[0].state, LoadState::Loading);

    c.handle_event(EngineEvent::TitleChanged {
        tab,
        generation: current,
        title: "C".into(),
    });
    c.handle_event(EngineEvent::NavigationFinished {
        tab,
        generation: current,
    });
    let snap = c.snapshot();
    assert_eq!(snap.tabs[0].title, "C");
    assert_eq!(snap.tabs[0].state, LoadState::Ready);
}

#[test]
fn events_for_a_closed_tab_are_dropped() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.com");
    let generation = generation_of(&log);
    c.dispatch(Command::CloseTab(tab));
    assert!(log.take().contains(&EngineCommand::CloseView { tab }));
    assert!(!c.handle_event(EngineEvent::NavigationFinished { tab, generation }));
    // The window got a fresh tab.
    assert_eq!(c.snapshot().tabs.len(), 1);
    assert_ne!(selected(&c), tab);
}

#[test]
fn stop_makes_the_running_load_stale() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "slow.com");
    let generation = generation_of(&log);
    assert!(c.dispatch(Command::Stop(tab)));
    let stopped = log.take().into_iter().find_map(|c| match c {
        EngineCommand::Stop { tab: t, generation } if t == tab => Some(generation),
        _ => None,
    });
    assert!(stopped.is_some_and(|g| g > generation));
    assert!(!c.handle_event(EngineEvent::LoadFailed {
        tab,
        generation,
        message: "aborted".into(),
    }));
    assert_eq!(c.snapshot().tabs[0].state, LoadState::Ready);
}

#[test]
fn back_and_forward_walk_history() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.com");
    go(&mut c, "b.com");
    log.take();
    assert!(c.dispatch(Command::Back(tab)));
    assert_eq!(c.snapshot().tabs[0].url, "https://a.com");
    assert!(c.dispatch(Command::Back(tab)));
    assert_eq!(c.snapshot().tabs[0].url, NEW_TAB_URL);
    assert!(!c.dispatch(Command::Back(tab)));
    assert!(c.dispatch(Command::Forward(tab)));
    assert!(c.dispatch(Command::Forward(tab)));
    assert_eq!(c.snapshot().tabs[0].url, "https://b.com");
    assert!(!c.snapshot().tabs[0].can_go_forward);
    // A new navigation after going back drops the forward entries.
    c.dispatch(Command::Back(tab));
    go(&mut c, "d.com");
    assert!(!c.snapshot().tabs[0].can_go_forward);
}

#[test]
fn redirects_update_the_url() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.com");
    let generation = generation_of(&log);
    c.handle_event(EngineEvent::NavigationCommitted {
        tab,
        generation,
        url: "https://www.a.com/".into(),
    });
    assert_eq!(c.snapshot().tabs[0].url, "https://www.a.com/");
}

#[test]
fn switching_tabs_hides_and_shows_views() {
    let (mut c, log) = controller();
    let first = selected(&c);
    go(&mut c, "a.com");
    c.dispatch(Command::OpenTab {
        input: Some("b.com".into()),
    });
    let second = selected(&c);
    log.take();
    c.dispatch(Command::SelectTab(first));
    let commands = log.take();
    assert!(commands.contains(&EngineCommand::SetVisible {
        tab: second,
        visible: false
    }));
    assert!(commands.contains(&EngineCommand::SetVisible {
        tab: first,
        visible: true
    }));
}

#[test]
fn closed_tabs_can_be_reopened() {
    let (mut c, _log) = controller();
    go(&mut c, "a.com");
    c.dispatch(Command::OpenTab { input: None });
    let blank = selected(&c);
    let first = c.snapshot().tabs[0].id;
    c.dispatch(Command::CloseTab(first));
    c.dispatch(Command::CloseTab(blank));
    assert!(c.dispatch(Command::ReopenClosedTab));
    assert_eq!(
        c.snapshot().selected_tab().map(|t| t.url.as_str()),
        Some("https://a.com")
    );
    assert!(
        !c.dispatch(Command::ReopenClosedTab),
        "new-tab pages are not remembered"
    );
}

#[test]
fn new_tabs_open_next_to_the_selected_one() {
    let (mut c, _log) = controller();
    let first = selected(&c);
    c.dispatch(Command::OpenTab { input: None });
    let third_pos = selected(&c);
    c.dispatch(Command::SelectTab(first));
    c.dispatch(Command::OpenTab { input: None });
    let order: Vec<TabId> = c.snapshot().tabs.iter().map(|t| t.id).collect();
    assert_eq!(order[0], first);
    assert_eq!(order[2], third_pos);
}

#[test]
fn background_tabs_wait_until_selected() {
    let (mut c, log) = controller();
    let first = selected(&c);
    go(&mut c, "a.com");
    c.dispatch(Command::SelectTab(first));
    log.take();
    assert!(c.dispatch(Command::OpenBackgroundTab {
        url: "https://b.com/".into(),
    }));
    assert_eq!(selected(&c), first);
    assert_eq!(creates(&log.take()), 0);
    let order = c.snapshot().tabs;
    assert_eq!(order.len(), 2);
    assert_eq!(order[1].url, "https://b.com/");
    let background = order[1].id;
    c.dispatch(Command::SelectTab(background));
    assert_eq!(selected(&c), background);
    assert_eq!(creates(&log.take()), 1);
}


#[test]
fn page_background_tabs_keep_the_selection() {
    let (mut c, _log) = controller();
    let opener = selected(&c);
    let before = selected(&c);
    assert!(c.handle_event(EngineEvent::OpenTabRequested {
        tab: opener,
        url: "https://example.com/bg".to_string(),
        background: true,
    }));
    assert_eq!(selected(&c), before);
    assert_eq!(c.snapshot().tabs.len(), 2);
    assert_eq!(c.snapshot().tabs[1].url, "https://example.com/bg");
}
#[test]
fn pages_can_open_web_tabs_but_nothing_else() {
    let (mut c, _log) = controller();
    let opener = selected(&c);
    let request = |url: &str| EngineEvent::OpenTabRequested {
        tab: opener,
        url: url.to_string(),
        background: false,
    };
    assert!(!c.handle_event(request("rune://newtab")));
    assert!(!c.handle_event(request("javascript:alert(1)")));
    assert!(c.handle_event(request("https://example.com/")));
    assert_eq!(c.snapshot().tabs.len(), 2);
    assert_eq!(
        c.snapshot().selected_tab().map(|t| t.url.as_str()),
        Some("https://example.com/")
    );
}

#[test]
fn new_views_get_the_current_viewport() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    let viewport = Viewport {
        x: 232,
        y: 46,
        width: 800,
        height: 600,
    };
    c.dispatch(Command::ResizeViewport(viewport));
    go(&mut c, "a.com");
    let commands = log.take();
    assert_eq!(
        commands[0],
        EngineCommand::CreateView {
            tab,
            profile: Some(DEFAULT_PROFILE),
        }
    );
    assert_eq!(commands[1], viewport.resize(tab));
}

fn records(urls: &[&str], selected: usize) -> WorkspaceRecord {
    WorkspaceRecord {
        name: String::new(),
        profile: Some(DEFAULT_PROFILE),
        tabs: urls
            .iter()
            .map(|u| TabRecord {
                url: u.to_string(),
                title: format!("title of {u}"),
                pinned: u.contains("pin"),
            })
            .collect(),
        selected: Some(selected),
    }
}

fn saved(urls: &[&str], selected: usize) -> Session {
    Session {
        workspaces: vec![records(urls, selected)],
        current: 0,
    }
}

fn urls(c: &AppController) -> Vec<String> {
    c.snapshot().tabs.into_iter().map(|t| t.url).collect()
}

fn creates(commands: &[EngineCommand]) -> usize {
    commands
        .iter()
        .filter(|c| matches!(c, EngineCommand::CreateView { .. }))
        .count()
}

#[test]
fn workspaces_keep_their_own_tabs_and_selection() {
    let (mut c, log) = controller();
    go(&mut c, "a.com");
    let first_ws = c.snapshot().workspace;
    let a = selected(&c);

    c.dispatch(Command::CreateWorkspace {
        name: "Work".into(),
    });
    let snap = c.snapshot();
    assert_eq!(snap.workspaces.len(), 2);
    assert_ne!(snap.workspace, first_ws);
    assert_eq!(urls(&c), [NEW_TAB_URL]);
    assert!(log.take().contains(&EngineCommand::SetVisible {
        tab: a,
        visible: false
    }));

    go(&mut c, "b.com");
    let b = selected(&c);
    log.take();
    assert!(c.dispatch(Command::SwitchWorkspace(first_ws)));
    assert_eq!(selected(&c), a);
    assert_eq!(urls(&c), ["https://a.com"]);
    let commands = log.take();
    assert!(commands.contains(&EngineCommand::SetVisible {
        tab: b,
        visible: false
    }));
    assert!(commands.contains(&EngineCommand::SetVisible {
        tab: a,
        visible: true
    }));
    assert!(
        !commands
            .iter()
            .any(|c| matches!(c, EngineCommand::CloseView { .. }))
    );
}

#[test]
fn moving_a_tab_between_workspaces_keeps_the_page() {
    let (mut c, log) = controller();
    let home = c.snapshot().workspace;
    go(&mut c, "a.com");
    let a = selected(&c);
    c.dispatch(Command::CreateWorkspace {
        name: String::new(),
    });
    let other = c.snapshot().workspace;
    c.dispatch(Command::SwitchWorkspace(home));
    log.take();

    assert!(c.dispatch(Command::MoveTabToWorkspace {
        tab: a,
        workspace: other
    }));
    let commands = log.take();
    assert!(!commands.contains(&EngineCommand::CloseView { tab: a }));
    // The emptied workspace gets a new tab rather than showing nothing.
    assert_eq!(urls(&c), [NEW_TAB_URL]);

    c.dispatch(Command::SwitchWorkspace(other));
    assert!(urls(&c).contains(&"https://a.com".to_string()));
}

#[test]
fn deleting_a_workspace_can_keep_or_close_its_tabs() {
    let (mut c, log) = controller();
    let home = c.snapshot().workspace;
    c.dispatch(Command::CreateWorkspace {
        name: String::new(),
    });
    let keep = c.snapshot().workspace;
    go(&mut c, "kept.com");
    assert!(c.dispatch(Command::DeleteWorkspace {
        workspace: keep,
        close_tabs: false
    }));
    assert_eq!(c.snapshot().workspace, home);
    assert!(urls(&c).contains(&"https://kept.com".to_string()));

    c.dispatch(Command::CreateWorkspace {
        name: String::new(),
    });
    let gone = c.snapshot().workspace;
    go(&mut c, "gone.com");
    let tab = selected(&c);
    log.take();
    assert!(c.dispatch(Command::DeleteWorkspace {
        workspace: gone,
        close_tabs: true
    }));
    assert!(log.take().contains(&EngineCommand::CloseView { tab }));
    assert!(!urls(&c).contains(&"https://gone.com".to_string()));
    assert_eq!(c.snapshot().workspaces.len(), 1);
}

#[test]
fn the_last_workspace_stays() {
    let (mut c, _log) = controller();
    let only = c.snapshot().workspace;
    assert!(!c.dispatch(Command::DeleteWorkspace {
        workspace: only,
        close_tabs: true
    }));
}

#[test]
fn pinned_tabs_lead_the_list() {
    let (mut c, _log) = controller();
    go(&mut c, "a.com");
    c.dispatch(Command::OpenTab {
        input: Some("b.com".into()),
    });
    c.dispatch(Command::OpenTab {
        input: Some("c.com".into()),
    });
    let ids: Vec<TabId> = c.snapshot().tabs.iter().map(|t| t.id).collect();

    c.dispatch(Command::SetPinned {
        tab: ids[2],
        pinned: true,
    });
    assert_eq!(
        urls(&c),
        ["https://c.com", "https://a.com", "https://b.com"]
    );
    c.dispatch(Command::SetPinned {
        tab: ids[1],
        pinned: true,
    });
    assert_eq!(
        urls(&c),
        ["https://c.com", "https://b.com", "https://a.com"]
    );
    c.dispatch(Command::SetPinned {
        tab: ids[2],
        pinned: false,
    });
    assert_eq!(
        urls(&c),
        ["https://b.com", "https://c.com", "https://a.com"]
    );
}

#[test]
fn restore_brings_back_workspaces_and_loads_only_the_current_tab() {
    let (engine, log) = FakeEngine::new();
    let session = Session {
        workspaces: vec![
            records(&["https://a.com", "https://b.com"], 1),
            WorkspaceRecord {
                name: "Work".into(),
                ..records(&["https://w.com"], 0)
            },
        ],
        current: 1,
    };
    let c = AppController::restore(Box::new(engine), session.clone(), Some(DEFAULT_PROFILE));
    assert_eq!(creates(&log.take()), 1);
    assert_eq!(urls(&c), ["https://w.com"]);
    assert_eq!(c.snapshot().workspaces[1].name, "Work");
    assert_eq!(c.session(), session);
}

#[test]
fn restore_loads_only_the_selected_tab() {
    let (engine, log) = FakeEngine::new();
    let session = saved(&["https://a.com", "https://b.com", "https://c.com"], 1);
    let mut c = AppController::restore(Box::new(engine), session, Some(DEFAULT_PROFILE));
    let snap = c.snapshot();
    assert_eq!(snap.tabs.len(), 3);
    assert_eq!(snap.tabs[0].state, LoadState::Unloaded);
    assert_eq!(snap.tabs[1].state, LoadState::Loading);
    assert_eq!(snap.tabs[0].title, "title of https://a.com");
    assert_eq!(creates(&log.take()), 1);

    c.dispatch(Command::SelectTab(snap.tabs[2].id));
    assert_eq!(creates(&log.take()), 1);
    assert_eq!(c.snapshot().tabs[2].state, LoadState::Loading);
}

#[test]
fn session_round_trips_order_pins_and_selection() {
    let session = saved(&["https://pin.com", "rune://newtab", "https://b.com"], 2);
    let c = AppController::restore(
        Box::new(FakeEngine::default()),
        session.clone(),
        Some(DEFAULT_PROFILE),
    );
    assert_eq!(c.session(), session);
    assert!(c.snapshot().tabs[0].pinned);
    assert_eq!(c.snapshot().tabs[1].state, LoadState::Internal);
}

#[test]
fn empty_session_starts_with_a_new_tab() {
    let c = AppController::restore(
        Box::new(FakeEngine::default()),
        Session::default(),
        Some(DEFAULT_PROFILE),
    );
    assert_eq!(c.snapshot().tabs.len(), 1);
}

#[test]
fn revision_moves_only_on_visible_change() {
    let (mut c, _log) = controller();
    let start = c.revision();
    let tab = selected(&c);
    c.dispatch(Command::SelectTab(tab));
    assert_eq!(c.revision(), start);
    go(&mut c, "a.com");
    assert!(c.revision() > start);
}

#[test]
fn crashed_view_is_recreated_on_reload() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.com");
    log.take();
    c.handle_event(EngineEvent::ViewCrashed { tab });
    assert_eq!(c.snapshot().tabs[0].state, LoadState::Crashed);
    c.dispatch(Command::Reload(tab));
    assert!(log.take().contains(&EngineCommand::CreateView {
        tab,
        profile: Some(DEFAULT_PROFILE),
    }));
}

#[test]
fn changing_a_workspace_profile_reloads_its_pages_there() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.com");
    let workspace = c.snapshot().workspace;
    log.take();
    let other = ProfileId::new(2);
    assert!(c.dispatch(Command::SetWorkspaceProfile {
        workspace,
        profile: Some(other)
    }));
    let commands = log.take();
    assert!(commands.contains(&EngineCommand::CloseView { tab }));
    assert!(commands.contains(&EngineCommand::CreateView {
        tab,
        profile: Some(other)
    }));
    assert_eq!(c.snapshot().profile, Some(other));
    // Nothing of the old page's history comes along.
    assert!(!c.snapshot().tabs[0].can_go_back);
}

#[test]
fn moving_a_tab_into_another_profile_loads_it_again() {
    let (mut c, log) = controller();
    let home = c.snapshot().workspace;
    go(&mut c, "a.com");
    let a = selected(&c);
    c.dispatch(Command::CreateWorkspace {
        name: String::new(),
    });
    let work = c.snapshot().workspace;
    c.dispatch(Command::SetWorkspaceProfile {
        workspace: work,
        profile: Some(ProfileId::new(2)),
    });
    c.dispatch(Command::SwitchWorkspace(home));
    log.take();

    c.dispatch(Command::MoveTabToWorkspace {
        tab: a,
        workspace: work,
    });
    assert!(log.take().contains(&EngineCommand::CloseView { tab: a }));
    c.dispatch(Command::SwitchWorkspace(work));
    let snap = c.snapshot();
    let moved = snap.tabs.iter().find(|t| t.id == a).expect("moved tab");
    assert_eq!(moved.url, "https://a.com");
}

#[test]
fn new_workspaces_take_the_current_profile() {
    let (mut c, _log) = controller();
    let workspace = c.snapshot().workspace;
    c.dispatch(Command::SetWorkspaceProfile {
        workspace,
        profile: Some(ProfileId::new(3)),
    });
    c.dispatch(Command::CreateWorkspace {
        name: String::new(),
    });
    assert_eq!(c.snapshot().profile, Some(ProfileId::new(3)));
}

#[test]
fn a_private_window_stays_private() {
    let (engine, log) = FakeEngine::new();
    let mut c = AppController::restore(Box::new(engine), saved(&["https://a.com"], 0), None);
    let workspace = c.snapshot().workspace;
    assert_eq!(c.snapshot().profile, None);
    assert!(!c.dispatch(Command::SetWorkspaceProfile {
        workspace,
        profile: Some(DEFAULT_PROFILE)
    }));
    let tab = selected(&c);
    assert!(
        log.take()
            .contains(&EngineCommand::CreateView { tab, profile: None })
    );
}

#[test]
fn pages_change_their_address_and_navigate_from_script() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.com");
    let generation = generation_of(&log);
    c.handle_event(EngineEvent::NavigationCommitted { tab, generation, url: "https://a.com/".into() });

    // pushState: a new entry, no load.
    log.take();
    assert!(c.handle_event(EngineEvent::PageUrlChanged { tab, generation, url: "https://a.com/next".into(), replace: false }));
    assert!(log.take().iter().all(|command| !matches!(command, EngineCommand::Navigate { .. })));
    let snap = c.snapshot();
    assert_eq!(snap.tabs[0].url, "https://a.com/next");
    assert!(snap.tabs[0].can_go_back);

    // location.replace: loads, taking the current entry.
    assert!(c.handle_event(EngineEvent::PageNavigation { tab, generation, url: "https://b.com/".into(), replace: true }));
    let replaced = generation_of(&log);
    c.handle_event(EngineEvent::NavigationCommitted { tab, generation: replaced, url: "https://b.com/".into() });
    // history.back(): the entry before, which is the first page.
    assert!(c.handle_event(EngineEvent::HistoryStep { tab, generation: replaced, delta: -1 }));
    assert_eq!(c.snapshot().tabs[0].url, "https://a.com/");

    // Only web URLs, and only from the page the tab still shows.
    assert!(!c.handle_event(EngineEvent::PageNavigation { tab, generation: replaced, url: "file:///etc/passwd".into(), replace: false }));
    assert!(!c.handle_event(EngineEvent::PageNavigation { tab, generation, url: "https://c.com/".into(), replace: false }));
}

#[test]
fn a_form_is_sent_in_its_tab_or_in_a_new_one() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.com");
    let generation = generation_of(&log);
    let post = crate::engine::FormPost {
        content_type: "application/x-www-form-urlencoded".into(),
        body: b"password=secret".to_vec(),
        origin: "https://a.com".into(),
        referrer: None,
    };
    assert!(!format!("{post:?}").contains("secret"));
    let form = |url: &str, new_tab| EngineEvent::FormSubmitted { tab, generation, url: url.into(), post: post.clone(), new_tab };
    assert!(!c.handle_event(form("file:///etc/passwd", false)));
    log.take();
    assert!(c.handle_event(form("https://a.com/popup", true)));
    let opened = selected(&c);
    assert_ne!(opened, tab);
    let sent = |commands: Vec<EngineCommand>| commands.into_iter().find_map(|command| match command {
        EngineCommand::Navigate { tab, url, post: Some(post), .. } => Some((tab, url, post)),
        _ => None,
    });
    assert_eq!(sent(log.take()), Some((opened, "https://a.com/popup".into(), post.clone())));
    assert!(c.handle_event(form("https://a.com/session", false)));
    assert_eq!(sent(log.take()), Some((tab, "https://a.com/session".into(), post.clone())));
    // Going there again, as reload does, sends nothing twice.
    assert!(!c.handle_event(form("https://a.com/session", false)), "the page that sent it is gone");
    assert!(c.dispatch(Command::SelectTab(tab)));
    log.take();
    assert!(c.dispatch(Command::Reload(tab)));
    assert!(log.take().iter().any(|command| matches!(command, EngineCommand::Navigate { post: None, .. })));
}

#[test]
fn memory_stop_marks_the_tab_until_it_navigates_again() {
    let (mut c, _log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.com");
    let generation = c.tab(tab).expect("the tab exists").generation();
    assert!(c.handle_event(EngineEvent::MemoryStopped { tab, generation }));
    assert!(c.snapshot().tabs[0].stopped_for_memory);
    // A stale report from an older navigation is ignored.
    c.handle_event(EngineEvent::MemoryStopped { tab, generation: generation + 1 });
    go(&mut c, "b.com");
    let next = c.tab(tab).expect("the tab exists").generation();
    c.handle_event(EngineEvent::NavigationStarted { tab, generation: next });
    assert!(!c.snapshot().tabs[0].stopped_for_memory);
}

#[test]
fn closing_a_page_opened_tab_goes_back_to_its_opener_first() {
    let (mut c, _log) = controller();
    let first = selected(&c);
    c.dispatch(Command::OpenTab { input: None });
    let other = selected(&c);
    c.dispatch(Command::SelectTab(first));
    // The page opens a tab from the first one: it lands next to it, before `other`.
    assert!(c.handle_event(EngineEvent::OpenTabRequested {
        tab: first,
        url: "https://example.com/child".to_string(),
        background: false,
    }));
    let child = selected(&c);
    assert_eq!(c.snapshot().tabs.iter().map(|t| t.id).collect::<Vec<_>>(), vec![first, child, other]);
    c.dispatch(Command::CloseTab(child));
    assert_eq!(selected(&c), first, "the opener comes back before the neighbour");
}

#[test]
fn reload_without_cache_forgets_the_page_before_loading_it() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "fresh.com");
    log.take();
    assert!(c.dispatch(Command::ReloadFresh(tab)));
    let sent = log.take();
    let forget = sent.iter().position(|c| matches!(c, EngineCommand::ForgetCached { tab: t, url } if *t == tab && url.contains("fresh.com")));
    let navigate = sent.iter().position(|c| matches!(c, EngineCommand::Navigate { tab: t, .. } if *t == tab));
    assert!(forget.is_some() && navigate.is_some() && forget < navigate, "the copy is dropped, then the page loads: {sent:?}");
}

#[test]
fn a_site_keeps_its_zoom_and_a_new_visit_starts_at_it() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "zoomed.example");
    assert!(c.dispatch(Command::PageZoom { factor: 1.5 }));
    assert_eq!(c.site_zooms().get("zoomed.example"), Some(&150));
    go(&mut c, "other.example");
    log.take();
    go(&mut c, "zoomed.example");
    let sent = log.take();
    let zoom = sent.iter().position(|c| matches!(c, EngineCommand::PageZoom { tab: t, factor } if *t == tab && (*factor - 1.5).abs() < 0.001));
    let navigate = sent.iter().position(|c| matches!(c, EngineCommand::Navigate { tab: t, .. } if *t == tab));
    assert!(zoom.is_some() && navigate.is_some() && zoom < navigate, "the site's zoom is set before its page loads: {sent:?}");
    assert!(c.dispatch(Command::PageZoom { factor: 1.0 }));
    assert!(!c.site_zooms().contains_key("zoomed.example"), "back to 100% forgets the site's zoom");
}

#[test]
fn going_back_and_forward_returns_to_the_scroll_a_page_was_left_at() {
    let (mut c, log) = controller();
    let tab = selected(&c);
    go(&mut c, "a.example");
    let first = generation_of(&log);
    c.handle_event(EngineEvent::NavigationFinished { tab, generation: first });
    go(&mut c, "b.example");
    let second = generation_of(&log);
    c.handle_event(EngineEvent::NavigationFinished { tab, generation: second });
    c.dispatch(Command::RememberScroll { tab, y: 420.0 });
    assert!(c.dispatch(Command::Back(tab)));
    let back = generation_of(&log);
    c.handle_event(EngineEvent::NavigationFinished { tab, generation: back });
    assert!(!log.take().iter().any(|c| matches!(c, EngineCommand::PageScroll { .. })), "the first page was never scrolled");
    assert!(c.dispatch(Command::Forward(tab)));
    let forward = generation_of(&log);
    c.handle_event(EngineEvent::NavigationFinished { tab, generation: forward });
    let restored = log.take().iter().find_map(|c| match c {
        EngineCommand::PageScroll { tab: t, dy } if *t == tab => Some(*dy),
        _ => None,
    });
    assert_eq!(restored, Some(420.0), "forward returns to where the page was left");
}

#[test]
fn a_reopened_tab_keeps_its_history_place_and_scroll() {
    let (mut c, log) = controller();
    let first = selected(&c);
    go(&mut c, "a.example");
    let g1 = generation_of(&log);
    c.handle_event(EngineEvent::NavigationFinished { tab: first, generation: g1 });
    go(&mut c, "b.example");
    let g2 = generation_of(&log);
    c.handle_event(EngineEvent::NavigationFinished { tab: first, generation: g2 });
    c.dispatch(Command::RememberScroll { tab: first, y: 300.0 });
    assert!(c.dispatch(Command::CloseTab(first)));
    assert!(c.dispatch(Command::ReopenClosedTab));
    let reopened = selected(&c);
    let url = c.snapshot().selected_tab().map(|t| t.url.clone());
    assert!(url.is_some_and(|u| u.contains("b.example")), "the reopened tab shows the page it closed on");
    let g3 = generation_of(&log);
    c.handle_event(EngineEvent::NavigationFinished { tab: reopened, generation: g3 });
    let restored = log.take().iter().find_map(|c| match c {
        EngineCommand::PageScroll { tab: t, dy } if *t == reopened => Some(*dy),
        _ => None,
    });
    assert_eq!(restored, Some(300.0), "the page comes back at the scroll it was closed at");
    assert!(c.dispatch(Command::Back(reopened)), "the reopened tab still has its earlier page to go back to");
}
