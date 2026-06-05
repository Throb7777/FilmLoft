use crate::scanner::MediaFile;
use quick_xml::{events::Event, Reader};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default)]
pub struct LocalMetadata {
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub year: Option<u32>,
    pub overview: Option<String>,
    pub genres: Vec<String>,
    pub nfo_path: Option<String>,
    pub localmeta_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtworkKind {
    Poster,
    Fanart,
    Backdrop,
}

impl ArtworkKind {
    pub fn as_db_value(&self) -> &'static str {
        match self {
            Self::Poster => "poster",
            Self::Fanart => "fanart",
            Self::Backdrop => "backdrop",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LocalArtwork {
    pub kind: ArtworkKind,
    pub path: String,
}

#[derive(Clone, Debug, Default)]
pub struct LocalDiscovery {
    pub metadata: LocalMetadata,
    pub artwork: Vec<LocalArtwork>,
}

#[derive(Debug, Deserialize)]
struct LocalMetaJson {
    title: Option<String>,
    original_title: Option<String>,
    #[serde(rename = "originalTitle")]
    original_title_camel: Option<String>,
    year: Option<u32>,
    overview: Option<String>,
    plot: Option<String>,
    genres: Option<Vec<String>>,
    genre: Option<Vec<String>>,
}

pub fn discover_for_file(file: &MediaFile) -> LocalDiscovery {
    let file_path = PathBuf::from(&file.path);
    let search_dirs = metadata_search_dirs(&file_path);
    let mut discovery = LocalDiscovery::default();

    for dir in &search_dirs {
        if discovery.metadata.localmeta_path.is_none() {
            if let Some((path, metadata)) = read_localmeta_json(dir) {
                discovery.metadata = merge_metadata(discovery.metadata, metadata);
                discovery.metadata.localmeta_path = Some(path.to_string_lossy().to_string());
            }
        }

        if discovery.metadata.nfo_path.is_none() {
            if let Some((path, metadata)) = read_nfo(dir, &file_path) {
                discovery.metadata = merge_metadata(discovery.metadata, metadata);
                discovery.metadata.nfo_path = Some(path.to_string_lossy().to_string());
            }
        }

        for artwork in discover_artwork(dir, &file_path) {
            if !discovery
                .artwork
                .iter()
                .any(|existing| existing.path == artwork.path)
            {
                discovery.artwork.push(artwork);
            }
        }
    }

    discovery
}

fn metadata_search_dirs(file_path: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(parent) = file_path.parent() {
        dirs.push(parent.to_path_buf());

        if is_season_dir(parent) {
            if let Some(series_dir) = parent.parent() {
                dirs.push(series_dir.to_path_buf());
            }
        }
    }
    dirs
}

fn read_localmeta_json(dir: &Path) -> Option<(PathBuf, LocalMetadata)> {
    let path = dir.join(".localmeta.json");
    let content = fs::read_to_string(&path).ok()?;
    let parsed: LocalMetaJson = serde_json::from_str(&content).ok()?;
    let mut metadata = LocalMetadata::default();

    metadata.title = parsed.title;
    metadata.original_title = parsed.original_title.or(parsed.original_title_camel);
    metadata.year = parsed.year;
    metadata.overview = parsed.overview.or(parsed.plot);
    metadata.genres = parsed.genres.or(parsed.genre).unwrap_or_default();

    Some((path, metadata))
}

fn read_nfo(dir: &Path, file_path: &Path) -> Option<(PathBuf, LocalMetadata)> {
    let candidates = nfo_candidates(dir, file_path);

    for path in candidates {
        let content = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(_) => continue,
        };

        if let Some(metadata) = parse_nfo(&content) {
            return Some((path, metadata));
        }
    }

    None
}

fn nfo_candidates(dir: &Path, file_path: &Path) -> Vec<PathBuf> {
    let mut candidates = vec![dir.join("movie.nfo"), dir.join("tvshow.nfo")];

    if let Some(stem) = file_path.file_stem().and_then(|stem| stem.to_str()) {
        candidates.push(dir.join(format!("{stem}.nfo")));
    }

    candidates.extend([dir.join("series.nfo"), dir.join("show.nfo")]);
    candidates
}

fn parse_nfo(content: &str) -> Option<LocalMetadata> {
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);

    let mut metadata = LocalMetadata::default();
    let mut current_tag: Option<String> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                current_tag = Some(String::from_utf8_lossy(event.name().as_ref()).to_string());
            }
            Ok(Event::Text(text)) => {
                let Some(tag) = current_tag.as_deref() else {
                    continue;
                };
                let value = text.decode().ok()?.trim().to_string();
                if value.is_empty() {
                    continue;
                }

                match tag {
                    "title" => {
                        metadata.title.get_or_insert(value);
                    }
                    "originaltitle" => {
                        metadata.original_title.get_or_insert(value);
                    }
                    "year" => {
                        if metadata.year.is_none() {
                            metadata.year = value.parse().ok();
                        }
                    }
                    "plot" | "outline" => {
                        metadata.overview.get_or_insert(value);
                    }
                    "genre" => {
                        if !metadata.genres.contains(&value) {
                            metadata.genres.push(value);
                        }
                    }
                    _ => continue,
                };
            }
            Ok(Event::End(_)) => {
                current_tag = None;
            }
            Ok(Event::Eof) => break,
            Err(_) => return None,
            _ => {}
        }
    }

    if metadata.title.is_none()
        && metadata.original_title.is_none()
        && metadata.year.is_none()
        && metadata.overview.is_none()
        && metadata.genres.is_empty()
    {
        None
    } else {
        Some(metadata)
    }
}

fn discover_artwork(dir: &Path, file_path: &Path) -> Vec<LocalArtwork> {
    let mut artwork = Vec::new();
    let poster_names = ["poster", "cover", "folder"];
    let fanart_names = ["fanart", "landscape", "keyart"];
    let backdrop_names = [
        "backdrop",
        "background",
        "thumb",
        "thumbnail",
        "still",
        "stills",
        "scene",
        "screenshot",
        "screencap",
        "extra",
        "behind",
        "behindthescenes",
        "bts",
        "剧照",
        "花絮",
        "横版",
        "背景",
        "截图",
    ];

    for stem in poster_names {
        add_artwork_if_exists(&mut artwork, dir, stem, ArtworkKind::Poster);
    }

    for stem in fanart_names {
        add_artwork_if_exists(&mut artwork, dir, stem, ArtworkKind::Fanart);
    }

    for stem in backdrop_names {
        add_artwork_if_exists(&mut artwork, dir, stem, ArtworkKind::Backdrop);
    }

    if let Some(file_stem) = file_path.file_stem().and_then(|stem| stem.to_str()) {
        for suffix in ["poster", "cover"] {
            add_artwork_if_exists(
                &mut artwork,
                dir,
                &format!("{file_stem}-{suffix}"),
                ArtworkKind::Poster,
            );
        }
        for suffix in [
            "fanart",
            "backdrop",
            "background",
            "landscape",
            "still",
            "stills",
            "scene",
            "screenshot",
            "screencap",
            "behind",
            "behindthescenes",
            "bts",
            "剧照",
            "花絮",
            "横版",
            "背景",
            "截图",
        ] {
            add_artwork_if_exists(
                &mut artwork,
                dir,
                &format!("{file_stem}-{suffix}"),
                ArtworkKind::Backdrop,
            );
        }
    }

    artwork
}

fn add_artwork_if_exists(
    artwork: &mut Vec<LocalArtwork>,
    dir: &Path,
    stem: &str,
    kind: ArtworkKind,
) {
    for extension in ["jpg", "jpeg", "png", "webp"] {
        let path = dir.join(format!("{stem}.{extension}"));
        if path.is_file() {
            artwork.push(LocalArtwork {
                kind: kind.clone(),
                path: path.to_string_lossy().to_string(),
            });
        }
    }
}

fn is_season_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();

    lower.starts_with("season ")
        || lower.starts_with("season.")
        || lower.starts_with('s')
            && lower
                .chars()
                .skip(1)
                .all(|character| character.is_ascii_digit())
        || name.contains('季')
}

fn merge_metadata(base: LocalMetadata, incoming: LocalMetadata) -> LocalMetadata {
    LocalMetadata {
        title: base.title.or(incoming.title),
        original_title: base.original_title.or(incoming.original_title),
        year: base.year.or(incoming.year),
        overview: base.overview.or(incoming.overview),
        genres: if base.genres.is_empty() {
            incoming.genres
        } else {
            base.genres
        },
        nfo_path: base.nfo_path.or(incoming.nfo_path),
        localmeta_path: base.localmeta_path.or(incoming.localmeta_path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::{MediaFile, MediaKindGuess};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn parses_basic_nfo_fields() {
        let content = r#"
        <movie>
          <title>中文标题</title>
          <originaltitle>Original Title</originaltitle>
          <year>2024</year>
          <plot>简介</plot>
          <genre>悬疑</genre>
          <genre>犯罪</genre>
        </movie>
        "#;

        let parsed = parse_nfo(content).expect("parse nfo");

        assert_eq!(parsed.title.as_deref(), Some("中文标题"));
        assert_eq!(parsed.original_title.as_deref(), Some("Original Title"));
        assert_eq!(parsed.year, Some(2024));
        assert_eq!(parsed.overview.as_deref(), Some("简介"));
        assert_eq!(parsed.genres, vec!["悬疑", "犯罪"]);
    }

    #[test]
    fn discovers_localmeta_json_and_artwork() {
        let dir = unique_temp_dir("localmeta-artwork");
        fs::create_dir_all(&dir).expect("create temp dir");
        fs::write(
            dir.join(".localmeta.json"),
            r#"{"title":"本地标题","originalTitle":"Local Original","year":2025,"overview":"本地简介","genres":["剧情"]}"#,
        )
        .expect("write localmeta");
        fs::write(dir.join("poster.jpg"), b"fake poster").expect("write poster");
        fs::write(dir.join("fanart.png"), b"fake fanart").expect("write fanart");

        let file = MediaFile {
            path: dir.join("Movie.mkv").to_string_lossy().to_string(),
            relative_path: "Movie.mkv".to_string(),
            file_name: "Movie.mkv".to_string(),
            title: "Movie".to_string(),
            group_title: "Movie".to_string(),
            extension: "mkv".to_string(),
            size_bytes: 1024,
            duration_ms: None,
            modified_ms: Some(1),
            quick_fingerprint: "fingerprint".to_string(),
            kind_guess: MediaKindGuess::Movie,
            year: None,
            season: None,
            episode: None,
            episode_sort_key: None,
            episode_label: None,
            poster_path: None,
            backdrop_path: None,
        };

        let discovery = discover_for_file(&file);

        assert_eq!(discovery.metadata.title.as_deref(), Some("本地标题"));
        assert_eq!(
            discovery.metadata.original_title.as_deref(),
            Some("Local Original")
        );
        assert_eq!(discovery.metadata.year, Some(2025));
        assert_eq!(discovery.metadata.genres, vec!["剧情"]);
        assert!(discovery
            .artwork
            .iter()
            .any(|artwork| artwork.kind == ArtworkKind::Poster));
        assert!(discovery
            .artwork
            .iter()
            .any(|artwork| artwork.kind == ArtworkKind::Fanart));

        fs::remove_dir_all(&dir).expect("cleanup temp dir");
    }

    #[test]
    fn discovers_still_and_behind_the_scenes_artwork() {
        let dir = unique_temp_dir("localmeta-stills");
        fs::create_dir_all(&dir).expect("create temp dir");
        fs::write(dir.join("still.jpg"), b"fake still").expect("write still");
        fs::write(dir.join("Movie-behind.png"), b"fake behind").expect("write behind");

        let file = MediaFile {
            path: dir.join("Movie.mkv").to_string_lossy().to_string(),
            relative_path: "Movie.mkv".to_string(),
            file_name: "Movie.mkv".to_string(),
            title: "Movie".to_string(),
            group_title: "Movie".to_string(),
            extension: "mkv".to_string(),
            size_bytes: 1024,
            duration_ms: None,
            modified_ms: Some(1),
            quick_fingerprint: "fingerprint".to_string(),
            kind_guess: MediaKindGuess::Movie,
            year: None,
            season: None,
            episode: None,
            episode_sort_key: None,
            episode_label: None,
            poster_path: None,
            backdrop_path: None,
        };

        let discovery = discover_for_file(&file);
        let backdrop_count = discovery
            .artwork
            .iter()
            .filter(|artwork| artwork.kind == ArtworkKind::Backdrop)
            .count();
        assert_eq!(backdrop_count, 2);

        fs::remove_dir_all(&dir).expect("cleanup temp dir");
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        std::env::temp_dir().join(format!("local-cinema-{label}-{suffix}"))
    }
}
