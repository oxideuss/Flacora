//! Local FLAC lyrics. The provider's original file stays beside the track.
use crate::runner::JobHandle;
use metaflac::Tag;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub provider: Option<String>,
    pub embed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Embedded,
    Preserved,
}

pub fn has_lyrics(tag: &Tag) -> bool {
    ["LYRICS", "UNSYNCEDLYRICS", "SYNCEDLYRICS"]
        .iter()
        .any(|key| {
            tag.get_vorbis(key)
                .is_some_and(|mut values| values.any(|v| !v.trim().is_empty()))
        })
}

fn ttml_text(xml: &str) -> io::Result<String> {
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .map_err(|_| io::Error::other("Invalid TTML lyrics"))?;
    let mut lines = Vec::new();
    for p in doc.descendants().filter(|n| n.has_tag_name("p")) {
        let mut line = String::new();
        for node in p.descendants() {
            if node != p && node.has_tag_name("p") {
                return Err(io::Error::other("Invalid nested TTML paragraph"));
            } else if node.has_tag_name("br") {
                line.push('\n');
            } else if node.is_text() {
                line.push_str(node.text().unwrap_or_default());
            }
        }
        if !line.trim().is_empty() {
            lines.push(line.trim().to_owned());
        }
    }
    Ok(lines.join("\n"))
}

fn read_lyrics(file: &Path, sidecar: &Path) -> io::Result<String> {
    const LIMIT: u64 = 4 << 20;
    let ext = sidecar
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "lrc" | "txt" | "ttml")
        || file.file_stem() != sidecar.file_stem()
        || file.canonicalize()?.parent() != sidecar.canonicalize()?.parent()
        || !sidecar.symlink_metadata()?.is_file()
    {
        return Err(io::Error::other(
            "Expected a matching LRC, TXT or TTML file beside the FLAC",
        ));
    }
    let mut text = String::new();
    File::open(sidecar)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT || text.contains('\0') {
        return Err(io::Error::other(
            "Lyrics exceed 4 MiB or contain invalid characters",
        ));
    }
    if ext == "ttml" {
        text = ttml_text(&text)?;
    }
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err(io::Error::other("The lyrics are empty"));
    }
    Ok(text.to_owned())
}

/// Write to a sibling temporary file so a failure leaves the FLAC intact.
pub fn embed(file: &Path, sidecar: &Path, cancel: Option<&JobHandle>) -> io::Result<Outcome> {
    crate::library::tags::update_tag(file, cancel, |tag| {
        if has_lyrics(tag) {
            return Ok(false);
        }
        tag.set_vorbis("LYRICS", vec![read_lyrics(file, sidecar)?]);
        Ok(true)
    })
    .map(|changed| {
        if changed {
            Outcome::Embedded
        } else {
            Outcome::Preserved
        }
    })
}

/// Whether a FLAC's Vorbis comment holds lyrics. Reads only the metadata block headers and that
/// one block, so a library of covers stays quick to scan.
pub fn tags_have_lyrics(file: &Path) -> bool {
    use std::io::{Seek, SeekFrom};
    let read = || -> io::Result<bool> {
        let mut f = io::BufReader::new(File::open(file)?);
        let mut head = [0u8; 4];
        f.read_exact(&mut head)?;
        if &head[..3] == b"ID3" {
            // An ID3v2 tag ahead of the stream: its size is four 7-bit bytes after 6 bytes.
            let mut rest = [0u8; 6];
            f.read_exact(&mut rest)?;
            let size = rest[2..].iter().fold(0u64, |n, b| (n << 7) | u64::from(b & 0x7f));
            f.seek(SeekFrom::Current(size as i64))?;
            f.read_exact(&mut head)?;
        }
        if &head != b"fLaC" {
            return Ok(false);
        }
        loop {
            let mut block = [0u8; 4];
            f.read_exact(&mut block)?;
            let (last, kind) = (block[0] & 0x80 != 0, block[0] & 0x7f);
            let len = u32::from_be_bytes([0, block[1], block[2], block[3]]);
            if kind == 4 {
                let mut data = vec![0u8; len as usize];
                f.read_exact(&mut data)?;
                return Ok(comment_has_lyrics(&data));
            }
            if last {
                return Ok(false);
            }
            f.seek(SeekFrom::Current(i64::from(len)))?;
        }
    };
    read().unwrap_or(false)
}

/// Whether a Vorbis comment block has a non-empty LYRICS, UNSYNCEDLYRICS or SYNCEDLYRICS field.
fn comment_has_lyrics(data: &[u8]) -> bool {
    let take = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let Some(vendor) = take(0) else { return false };
    let mut at = 4 + vendor;
    let Some(count) = take(at) else { return false };
    at += 4;
    for _ in 0..count {
        let Some(len) = take(at) else { return false };
        at += 4;
        let Some(field) = data.get(at..at + len) else { return false };
        at += len;
        if let Some(eq) = field.iter().position(|b| *b == b'=') {
            let key = &field[..eq];
            let value = &field[eq + 1..];
            if ["LYRICS", "UNSYNCEDLYRICS", "SYNCEDLYRICS"].iter().any(|k| key.eq_ignore_ascii_case(k.as_bytes()))
                && value.iter().any(|b| !b.is_ascii_whitespace())
            {
                return true;
            }
        }
    }
    false
}

/// One timed line of lyrics.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Seconds from the start of the track.
    pub at: f64,
    pub text: String,
}

/// A track's lyrics for the player: timed when the source has times, else plain lines.
#[derive(Clone, Debug, PartialEq)]
pub enum Lyrics {
    Synced(Vec<Line>),
    Plain(Vec<String>),
}

impl Lyrics {
    /// The synced line playing at `seconds`, if any has started.
    pub fn current(&self, seconds: f64) -> Option<usize> {
        let Lyrics::Synced(lines) = self else { return None };
        lines.iter().rposition(|line| line.at <= seconds + 0.05)
    }
}

/// Seconds from an LRC time such as `01:02.34`, `01:02:34` or `1:02`.
fn lrc_time(tag: &str) -> Option<f64> {
    let (minutes, rest) = tag.split_once(':')?;
    let minutes: u32 = minutes.trim().parse().ok()?;
    let rest = rest.trim().replacen(':', ".", 1);
    let seconds: f64 = rest.parse().ok()?;
    (seconds.is_finite() && (0.0..60.0).contains(&seconds)).then(|| f64::from(minutes) * 60.0 + seconds)
}

/// Lines of LRC text: synced when any line has a time, else plain.
pub fn parse_lrc(text: &str) -> Option<Lyrics> {
    let mut offset = 0.0;
    let mut lines = Vec::new();
    let mut plain = Vec::new();
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(tag) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let (inside, after) = tag;
            if let Some(time) = lrc_time(inside) {
                times.push(time);
            } else if let Some(value) = inside.strip_prefix("offset:") {
                offset = value.trim().parse::<f64>().unwrap_or(0.0) / 1000.0;
            } else if !inside.contains(':') {
                break;
            }
            rest = after;
        }
        // Enhanced LRC times each word as <mm:ss.xx>; the line keeps its words.
        let mut words = String::new();
        let mut left = rest;
        while let Some((before, after)) = left.split_once('<') {
            words.push_str(before);
            left = match after.split_once('>') {
                Some((inside, after)) if lrc_time(inside).is_some() => after,
                _ => {
                    words.push('<');
                    after
                }
            };
        }
        words.push_str(left);
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        if times.is_empty() {
            if !words.is_empty() && !(raw.trim().starts_with('[') && raw.trim().ends_with(']')) {
                plain.push(words);
            }
        } else {
            lines.extend(times.into_iter().map(|at| Line { at, text: words.clone() }));
        }
    }
    if lines.is_empty() {
        return (!plain.is_empty()).then_some(Lyrics::Plain(plain));
    }
    for line in &mut lines {
        line.at = (line.at - offset).max(0.0);
    }
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    // Leading blank lines only mark the intro.
    while lines.first().is_some_and(|line| line.text.is_empty()) {
        lines.remove(0);
    }
    (!lines.is_empty()).then_some(Lyrics::Synced(lines))
}

/// Seconds from a TTML clock time: `00:01:02.5`, `01:02.5`, `62.5s`, `62500ms` or `62.5`.
fn ttml_time(value: &str) -> Option<f64> {
    let value = value.trim();
    let seconds = if let Some(ms) = value.strip_suffix("ms") {
        ms.parse::<f64>().ok()? / 1000.0
    } else if let Some(s) = value.strip_suffix('s') {
        s.parse::<f64>().ok()?
    } else if value.contains(':') {
        value.split(':').try_fold(0.0, |total, part| part.parse::<f64>().ok().map(|n| total * 60.0 + n))?
    } else {
        value.parse::<f64>().ok()?
    };
    (seconds.is_finite() && seconds >= 0.0).then_some(seconds)
}

/// TTML paragraphs: synced when every paragraph has a `begin` time.
pub fn parse_ttml(xml: &str) -> Option<Lyrics> {
    let doc = roxmltree::Document::parse_with_options(xml, roxmltree::ParsingOptions { nodes_limit: 100_000, ..Default::default() }).ok()?;
    let mut lines = Vec::new();
    let mut timed = true;
    for p in doc.descendants().filter(|n| n.has_tag_name("p")) {
        let mut text = String::new();
        for node in p.descendants() {
            if node.has_tag_name("br") {
                text.push(' ');
            } else if node.is_text() && !node.ancestors().any(|a| a.attribute(("http://www.w3.org/ns/ttml#metadata", "role")).is_some()) {
                text.push_str(node.text().unwrap_or_default());
            }
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        let at = p.attribute("begin").and_then(ttml_time);
        timed &= at.is_some();
        lines.push(Line { at: at.unwrap_or(0.0), text });
    }
    if lines.is_empty() {
        return None;
    }
    if !timed {
        return Some(Lyrics::Plain(lines.into_iter().map(|line| line.text).collect()));
    }
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    Some(Lyrics::Synced(lines))
}

/// A text file beside a track, at most 4 MiB.
fn read_text(path: &Path) -> Option<String> {
    const LIMIT: u64 = 4 << 20;
    let mut text = String::new();
    File::open(path).ok()?.take(LIMIT + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= LIMIT && !text.contains('\0')).then_some(text)
}

/// The lyrics to show while `file` plays: a synced LRC or TTML file beside it, then lyrics in
/// its tags, then a plain text file. A synced source wins over a plain one.
pub fn for_track(file: &Path) -> Option<Lyrics> {
    let beside = |ext: &str| -> Option<String> {
        let stem = file.file_stem()?.to_str()?.to_lowercase();
        let wanted = format!("{stem}.{ext}");
        std::fs::read_dir(file.parent()?)
            .ok()?
            .flatten()
            .find(|entry| entry.file_name().to_string_lossy().to_lowercase() == wanted && entry.path().is_file())
            .and_then(|entry| read_text(&entry.path()))
    };
    let embedded = || -> Option<Lyrics> {
        let tag = Tag::read_from_path(file).ok()?;
        ["SYNCEDLYRICS", "LYRICS", "UNSYNCEDLYRICS"]
            .iter()
            .filter_map(|key| tag.get_vorbis(key).and_then(|mut values| values.find(|v| !v.trim().is_empty()).map(str::to_owned)))
            .filter_map(|text| parse_lrc(&text))
            .max_by_key(|lyrics| matches!(lyrics, Lyrics::Synced(_)))
    };
    let mut plain = None;
    let sources: [&dyn Fn() -> Option<Lyrics>; 4] = [
        &|| beside("lrc").and_then(|text| parse_lrc(&text)),
        &|| beside("ttml").and_then(|text| parse_ttml(&text)),
        &embedded,
        &|| beside("txt").and_then(|text| parse_lrc(&text)),
    ];
    for source in sources {
        match source() {
            Some(synced @ Lyrics::Synced(_)) => return Some(synced),
            Some(found) if plain.is_none() => plain = Some(found),
            _ => {}
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};

    fn sample(file: &Path) {
        let mut tag = Tag::new();
        tag.push_block(metaflac::Block::StreamInfo(metaflac::block::StreamInfo {
            sample_rate: 44_100,
            num_channels: 2,
            bits_per_sample: 16,
            md5: vec![0; 16],
            ..Default::default()
        }));
        tag.set_vorbis("TITLE", vec!["Test"]);
        let mut out = File::create(file).unwrap();
        tag.write_to(&mut out).unwrap();
        out.write_all(b"unchanged frames").unwrap();
    }

    #[test]
    fn embeds_matching_lyrics_once_and_preserves_the_original_files() {
        for (ext, text, expected) in [
            ("lrc", "\u{feff}[00:03.00]Test\n", "[00:03.00]Test"),
            ("txt", "Plain text", "Plain text"),
            (
                "ttml",
                "<tt><body><p><span>One</span> &amp; two</p><p>Three<br/>Four</p></body></tt>",
                "One & two\nThree\nFour",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("test.flac");
            sample(&file);
            let sidecar = file.with_extension(ext);
            fs::write(&sidecar, text).unwrap();
            assert_eq!(embed(&file, &sidecar, None).unwrap(), Outcome::Embedded);
            assert_eq!(fs::read_to_string(&sidecar).unwrap(), text);
            let data = fs::read(&file).unwrap();
            let mut audio = data.as_slice();
            let tag = Tag::read_from(&mut audio).unwrap();
            assert_eq!(audio, b"unchanged frames");
            assert_eq!(tag.get_vorbis("TITLE").unwrap().next(), Some("Test"));
            assert_eq!(tag.get_vorbis("LYRICS").unwrap().next(), Some(expected));
            fs::write(&sidecar, "Other").unwrap();
            assert_eq!(embed(&file, &sidecar, None).unwrap(), Outcome::Preserved);
            assert_eq!(fs::read(&file).unwrap(), data);
        }
    }

    #[test]
    fn bad_or_cancelled_lyrics_never_modify_the_flac() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("test.flac");
        sample(&file);
        let original = fs::read(&file).unwrap();
        for (name, text) in [
            ("other.lrc", "Wrong track"),
            ("test.ttml", "<broken>"),
            ("test.lrc", " "),
            ("test.json", "{}"),
        ] {
            let sidecar = dir.path().join(name);
            fs::write(&sidecar, text).unwrap();
            assert!(embed(&file, &sidecar, None).is_err());
        }
        let sidecar = file.with_extension("lrc");
        fs::write(&sidecar, "Test").unwrap();
        let handle = JobHandle::detached();
        handle.cancel();
        assert!(embed(&file, &sidecar, Some(&handle)).is_err());
        assert_eq!(fs::read(&file).unwrap(), original);
    }

    #[test]
    fn lrc_lines_follow_their_times() {
        let lyrics = parse_lrc("[ar:Someone]\n[offset:+500]\n[00:01.00]\n[00:12.50][01:00.00]Chorus <00:13.00>line\n[00:05:20]Verse\n").unwrap();
        let Lyrics::Synced(lines) = &lyrics else { panic!("synced") };
        let shown: Vec<(f64, &str)> = lines.iter().map(|l| (l.at, l.text.as_str())).collect();
        assert_eq!(shown, [(4.7, "Verse"), (12.0, "Chorus line"), (59.5, "Chorus line")]);
        assert_eq!(lyrics.current(1.0), None);
        assert_eq!(lyrics.current(12.0), Some(1));
        assert_eq!(lyrics.current(300.0), Some(2));
        assert_eq!(parse_lrc("Just words\nand more"), Some(Lyrics::Plain(vec!["Just words".into(), "and more".into()])));
        assert_eq!(parse_lrc("  \n"), None);
    }

    #[test]
    fn ttml_paragraphs_keep_their_begin_times() {
        let xml = r#"<tt><body><div><p begin="00:00:02.500"><span>One</span> two</p><p begin="7.25s">Three<br/>Four</p><p begin="9000ms">Five</p></div></body></tt>"#;
        let Some(Lyrics::Synced(lines)) = parse_ttml(xml) else { panic!("synced") };
        let shown: Vec<(f64, &str)> = lines.iter().map(|l| (l.at, l.text.as_str())).collect();
        assert_eq!(shown, [(2.5, "One two"), (7.25, "Three Four"), (9.0, "Five")]);
        assert_eq!(parse_ttml("<tt><p>Plain</p></tt>"), Some(Lyrics::Plain(vec!["Plain".into()])));
    }

    #[test]
    fn a_quick_tag_read_finds_embedded_lyrics() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Song.flac");
        sample(&file);
        assert!(!tags_have_lyrics(&file));
        crate::library::tags::update_tag(&file, None, |tag| {
            tag.set_vorbis("lyrics", vec!["[00:01.00]Words"]);
            Ok(true)
        })
        .unwrap();
        assert!(tags_have_lyrics(&file));
        assert!(!tags_have_lyrics(&dir.path().join("missing.flac")));
    }

    #[test]
    fn a_track_shows_synced_lyrics_before_plain_ones() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Song.flac");
        sample(&file);
        assert_eq!(for_track(&file), None);
        fs::write(dir.path().join("Song.txt"), "Plain words").unwrap();
        assert_eq!(for_track(&file), Some(Lyrics::Plain(vec!["Plain words".into()])));
        crate::library::tags::update_tag(&file, None, |tag| {
            tag.set_vorbis("LYRICS", vec!["[00:03.00]Tagged"]);
            Ok(true)
        })
        .unwrap();
        assert_eq!(for_track(&file), Some(Lyrics::Synced(vec![Line { at: 3.0, text: "Tagged".into() }])));
        fs::write(dir.path().join("SONG.LRC"), "[00:04.00]Beside").unwrap();
        assert_eq!(for_track(&file), Some(Lyrics::Synced(vec![Line { at: 4.0, text: "Beside".into() }])));
    }
}
