//! Keep decoded icons stable across canvas redraws.

use std::collections::HashMap;
use std::sync::Arc;

use crate::browser::{Favicon, TabId};
use aurea::render::Image;

struct Cached {
    icon: Favicon,
    image: Image,
    /// Mostly dark pixels: a dark theme puts a light plate behind them.
    dark: bool,
}

#[derive(Default)]
pub struct Images {
    icons: HashMap<TabId, Cached>,
}

impl Images {
    pub fn retain(&mut self, tabs: &[crate::app::TabSnapshot]) {
        self.icons
            .retain(|id, _| tabs.iter().any(|tab| tab.id == *id));
    }

    /// The tab's icon as an image, and whether it is mostly dark.
    pub fn favicon(&mut self, tab: TabId, icon: &Favicon) -> (&Image, bool) {
        let fresh = |icon: &Favicon| Cached {
            icon: icon.clone(),
            image: Image::new(icon.width, icon.height, icon.rgba.to_vec()),
            dark: icon.is_dark(),
        };
        let cached = self.icons.entry(tab).or_insert_with(|| fresh(icon));
        if cached.icon.width != icon.width
            || cached.icon.height != icon.height
            || !Arc::ptr_eq(&cached.icon.rgba, &icon.rgba)
        {
            *cached = fresh(icon);
        }
        (&cached.image, cached.dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redraws_reuse_image_identity_and_new_pixels_replace_it() {
        let mut images = Images::default();
        let tab = TabId::new(1);
        let icon = Favicon::new(1, 1, vec![0, 0, 0, 255]).expect("icon");
        let first = images.favicon(tab, &icon).0.id();
        assert_eq!(images.favicon(tab, &icon.clone()).0.id(), first);
        let changed = Favicon::new(1, 1, vec![255, 0, 0, 255]).expect("icon");
        assert_ne!(images.favicon(tab, &changed).0.id(), first);
        images.retain(&[]);
        assert!(images.icons.is_empty());
    }
}
