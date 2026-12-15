//! Local filters and recording identity. Similar titles alone never hide a track.
use super::Entry;
use crate::app::App;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    #[default]
    Tracks,
    Albums,
    Artists,
}

#[derive(Default)]
pub struct Browse {
    pub upgrade: Option<super::upgrade::Upgrade>,
    pub open: bool,
    pub grid: bool,
    pub group: Group,
    pub bits: Option<u8>,
    pub rate: Option<u32>,
    pub favorites: bool,
    pub duplicates: bool,
}

impl Browse {
    pub fn filtered(&self) -> bool {
        self.bits.is_some() || self.rate.is_some() || self.favorites || self.duplicates
    }
    pub fn clear(&mut self) {
        self.bits = None;
        self.rate = None;
        self.favorites = false;
        self.duplicates = false;
    }
}

pub fn normalized(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl Entry {
    pub fn album_artist(&self) -> &str {
        if self.audio.album_artist.is_empty() {
            &self.artist
        } else {
            &self.audio.album_artist
        }
    }
    pub fn album_key(&self) -> (String, String) {
        (normalized(self.album_artist()), normalized(&self.album))
    }
    pub fn same_recording(&self, other: &Self) -> bool {
        let (a, b) = (&self.audio, &other.audio);
        if !a.md5.is_empty() && a.md5 == b.md5 {
            return true;
        }
        if a.duration_ms > 0 && b.duration_ms > 0 && a.duration_ms.abs_diff(b.duration_ms) > 2000 {
            return false;
        }
        if !a.isrc.is_empty() && !b.isrc.is_empty() {
            return a.isrc == b.isrc;
        }
        a.duration_ms > 0
            && b.duration_ms > 0
            && !self.artist.trim().is_empty()
            && !self.title.trim().is_empty()
            && normalized(&self.artist) == normalized(&other.artist)
            && normalized(&self.title) == normalized(&other.title)
    }
}

impl App {
    pub fn duplicates(&self) -> BTreeSet<usize> {
        let mut groups: HashMap<(u8, String), Vec<usize>> = HashMap::new();
        let mut result = BTreeSet::new();
        for (index, entry) in self
            .history
            .iter()
            .enumerate()
            .filter(|(_, e)| !self.entry_is_missing(e))
        {
            let mut record = |kind, value: String| {
                if value.is_empty() {
                    return;
                }
                let group = groups.entry((kind, value)).or_default();
                if let Some(&other) = group
                    .iter()
                    .find(|&&j| entry.same_recording(&self.history[j]))
                {
                    result.insert(index);
                    result.insert(other);
                }
                group.push(index);
            };
            record(0, entry.audio.md5.clone());
            record(1, entry.audio.isrc.clone());
            if !entry.artist.is_empty() && entry.audio.duration_ms > 0 {
                record(
                    2,
                    format!(
                        "{}\n{}",
                        normalized(&entry.artist),
                        normalized(&entry.title)
                    ),
                );
            }
        }
        result
    }
    pub fn album_progress(&self) -> BTreeMap<(String, String), String> {
        let mut albums = BTreeMap::new();
        for entry in self
            .history
            .iter()
            .filter(|e| !e.album.is_empty() && !self.entry_is_missing(e))
        {
            let discs = albums
                .entry(entry.album_key())
                .or_insert_with(BTreeMap::<u32, (BTreeSet<u32>, u32)>::new);
            let (tracks, total) = discs.entry(entry.audio.disc.max(1)).or_default();
            *total = (*total).max(entry.audio.tracks);
            if entry.audio.track > 0 {
                tracks.insert(entry.audio.track);
            }
        }
        albums
            .into_iter()
            .filter_map(|(key, discs)| {
                let count: usize = discs.values().map(|(set, _)| set.len()).sum();
                let total: u64 = discs.values().map(|(_, n)| u64::from(*n)).sum();
                (count > 0 && total >= count as u64 && discs.values().all(|(_, n)| *n > 0))
                    .then(|| (key, format!("{count}/{total} tracks")))
            })
            .collect()
    }
    pub fn toggle_favorite(&mut self, index: usize) {
        if let Some(e) = self.history.get_mut(index) {
            e.favorite = !e.favorite;
            self.save_history();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_matches_respect_recording_identifiers_and_duration() {
        let mut s = crate::fixtures::app();
        for e in &mut s.history {
            e.audio.duration_ms = 210000;
        }
        s.history[0].audio.isrc = "USAAA2500001".into();
        s.history[1].audio.isrc = "USAAA2500002".into();
        s.history[2].audio.duration_ms = 200000;
        s.history[3].title = "Other".into();
        assert!(s.duplicates().is_empty());
        s.history[3].audio.isrc = "USAAA2500001".into();
        assert_eq!(s.duplicates(), BTreeSet::from([0, 3]));
        s.history[2].audio.duration_ms = 209000;
        assert!(s.duplicates().contains(&2));
    }
}
