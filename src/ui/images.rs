//! Keep decoded icons stable across canvas redraws.

use std::collections::HashMap;
use std::sync::Arc;

use crate::browser::{Favicon, TabId};
use aurea::render::Image;

#[derive(Default)]
pub struct Images {
    icons: HashMap<TabId, (Favicon, Image)>,
}

impl Images {
    pub fn retain(&mut self, tabs: &[crate::app::TabSnapshot]) {
        self.icons
            .retain(|id, _| tabs.iter().any(|tab| tab.id == *id));
    }

    pub fn favicon(&mut self, tab: TabId, icon: &Favicon) -> &Image {
        let cached = self.icons.entry(tab).or_insert_with(|| {
            (
                icon.clone(),
                Image::new(icon.width, icon.height, icon.rgba.to_vec()),
            )
        });
        if cached.0.width != icon.width
            || cached.0.height != icon.height
            || !Arc::ptr_eq(&cached.0.rgba, &icon.rgba)
        {
            *cached = (
                icon.clone(),
                Image::new(icon.width, icon.height, icon.rgba.to_vec()),
            );
        }
        &cached.1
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
        let first = images.favicon(tab, &icon).id();
        assert_eq!(images.favicon(tab, &icon.clone()).id(), first);
        let changed = Favicon::new(1, 1, vec![255, 0, 0, 255]).expect("icon");
        assert_ne!(images.favicon(tab, &changed).id(), first);
        images.retain(&[]);
        assert!(images.icons.is_empty());
    }
}
