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
}
