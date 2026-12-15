//! Local catalog bookmarks and paginated collection actions.
use super::{App, Catalog, Kind, MAX_CATALOG_ITEMS, Query, ResultPage};
use crate::{
    app::{Msg, Page},
    library::Entry,
};
use rune::{FileDialogOptions, Tx};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub searches: Vec<String>,
    pub later: Vec<Bookmark>,
    pub collections: Vec<Bookmark>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub tracks: Vec<String>,
}

#[derive(Default)]
pub struct Shelf {
    pub open: bool,
    pub tab: usize,
    pub collecting: Option<Action>,
    pub cursors: BTreeSet<String>,
    pub updates: Option<String>,
}
#[derive(PartialEq, Clone, Copy)]
pub enum Action {
    Missing,
    Save,
    Sync,
}

impl Catalog {
    pub fn collection_url(&self) -> Option<&str> {
        if let Some(super::Request {
            query: Query::Open(url),
            ..
        }) = &self.request
            && !self.showing_home()
        {
            return Some(url);
        }
        None
    }
}

fn tracks(page: &ResultPage) -> Vec<String> {
    page.items
        .iter()
        .filter(|i| i.kind == Kind::Track)
        .map(|i| i.url.clone())
        .collect()
}

impl App {
    pub fn save_later(&mut self, index: usize) {
        let Some(item) = self
            .catalog
            .result
            .as_ref()
            .and_then(|p| p.items.get(index))
        else {
            return;
        };
        let list = &mut self.settings.saved.later;
        if let Some(at) = list.iter().position(|b| b.url == item.url) {
            list.remove(at);
        } else {
            list.push(Bookmark {
                title: format!("{} · {}", item.title, item.detail),
                url: item.url.clone(),
                tracks: vec![],
            });
        }
        self.save_settings();
    }

    pub fn remember_query(&mut self, input: &str) {
        let list = &mut self.settings.saved.searches;
        list.retain(|q| !q.eq_ignore_ascii_case(input));
        list.insert(0, input.to_owned());
        list.truncate(30);
        self.save_settings();
    }

    pub fn sync_collection(&mut self, index: usize) {
        let Some(watch) = self.settings.saved.collections.get(index) else {
            return;
        };
        let url = watch.url.clone();
        self.catalog.shelf.open = false;
        self.open_catalog(url, false);
        if self.catalog.busy() {
            self.catalog.shelf.collecting = Some(Action::Sync);
        }
    }

    pub fn collect_catalog(&mut self, action: Action) {
        if self.catalog.busy() {
            return;
        }
        let Some(page) = self.catalog.result.as_ref() else {
            return;
        };
        if let Some(cursor) = page.next.clone() {
            if page.items.len() >= MAX_CATALOG_ITEMS || !self.catalog.shelf.cursors.insert(cursor) {
                self.catalog.shelf.collecting = None;
                self.warn("The catalog could not return the entire collection. No saved list was changed.");
                return;
            }
            self.catalog_more();
            if self.catalog.busy() {
                self.catalog.shelf.collecting = Some(action);
            }
            return;
        }
        self.catalog.shelf.collecting = None;
        self.catalog.shelf.cursors.clear();
        let urls = tracks(page);
        if action == Action::Missing {
            let saved = self.library_url_set();
            let pending: BTreeSet<_> = self
                .jobs
                .iter()
                .filter(|j| !j.is_finished())
                .flat_map(|j| [j.url.as_str(), j.original_url.as_str()])
                .map(crate::destination::canonical)
                .collect();
            let missing: BTreeSet<_> = urls
                .into_iter()
                .filter(|url| {
                    let key = crate::destination::canonical(url);
                    !saved.contains(&key) && !pending.contains(&key)
                })
                .collect();
            if missing.is_empty() {
                self.success("All tracks are in the Library or queue.");
                return;
            }
            self.catalog.selected = missing;
            self.prepare_catalog_tracks();
            return;
        }
        let Some(url) = self.catalog.collection_url().map(str::to_owned) else {
            return;
        };
        let record = Bookmark {
            url,
            title: page.title.clone(),
            tracks: urls,
        };
        let saved = &mut self.settings.saved.collections;
        if let Some(item) = saved.iter_mut().find(|i| i.url == record.url) {
            let old: BTreeSet<_> = item.tracks.iter().collect();
            let added: BTreeSet<_> = record
                .tracks
                .iter()
                .filter(|v| !old.contains(v))
                .cloned()
                .collect();
            let suffix = if added.len() == 1 { "" } else { "s" };
            self.catalog.shelf.updates = Some(format!(
                "{} new track{suffix} since the last sync",
                added.len()
            ));
            self.catalog.selected = added;
            *item = record;
        } else {
            saved.push(record);
            self.success("Collection saved. Check for new tracks from Saved.");
        }
        self.save_settings();
    }

    pub fn export_catalog_playlist(&mut self, tx: &mut Tx) {
        let Some(page) = &self.catalog.result else {
            return;
        };
        let mut index = HashMap::new();
        for e in self.history.iter().filter(|e| !self.entry_is_missing(e)) {
            for url in [&e.url, &e.source_url] {
                if !url.is_empty() {
                    index.entry(crate::destination::canonical(url)).or_insert(e);
                }
            }
        }
        let list: Vec<Entry> = tracks(page)
            .iter()
            .filter_map(|url| {
                index
                    .get(&crate::destination::canonical(url))
                    .map(|e| (*e).clone())
            })
            .collect();
        if list.is_empty() {
            self.warn("No matching files in your Library.");
            return;
        }
        let options = FileDialogOptions {
            title: "Export Available Tracks".into(),
            directory: Some(self.settings.output.clone()),
            file_name: Some("playlist.m3u8".into()),
            ..Default::default()
        }
        .filter("M3U8", &["m3u8"]);
        tx.save_file(options, move |s: &mut App, result, _| match result {
            Ok(Some(mut path)) => {
                path.set_extension("m3u8");
                let list = list.clone();
                let work = move || {
                    Msg::LibraryExported(
                        crate::library::export_entries(&path, &list).map(|count| (path, count)),
                    )
                };
                if s.link.is_some() {
                    s.background(work)
                } else {
                    s.apply(work())
                }
            }
            Err(e) => s.error(e.to_string()),
            _ => {}
        })
    }

    pub fn prepare_later(&mut self) {
        let mut urls: Vec<_> = self
            .url
            .text
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        for entry in &self.settings.saved.later {
            if !urls.contains(&entry.url) {
                urls.push(entry.url.clone());
            }
        }
        self.url = rune::TextEdit::new(urls.join(" "));
        self.page = Page::Downloads;
        self.batch_destination = None;
    }
}
