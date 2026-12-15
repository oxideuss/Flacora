//! Relative path templates. Parse separators before expanding tag values.
use super::component_capped;

pub const DEFAULT: &str = "{album_artist}/{year} - {album}/{track:02} - {title}";

pub struct Fields<'a> {
    pub artist: &'a str,
    pub album_artist: &'a str,
    pub album: &'a str,
    pub title: &'a str,
    pub year: &'a str,
    pub original: &'a str,
    pub track: Option<u32>,
    pub disc: Option<u32>,
}

pub fn preview(pattern: &str) -> Result<Vec<String>, String> {
    expand(
        pattern,
        Fields {
            artist: "HUNTR_X",
            album_artist: "HUNTR_X",
            title: "Golden",
            album: "KPop Demon Hunters",
            original: "HUNTR_X - Golden",
            year: "2025",
            track: Some(1),
            disc: Some(1),
        },
    )
}

pub fn expand(pattern: &str, fields: Fields<'_>) -> Result<Vec<String>, String> {
    let pattern = pattern.trim();
    if pattern.is_empty() || pattern.len() > 512 || pattern.contains(['\r', '\n']) {
        return Err("Use a single line of up to 512 bytes.".into());
    }
    if pattern.to_ascii_lowercase().ends_with(".flac") {
        return Err("Leave off .flac. The extension is added automatically.".into());
    }
    let mut parts = Vec::new();
    for raw in pattern.split(['/', '\\']) {
        if raw.trim().trim_matches('.').is_empty()
            || raw.as_bytes().get(1) == Some(&b':')
            || parts.len() >= 8
        {
            return Err(
                "Use a relative path of up to eight parts without empty or parent folders.".into(),
            );
        }
        let mut rest = raw;
        let mut part = String::new();
        while let Some((prefix, tail)) = rest.split_once('{') {
            if prefix.contains('}') {
                return Err("Unexpected closing brace.".into());
            }
            part.push_str(prefix);
            let (key, suffix) = tail.split_once('}').ok_or("Missing closing brace.")?;
            match key {
                "artist" => part.push_str(fields.artist),
                "album_artist" => part.push_str(fields.album_artist),
                "album" => part.push_str(fields.album),
                "title" => part.push_str(fields.title),
                "original" => part.push_str(fields.original),
                "year" => part.push_str(fields.year),
                "track" | "track:02" | "disc" | "disc:02" => {
                    let number = if key.starts_with("track") {
                        fields.track
                    } else {
                        fields.disc
                    }
                    .unwrap_or_default();
                    part.push_str(&format!(
                        "{number:0width$}",
                        width = if key.ends_with(":02") { 2 } else { 1 }
                    ));
                }
                _ => return Err(format!("Unknown field: {{{key}}}")),
            }
            rest = suffix;
        }
        if rest.contains('}') {
            return Err("Unexpected closing brace.".into());
        }
        part.push_str(rest);
        parts.push(component_capped(&part, "Unknown", 80));
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn templates_never_turn_tag_data_into_folders() {
        for v in [
            "",
            "/absolute",
            "C:\\music",
            "{track}/../song",
            "{album}//song",
            "{unknown}",
            "{track",
            "song.flac",
        ] {
            assert!(preview(v).is_err(), "{v}");
        }
        let parts = expand(
            DEFAULT,
            Fields {
                artist: "A",
                album_artist: "A/B",
                album: "../Live",
                title: "Title",
                year: "2025",
                track: Some(7),
                disc: None,
                original: "file",
            },
        )
        .unwrap();
        assert_eq!(parts, ["A_B", "2025 - .._Live", "07 - Title"]);
    }
}
