//! Back and Next in the title bar. Places are recorded as they show, once per frame, so every
//! way of changing the page takes part without saying so.

use super::{App, Page, SettingsSection};

/// How many places Back remembers.
const MAX_PLACES: usize = 50;

/// What the window shows, as far as Back and Next go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    page: Page,
    /// The section, in Settings.
    section: Option<SettingsSection>,
    /// The saved shelf is open, in the Catalog.
    saved: bool,
    /// The Catalog's view: a feed, a search or an opened link; 0 before the first one.
    view: u64,
}

#[derive(Default)]
pub struct History {
    current: Option<Place>,
    back: Vec<Place>,
    next: Vec<Place>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Back,
    Next,
}

impl App {
    fn place(&self) -> Place {
        let catalog = self.page == Page::Catalog;
        Place {
            page: self.page,
            section: (self.page == Page::Settings).then_some(self.settings_section),
            saved: catalog && self.catalog.shelf.open,
            view: if catalog { self.catalog.view() } else { 0 },
        }
    }

    /// Records the place on screen when it is not the last one recorded.
    pub fn record_place(&mut self) {
        let now = self.place();
        let Some(last) = self.places.current.replace(now).filter(|last| *last != now) else { return };
        self.places.next.clear();
        // The blank Catalog gives way to its feed; going back to it would only load that again.
        let blank = last.page == Page::Catalog && now.page == Page::Catalog && last.view == 0 && last.saved == now.saved;
        if !blank {
            self.places.back.push(last);
            if self.places.back.len() > MAX_PLACES {
                self.places.back.remove(0);
            }
        }
        let places = &self.places;
        let used: Vec<u64> = places.back.iter().chain(&places.next).chain(&places.current).map(|place| place.view).collect();
        self.catalog.keep_views(&used);
    }

    /// Whether `place` can still be shown and is not the one showing. The views of a removed
    /// extension are gone.
    fn can_show(&self, place: &Place) -> bool {
        let exists = place.page != Page::Catalog || if place.view == 0 { self.catalog.view() == 0 } else { self.catalog.has_view(place.view) };
        exists && Some(*place) != self.places.current
    }

    pub fn can_step(&self, step: Step) -> bool {
        // The full player covers the page: Back closes it.
        if self.player_full && self.player.is_some() {
            return step == Step::Back;
        }
        let places = if step == Step::Back { &self.places.back } else { &self.places.next };
        places.iter().any(|place| self.can_show(place))
    }

    pub fn step(&mut self, step: Step) {
        if self.player_full && self.player.is_some() {
            if step == Step::Back {
                self.player_full = false;
            }
            return;
        }
        self.record_place();
        let target = loop {
            let places = if step == Step::Back { &mut self.places.back } else { &mut self.places.next };
            let Some(place) = places.pop() else { return };
            if self.can_show(&place) {
                break place;
            }
        };
        if let Some(current) = self.places.current {
            let other = if step == Step::Back { &mut self.places.next } else { &mut self.places.back };
            other.push(current);
        }
        match target.page {
            Page::Settings => {
                self.show_settings();
                self.settings_section = target.section.unwrap_or_default();
            }
            Page::Catalog => {
                self.page = Page::Catalog;
                self.dismiss_page_overlays();
                self.catalog.shelf.open = target.saved;
                self.show_catalog_view(target.view);
            }
            page => {
                self.page = page;
                self.dismiss_page_overlays();
                if page == Page::Library {
                    self.refresh_library_files();
                }
            }
        }
        self.places.current = Some(self.place());
    }
}
