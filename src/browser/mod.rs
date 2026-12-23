//! Browser data model: identities, tabs and navigation input.

pub mod downloads;
pub mod navigation;
pub mod session;
pub mod shortcuts;
pub mod tab;

pub use tab::{Favicon, LoadState, Tab, origin};

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(u64);

        impl $name {
            pub(crate) const fn new(raw: u64) -> Self {
                Self(raw)
            }

            pub const fn get(self) -> u64 {
                self.0
            }
        }
    };
}

id_type!(
    /// A tab, stable for the tab's whole life and never reused in a session.
    TabId
);
id_type!(
    /// An identity: its own cookies, storage, history and permissions.
    ProfileId
);
/// The profile every window uses until profile management exists.
pub const DEFAULT_PROFILE: ProfileId = ProfileId::new(1);

id_type!(
    /// A group of tabs inside a profile. Organisation only, not isolation.
    WorkspaceId
);
