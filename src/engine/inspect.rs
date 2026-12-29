//! What the developer tools ask of a page, and what comes back.

use std::collections::HashSet;

pub use celeris::inspect::{CookieFacts, DeclaredValue, MatchedRule, NodeEdit, NodeFacts, NodeRow, RequestEntry, RowKind, SpeedFacts, StorageFacts};

#[derive(Clone, Debug, PartialEq)]
pub enum InspectAsk {
    /// The developer tools look at the page, or no longer do.
    Open(bool),
    /// Runs what was typed at the console's prompt; `node` is the selected element.
    Run { source: String, node: Option<usize> },
    /// The element tree with these nodes unfolded.
    Tree(HashSet<usize>),
    /// The nodes that match a text or a selector.
    Find(String),
    Node(usize),
    Edit { node: usize, edit: NodeEdit },
    Requests,
    /// The text a request got back.
    Reply(u64),
    ClearRequests,
    Storage,
    RemoveItem { key: String, session: bool },
    RemoveCookie(CookieFacts),
    Speed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InspectReply {
    /// The page's elements or its requests are no longer what was last told.
    Changed { page: bool, network: bool },
    Tree(Vec<NodeRow>),
    Found(Vec<usize>),
    /// `None`: the node is gone.
    Node(Option<Box<NodeFacts>>),
    Requests(Vec<RequestEntry>),
    Reply { id: u64, text: Option<String> },
    Storage(StorageFacts),
    Speed(SpeedFacts),
}
