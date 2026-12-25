//! Catalog browsing uses an installed metadata extension and keeps track selection in the UI.

use crate::{app::{App, Msg, Page}, extensions::{self, Fill}, library, protocol, runner::{self, JobEvent, JobHandle}, store::Installed};
use reqwest::{Url, blocking::Client};
use crate::compat::{Image, TextEdit};
use serde::Deserialize;
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, sync::{Arc, LazyLock}, time::Duration};

pub const MISSING_CATALOG_EXTENSION: &str = "No catalog extension found for this link. Install a compatible extension.";
const DEFAULT_CATALOG_PROVIDER: &str = "spotify-web";

const ARTWORK_WORKERS: usize = 6;
const ARTWORK_CACHE: usize = 192;
const ARTWORK_BYTES: u64 = 2 << 20;
/// How many earlier views keep their results; older ones load again when shown.
const MAX_KEPT_RESULTS: usize = 20;
const MAX_CATALOG_ITEMS: usize = 10000;
const MAX_FEED_SECTIONS: usize = 32;
const CATALOG_TIMEOUT: Duration = Duration::from_secs(45);
static ARTWORK_CLIENT: LazyLock<Option<Client>> = LazyLock::new(|| {
    Client::builder().https_only(true).timeout(Duration::from_secs(10))
        .user_agent(concat!("Flacora/", env!("CARGO_PKG_VERSION"))).build().ok()
});

use crate::track_links;
pub mod shelf;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Track,
    Album,
    Playlist,
    Artist,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Track => "Track",
            Self::Album => "Album",
            Self::Playlist => "Playlist",
            Self::Artist => "Artist",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            Self::Track => "Tracks",
            Self::Album => "Albums",
            Self::Playlist => "Playlists",
            Self::Artist => "Artists",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Item {
    pub kind: Kind,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    pub url: String,
    pub artwork: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ResultPage {
    pub title: String,
    #[serde(default)]
    pub note: String,
    pub items: Vec<Item>,
    pub next: Option<String>,
    pub artwork: Option<String>,
    #[serde(default)]
    pub sections: Vec<FeedSection>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FeedSection {
    pub title: String,
    pub urls: Vec<String>,
}

impl ResultPage {
    /// The kinds on the page, in the order it shows them.
    pub fn kinds(&self) -> impl Iterator<Item = Kind> + '_ {
        [Kind::Track, Kind::Album, Kind::Playlist, Kind::Artist].into_iter().filter(|kind| self.items.iter().any(|item| item.kind == *kind))
    }

    /// The page's own cover, or its first item's.
    pub fn cover(&self) -> Option<String> {
        self.artwork.clone().or_else(|| self.items.iter().find_map(|item| item.artwork.clone()))
    }

    fn validate_sections(&mut self) {
        let items: BTreeSet<_> = self.items.iter().map(|item| item.url.as_str()).collect();
        self.sections.truncate(MAX_FEED_SECTIONS);
        for section in &mut self.sections {
            let mut seen = BTreeSet::new();
            section.urls.retain(|url| items.contains(url.as_str()) && seen.insert(url.clone()));
        }
        self.sections.retain(|section| !section.title.trim().is_empty() && !section.urls.is_empty());
    }

    fn append(&mut self, mut page: Self) {
        let mut seen: BTreeSet<_> = self.items.iter().map(|item| item.url.clone()).collect();
        let room = MAX_CATALOG_ITEMS.saturating_sub(self.items.len());
        self.items.extend(page.items.drain(..).filter(|item| seen.insert(item.url.clone())).take(room));
        self.next = page.next;
        self.note = page.note;
        for section in page.sections {
            if let Some(current) = self.sections.iter_mut().find(|current| current.title == section.title) {
                current.urls.extend(section.urls);
            } else {
                self.sections.push(section);
            }
        }
        self.validate_sections();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_and_youtube_music_collections_go_to_catalog_and_tracks_go_to_resolvers() {
        for catalog in [
            "https://music.apple.com/id/new", "https://music.apple.com/us/album/hey-jude/1441133100",
            "https://music.youtube.com/explore", "https://music.youtube.com/browse/MPREb_EB1GQowDeAh",
            "https://music.youtube.com/playlist?list=OLAK5uy_example",
        ] {
            assert!(is_catalog_url(catalog), "{catalog}");
        }
        for track in [
            "https://music.apple.com/us/album/hey-jude/1441133100?i=1441133277",
            "https://music.apple.com/us/song/hey-jude/1441133277",
            "https://music.youtube.com/watch?v=KQetemT1sWc&list=OLAK5uy_example",
        ] {
            assert!(!is_catalog_url(track), "{track}");
        }
    }

    #[test]
    fn an_appended_feed_page_extends_its_shelf_without_duplicate_cards() {
        let feed = |ids: &[&str]| {
            let urls: Vec<_> = ids.iter().map(|id| format!("https://www.qobuz.com/playlist/{id}")).collect();
            ResultPage {
                title: "Qobuz Home".into(),
                items: urls.iter().map(|url| Item {
                    kind: Kind::Playlist, title: "Playlist".into(), detail: String::new(), url: url.clone(), artwork: None,
                }).collect(),
                sections: vec![FeedSection { title: "Featured Playlists".into(), urls }],
                note: String::new(),
                next: Some("50".into()),
                artwork: None,
            }
        };
        let mut first = feed(&["1", "2"]);
        let mut next = feed(&["2", "3"]);
        next.next = Some("100".into());
        first.append(next);
        assert_eq!(first.sections.len(), 1);
        assert_eq!(first.items.len(), 3);
        assert!(first.sections[0].urls.iter().map(String::as_str).eq(first.items.iter().map(|item| item.url.as_str())));
        assert_eq!(first.next.as_deref(), Some("100"));
    }
}

/// The kind of page a catalog request brings, for placeholders of the same shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loading {
    /// A provider's feed: shelves of cards.
    Home,
    /// Search results: track rows, then card grids.
    Search,
    /// A link: mostly a collection's track rows.
    Open,
}

#[derive(Clone, PartialEq)]
enum Query {
    Open(String),
    Search(String),
    Home,
}

impl Query {
    fn is_home(&self) -> bool {
        match self {
            Self::Home => true,
            Self::Open(url) => valid_url(url).is_some_and(|url| matches!(url.path().trim_end_matches('/'), "" | "/browse" | "/home")),
            Self::Search(_) => false,
        }
    }
}

#[derive(Clone, PartialEq)]
struct Request {
    provider: String,
    query: Query,
}

/// A feed, search or opened link the Catalog showed, for Back and Next. The one showing has its
/// results in [`Catalog`].
struct View {
    request: Request,
    input: String,
    result: Option<ResultPage>,
    selected: BTreeSet<String>,
}

struct OwnedProcess(JobHandle);

impl Drop for OwnedProcess {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

struct Pending {
    id: u64,
    request: Request,
    cursor: Option<String>,
    append: bool,
    process: OwnedProcess,
    result: Option<ResultPage>,
    error: Option<String>,
}

#[derive(Default)]
pub struct Catalog {
    pub shelf: shelf::Shelf,
    pub input: TextEdit,
    pub provider: Option<String>,
    pub result: Option<ResultPage>,
    pub selected: BTreeSet<String>,
    /// The one kind of result to show; every kind for `None`. Kept from one search to the next.
    pub only: Option<Kind>,
    pub error: Option<String>,
    request: Option<Request>,
    last_failed: Option<(Request, Option<String>)>,
    views: BTreeMap<u64, View>,
    /// The view showing; 0 for none.
    view: u64,
    last_view: u64,
    pending: Option<Pending>,
    serial: u64,
    artwork: BTreeMap<String, Option<Image>>,
    artwork_queue: VecDeque<String>,
    artwork_cached: VecDeque<String>,
    artwork_loading: usize,
}

fn valid_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    (url.scheme() == "https" && url.username().is_empty() && url.password().is_none() && url.port().is_none())
        .then_some(url)
}

pub fn is_catalog_url(value: &str) -> bool {
    let Some(url) = valid_url(value) else { return false };
    if track_links::is_collection(&url) {
        return true;
    }
    let Some(host) = url.host_str() else { return false };
    if host == "music.youtube.com" {
        return matches!(url.path().trim_end_matches('/'), "" | "/home" | "/explore" | "/search")
            || url.path().starts_with("/browse/");
    }
    if matches!(host, "music.apple.com" | "geo.music.apple.com" | "itunes.apple.com") {
        let mut parts = url.path_segments().into_iter().flatten().filter(|part| !part.is_empty());
        let first = parts.next();
        let route = if first.is_some_and(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic())) {
            parts.next()
        } else {
            first
        };
        return matches!(route, None | Some("browse" | "home" | "new" | "search"));
    }
    let browse_host = ["open.spotify.com", "tidal.com", "deezer.com", "qobuz.com"]
        .into_iter()
        .chain(crate::services::AMAZON_HOSTS.iter().copied())
        .any(|domain| host == domain || host.strip_suffix(domain).is_some_and(|part| part.ends_with('.')));
    if browse_host && (matches!(url.path().trim_end_matches('/'), "" | "/browse" | "/home")
        || url.path_segments().into_iter().flatten().any(|part| matches!(part, "search" | "user-playlists")))
    {
        return true;
    }
    if !(host == "qobuz.com" || host.ends_with(".qobuz.com")) {
        return false;
    }
    let has_track = url.fragment().is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()));
    !has_track && url.path_segments().into_iter().flatten()
        .any(|part| matches!(part, "album" | "playlist" | "playlists" | "artist" | "interpreter"))
}

impl Catalog {
    pub(crate) fn fixture_collection(&mut self, url: &str) {
        self.input = TextEdit::new(url);
        let request = Request { provider: self.provider.clone().unwrap_or_default(), query: Query::Open(url.into()) };
        self.enter_view(&request);
        self.request = Some(request);
    }

    pub fn select_provider(&mut self, id: String) {
        self.cancel();
        self.leave_view();
        self.clear_artwork_queue();
        self.clear_failed_artwork();
        self.provider = Some(id);
        self.result = None;
        self.request = None;
        self.last_failed = None;
        self.selected.clear();
        self.error = None;
    }

    pub fn clear_for_removed(&mut self, id: &str) {
        if self.active_extension() == Some(id) {
            self.cancel();
        }
        if self.provider.as_deref() == Some(id) {
            self.clear_artwork_queue();
            self.clear_failed_artwork();
            self.provider = None;
            self.result = None;
            self.request = None;
            self.last_failed = None;
            self.selected.clear();
            self.error = None;
        }
        self.views.retain(|_, view| view.request.provider != id);
        if !self.views.contains_key(&self.view) {
            self.view = 0;
        }
        if self.last_failed.as_ref().is_some_and(|(req, _)| req.provider == id) {
            self.last_failed = None;
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// Turns the pretended request into a failed one, for a scene.
    pub fn pretend_failure(&mut self, error: &str) {
        if let Some(pending) = self.pending.take() {
            self.last_failed = Some((pending.request, None));
            self.error = Some(error.into());
        }
    }

    /// Puts a request for `loading` in flight with no process behind it, for scenes.
    pub fn pretend_loading(&mut self, provider: &str, loading: Loading) {
        let query = match loading {
            Loading::Home => Query::Home,
            Loading::Search => Query::Search("Golden".into()),
            Loading::Open => Query::Open("https://example.com/playlist/1".into()),
        };
        self.pending = Some(Pending {
            id: 0,
            request: Request { provider: provider.into(), query },
            cursor: None,
            append: false,
            process: OwnedProcess(JobHandle::detached()),
            result: None,
            error: None,
        });
    }

    /// What the request in flight shows once it is done, unless it adds to the current page.
    pub fn loading(&self) -> Option<Loading> {
        let pending = self.pending.as_ref().filter(|pending| !pending.append)?;
        Some(match &pending.request.query {
            query if query.is_home() => Loading::Home,
            Query::Search(_) => Loading::Search,
            _ => Loading::Open,
        })
    }

    pub fn showing_home(&self) -> bool {
        self.result.as_ref().is_some_and(|page| !page.sections.is_empty())
            || self.request.as_ref().is_some_and(|request| request.query.is_home())
    }

    /// The kind `page` is narrowed to: the chosen one, when the page has it among others.
    pub fn only_on(&self, page: &ResultPage) -> Option<Kind> {
        self.only.filter(|only| !self.showing_home() && page.kinds().count() > 1 && page.kinds().any(|kind| kind == *only))
    }

    pub fn view(&self) -> u64 {
        self.view
    }

    pub fn has_view(&self, id: u64) -> bool {
        self.views.contains_key(&id)
    }

    /// Drops the views Back and Next no longer reach.
    pub fn keep_views(&mut self, used: &[u64]) {
        let current = self.view;
        self.views.retain(|id, _| *id == current || used.contains(id));
    }

    pub fn can_retry(&self) -> bool {
        self.last_failed.is_some() && !self.busy()
    }

    pub fn running_extension(&self, id: &str) -> bool {
        self.active_extension() == Some(id)
    }

    pub fn active_extension(&self) -> Option<&str> {
        self.pending.as_ref().map(|pending| pending.request.provider.as_str())
    }

    pub fn cancel(&mut self) {
        self.shelf.collecting = None;
        if let Some(pending) = self.pending.take() {
            pending.process.0.cancel();
        }
    }

    /// Puts the results on screen away with their view, leaving none showing.
    fn leave_view(&mut self) {
        let id = std::mem::take(&mut self.view);
        let Some(view) = self.views.get_mut(&id) else { return };
        view.result = self.result.take();
        view.selected = std::mem::take(&mut self.selected);
        let kept: Vec<u64> = self.views.iter().filter(|(_, view)| view.result.is_some()).map(|(id, _)| *id).collect();
        for id in kept.iter().take(kept.len().saturating_sub(MAX_KEPT_RESULTS)) {
            if let Some(view) = self.views.get_mut(id) {
                view.result = None;
            }
        }
    }

    /// Starts a view for `request`, unless it is the one showing.
    fn enter_view(&mut self, request: &Request) {
        if self.views.get(&self.view).is_some_and(|view| view.request == *request) {
            return;
        }
        self.leave_view();
        self.last_view += 1;
        self.view = self.last_view;
        let view = View { request: request.clone(), input: self.input.text.clone(), result: None, selected: BTreeSet::new() };
        self.views.insert(self.view, view);
    }

    /// Shows an earlier view again. Returns its request when the results have to be loaded.
    fn restore_view(&mut self, id: u64) -> Option<Request> {
        self.cancel();
        self.clear_artwork_queue();
        self.clear_failed_artwork();
        self.leave_view();
        let view = self.views.get_mut(&id)?;
        self.view = id;
        self.input = TextEdit::new(&view.input);
        self.provider = Some(view.request.provider.clone());
        self.selected = std::mem::take(&mut view.selected);
        self.result = view.result.take();
        self.request = self.result.is_some().then(|| view.request.clone());
        self.last_failed = None;
        self.error = None;
        self.shelf.updates = None;
        self.shelf.cursors.clear();
        self.result.is_none().then(|| view.request.clone())
    }

    pub fn artwork(&self, url: &str) -> Option<&Image> {
        self.artwork.get(url)?.as_ref().filter(|image| image.error().is_none())
    }

    fn clear_artwork_queue(&mut self) {
        for url in self.artwork_queue.drain(..) {
            self.artwork.remove(&url);
        }
    }

    fn clear_failed_artwork(&mut self) {
        let queued: BTreeSet<&str> = self.artwork_queue.iter().map(String::as_str).collect();
        self.artwork.retain(|url, img| img.is_some() || queued.contains(url.as_str()));
        self.artwork_cached.retain(|url| self.artwork.contains_key(url));
    }

    pub fn event(&mut self, id: u64, event: JobEvent) {
        let Some(pending) = self.pending.as_mut().filter(|p| p.id == id) else { return };
        match event {
            JobEvent::Line(line) => {
                if let Some(json) = line.strip_prefix(protocol::PREFIX)
                    && let Ok(mut data) = serde_json::from_str::<serde_json::Value>(json)
                    && data["event"] == "catalog"
                    && let Ok(mut page) = serde_json::from_value::<ResultPage>(data["page"].take())
                {
                    let mut seen = BTreeSet::new();
                    page.items.retain(|item| {
                        !item.title.trim().is_empty()
                            && valid_url(&item.url).is_some()
                            && seen.insert(item.url.clone())
                    });
                    page.items.truncate(250);
                    page.validate_sections();
                    pending.result = Some(page);
                } else if let Some(error) = protocol::error_line(&line) {
                    pending.error = Some(error);
                }
            }
            JobEvent::Exit(exit) => {
                let pending = self.pending.take().unwrap();
                if let (Ok(0), Some(next)) = (&exit, pending.result) {
                    if pending.append && let Some(page) = &mut self.result {
                        if page.items.len() + next.items.len() > MAX_CATALOG_ITEMS {
                            self.error=Some("Collection is too large to load in full. Saved tracks have not changed.".into());
                            return;
                        }
                        page.append(next);
                    } else {
                        self.result = Some(next);
                    }
                    self.request = Some(pending.request);
                    self.last_failed = None;
                } else {
                    self.last_failed = Some((pending.request, pending.cursor));
                    self.error = Some(pending.error.or_else(|| exit.err()).unwrap_or_else(|| "The extension returned no catalog results.".into()));
                }
            }
        }
    }
}

impl App {
    pub fn catalog_providers(&self) -> impl Iterator<Item = &Installed> {
        self.enabled_extensions().filter(|i| i.manifest.catalog && !i.manifest.requires_update() && !self.removing.contains(&i.manifest.id))
    }

    pub fn chosen_catalog_provider(&self) -> Option<&Installed> {
        if let Some(id) = &self.catalog.provider
            && let Some(provider) = self.catalog_providers().find(|i| i.manifest.id == *id)
        {
            return Some(provider);
        }
        self.catalog_providers().find(|provider| provider.manifest.id == DEFAULT_CATALOG_PROVIDER)
            .or_else(|| self.catalog_providers().next())
    }

    pub fn show_catalog(&mut self) {
        self.page = Page::Catalog;
        self.dismiss_page_overlays();
        self.load_catalog_home_if_idle();
    }

    pub(crate) fn load_catalog_home_if_idle(&mut self) {
        if self.page == Page::Catalog && self.loaded && self.importing == 0 && self.link.is_some()
            && !self.catalog.busy() && self.catalog.result.is_none()
            && matches!(self.catalog.error.as_deref(), None | Some(MISSING_CATALOG_EXTENSION))
            && self.catalog.last_failed.is_none()
        {
            self.start_catalog_home();
        }
    }

    /// Moves to another platform: the words in the search field are searched there, and without
    /// any, or with a link, its home feed shows.
    pub fn choose_catalog_provider(&mut self, id: String) {
        if self.catalog.provider.as_deref() == Some(id.as_str()) {
            let viewing_home = self.catalog.result.is_some() && self.catalog.showing_home();
            let loading_home = self.catalog.pending.as_ref().is_some_and(|pending| pending.request.query.is_home());
            if viewing_home || loading_home {
                return;
            }
        }
        let words = self.catalog.input.text.trim();
        let search = !words.is_empty() && !words.contains("://") && self.importing == 0;
        self.catalog.select_provider(id);
        if search {
            self.submit_catalog();
        }
        self.load_catalog_home_if_idle();
    }

    fn start_catalog_home(&mut self) {
        if let Some(provider) = self.chosen_catalog_provider().map(|p| p.manifest.id.clone()) {
            self.start_catalog(Request { provider, query: Query::Home }, None);
        }
    }

    /// Shows an earlier view, loading it again if its results are gone.
    pub(crate) fn show_catalog_view(&mut self, id: u64) {
        if id != self.catalog.view
            && let Some(request) = self.catalog.restore_view(id)
        {
            self.start_catalog(request, None);
        }
        self.load_catalog_home_if_idle();
    }

    /// Shows the covers of saved tracks and collections that were saved without one, from the
    /// results that just arrived.
    pub(crate) fn complete_saved_artwork(&mut self) {
        let Some(page) = &self.catalog.result else { return };
        let url = self.catalog.collection_url();
        let saved = &mut self.settings.saved;
        let mut changed = false;
        for bookmark in saved.later.iter_mut().chain(&mut saved.collections).filter(|bookmark| bookmark.artwork.is_none()) {
            bookmark.artwork = if url == Some(bookmark.url.as_str()) {
                page.cover()
            } else {
                page.items.iter().find(|item| item.url == bookmark.url).and_then(|item| item.artwork.clone().or_else(|| page.artwork.clone()))
            };
            changed |= bookmark.artwork.is_some();
        }
        if changed {
            self.save_settings();
        }
    }

    fn catalog_provider_for(&self, url: &str) -> Result<String, &'static str> {
        let missing = MISSING_CATALOG_EXTENSION;
        let url = valid_url(url).ok_or(missing)?;
        let host = url.host_str().ok_or(missing)?;
        if crate::services::is_excluded_host(host) {
            return Err(missing);
        }
        let mut matches = self.catalog_providers().filter(|p| extensions::host_matches(&p.manifest.hosts, host));
        let first = matches.next().ok_or_else(|| {
            if self.installed.iter().any(|item| item.manifest.catalog && item.manifest.requires_update()
                && extensions::host_matches(&item.manifest.hosts, host))
            {
                extensions::PACKAGE_UPDATE_REQUIRED
            } else {
                missing
            }
        })?;
        if matches.next().is_none() {
            Ok(first.manifest.id.clone())
        } else {
            self.chosen_catalog_provider()
                .filter(|p| extensions::host_matches(&p.manifest.hosts, host))
                .map(|p| p.manifest.id.clone())
                .ok_or("Choose a catalog extension that supports this link.")
        }
    }

    pub fn submit_catalog(&mut self) {
        let input = self.catalog.input.text.trim().to_owned();
        if input.is_empty() || self.wait_for_import() {
            return;
        }
        if input.contains("://") {
            self.open_catalog(input, false);
        } else if let Some(provider) = self.chosen_catalog_provider().map(|p| p.manifest.id.clone()) {
            self.remember_query(&input);
            self.start_catalog(Request { provider, query: Query::Search(input) }, None);
        } else {
            self.catalog.error = Some("Choose a catalog extension first.".into());
        }
    }

    pub fn open_catalog(&mut self, url: String, nested: bool) {
        self.page = Page::Catalog;
        if !nested {
            self.catalog.input = TextEdit::new(&url);
        }
        let provider = match self.catalog_provider_for(&url) {
            Ok(provider) => provider,
            Err(error) => {
                if !nested {
                    self.catalog.cancel();
                    self.catalog.leave_view();
                    self.catalog.result = None;
                    self.catalog.selected.clear();
                }
                self.catalog.error = Some(error.into());
                return;
            }
        };
        if self.wait_for_import() {
            return;
        }
        let Some(installed) = self.catalog_providers().find(|p| p.manifest.id == provider) else {
            self.catalog.error = Some("The catalog extension is unavailable.".into());
            return;
        };
        if installed.executable().is_none() {
            self.catalog.error = Some("The catalog extension has no build for this computer.".into());
            return;
        }
        self.start_catalog(Request { provider, query: Query::Open(url) }, None);
    }

    pub fn catalog_more(&mut self) {
        if !self.catalog.busy()
            && let Some(request) = self.catalog.request.clone()
            && let Some(next) = self.catalog.result.as_ref().and_then(|result| result.next.clone())
        {
            self.start_catalog(request, Some(next));
        }
    }

    /// Options for a catalog command. Extensions that also tag files keep theirs for that.
    pub(crate) fn catalog_option_args(&self, manifest: &extensions::Manifest) -> Vec<String> {
        if !manifest.catalog_only {
            return Vec::new();
        }
        let picks: Vec<usize> = manifest.options.iter().map(|option| self.pick_index(&manifest.id, option)).collect();
        let fill = Fill { file: "", url: "", output: "", data: "", browser: "" };
        extensions::option_args(manifest, &fill, &picks)
    }

    fn start_catalog(&mut self, request: Request, cursor: Option<String>) {
        if self.wait_for_import() {
            return;
        }
        let Some(installed) = self.catalog_providers().find(|p| p.manifest.id == request.provider).cloned() else {
            self.catalog.error = Some("The catalog extension is unavailable.".into());
            return;
        };
        let Some(program) = installed.executable() else {
            self.catalog.error = Some("The catalog extension has no build for this computer.".into());
            return;
        };
        self.catalog.cancel();
        self.catalog.error = None;
        self.catalog.last_failed = None;
        self.catalog.provider = Some(request.provider.clone());
        let cursor = cursor.filter(|c| !c.is_empty() && !c.chars().any(char::is_control));
        let append = cursor.is_some();
        if !append {
            self.catalog.enter_view(&request);
            self.catalog.shelf.updates=None;
            self.catalog.shelf.cursors.clear();
            self.catalog.clear_artwork_queue();
            self.catalog.clear_failed_artwork();
            self.catalog.result = None;
            self.catalog.request = None;
            self.catalog.selected.clear();
        }
        let Some(link) = &self.link else { return };
        let mut args = match &request.query {
            Query::Open(url) => vec!["--browse".into(), url.clone()],
            Query::Search(query) => vec!["--search".into(), query.clone()],
            Query::Home => vec!["--home".into()],
        };
        if let Some(cursor_val) = &cursor {
            args.extend(["--cursor".into(), cursor_val.clone()]);
        }
        let cwd = self.paths.data(&request.provider);
        let browser = self.paths.browser();
        let fill = Fill { file: "", url: "", output: "", data: &cwd.to_string_lossy(), browser: &browser.to_string_lossy() };
        args.extend(self.catalog_option_args(&installed.manifest));
        let env = self.settings.helpers.command_env(&self.paths, &installed.manifest, &fill);
        self.catalog.serial += 1;
        let id = self.catalog.serial;
        let send = link.sender();
        let process = JobHandle::detached();
        self.catalog.pending = Some(Pending {
            id,
            request,
            cursor,
            append,
            process: OwnedProcess(process.clone()),
            result: None,
            error: None,
        });
        let spec = runner::Spec { program, args, env, cwd };
        std::thread::spawn(move || {
            let timed = process.clone();
            let timeout_send = send.clone();
            let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
            let event_send = Arc::new(move |event| {
                if matches!(event, JobEvent::Exit(_)) {
                    let _ = done_tx.send(());
                }
                send(Msg::Catalog(id, event));
            });
            if let Err(error) = runner::spawn_into(process, spec, event_send.clone()) {
                event_send(JobEvent::Exit(Err(error)));
                return;
            }
            if done_rx.recv_timeout(CATALOG_TIMEOUT).is_err() && !timed.is_cancelled() {
                timeout_send(Msg::Catalog(id, JobEvent::Line("Error: The catalog request timed out.".into())));
                timed.cancel();
            }
        });
    }

    pub fn retry_catalog(&mut self) {
        if let Some((request, cursor)) = self.catalog.last_failed.take() {
            self.start_catalog(request, cursor);
        }
    }

    pub fn prepare_catalog_tracks(&mut self) {
        let Some(result) = &self.catalog.result else { return };
        let existing: BTreeSet<String> = self.url.text.split_whitespace().map(str::to_owned).collect();
        let urls: Vec<_> = result
            .items
            .iter()
            .filter(|item| item.kind == Kind::Track && self.catalog.selected.contains(&item.url))
            .map(|item| item.url.as_str())
            .filter(|url| !existing.contains(*url))
            .collect();
        if !urls.is_empty() {
            self.batch_destination = None;
            let draft = self.url.text.trim();
            let selected = urls.join(" ");
            self.url = TextEdit::new(&if draft.is_empty() { selected } else { format!("{draft} {selected}") });
        }
        if !self.catalog.selected.is_empty() {
            self.catalog.selected.clear();
            self.page = Page::Downloads;
        }
    }

    pub fn request_catalog_artwork(&mut self, url: &str) {
        if self.link.is_none() || ARTWORK_CLIENT.is_none() || self.catalog.artwork.contains_key(url)
            || valid_url(url).is_none()
        {
            return;
        }
        self.catalog.artwork.insert(url.to_owned(), None);
        self.catalog.artwork_queue.push_back(url.to_owned());
        self.pump_catalog_artwork();
    }

    fn pump_catalog_artwork(&mut self) {
        let Some(client) = ARTWORK_CLIENT.as_ref() else { return };
        while self.catalog.artwork_loading < ARTWORK_WORKERS
            && let Some(url) = self.catalog.artwork_queue.pop_front()
        {
            self.catalog.artwork_loading += 1;
            let client = client.clone();
            self.background(move || {
                let bytes = library::fetch_image(&client, &url, ARTWORK_BYTES);
                Msg::CatalogArtwork(url, bytes)
            });
        }
    }

    pub fn catalog_artwork_loaded(&mut self, url: String, bytes: Option<Vec<u8>>) {
        self.catalog.artwork_loading = self.catalog.artwork_loading.saturating_sub(1);
        let image = bytes.and_then(|bytes| self.image_cache.as_ref().map(|cache| cache.load(bytes)));
        self.catalog.artwork.insert(url.clone(), image);
        self.catalog.artwork_cached.push_back(url);
        if self.catalog.artwork_cached.len() > ARTWORK_CACHE
            && let Some(url) = self.catalog.artwork_cached.pop_front()
        {
            self.catalog.artwork.remove(&url);
        }
        if self.page == Page::Catalog {
            self.pump_catalog_artwork();
        } else {
            self.catalog.clear_artwork_queue();
        }
    }
}
