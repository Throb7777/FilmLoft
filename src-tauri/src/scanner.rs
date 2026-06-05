use serde::Serialize;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::{
    collections::VecDeque,
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaFile {
    pub path: String,
    pub relative_path: String,
    pub file_name: String,
    pub title: String,
    pub group_title: String,
    pub extension: String,
    pub size_bytes: u64,
    pub duration_ms: Option<u64>,
    pub modified_ms: Option<u128>,
    pub quick_fingerprint: String,
    pub kind_guess: MediaKindGuess,
    pub year: Option<u32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_sort_key: Option<u32>,
    pub episode_label: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKindGuess {
    Movie,
    Series,
    Anime,
}

impl MediaKindGuess {
    pub fn as_db_value(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "series",
            Self::Anime => "anime",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ScanOptions {
    ignored_dir_names: Vec<String>,
    ignored_file_fragments: Vec<String>,
    max_files: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            ignored_dir_names: vec![
                "$recycle.bin".to_string(),
                ".cache".to_string(),
                ".cargo".to_string(),
                ".git".to_string(),
                ".gradle".to_string(),
                ".npm".to_string(),
                "@eadir".to_string(),
                "appdata".to_string(),
                "behind the scenes".to_string(),
                "config.msi".to_string(),
                "extras".to_string(),
                "msocache".to_string(),
                "node_modules".to_string(),
                "perflogs".to_string(),
                "program files".to_string(),
                "program files (x86)".to_string(),
                "programdata".to_string(),
                "recovery".to_string(),
                "sample".to_string(),
                "samples".to_string(),
                "system volume information".to_string(),
                "target".to_string(),
                "windows".to_string(),
            ],
            ignored_file_fragments: vec![
                ".sample.".to_string(),
                "-sample.".to_string(),
                " sample.".to_string(),
            ],
            max_files: 50_000,
        }
    }
}

pub fn scan_video_files(root: PathBuf) -> Result<Vec<MediaFile>, String> {
    let root_display = root.to_string_lossy().to_string();
    match std::panic::catch_unwind(|| scan_video_files_with_options(root, &ScanOptions::default())) {
        Ok(result) => result,
        Err(_) => Err(format!(
            "Scanning failed unexpectedly while reading {root_display}. Please try a smaller folder or report this path."
        )),
    }
}

pub fn scan_video_files_with_options(
    root: PathBuf,
    options: &ScanOptions,
) -> Result<Vec<MediaFile>, String> {
    if !root.exists() {
        return Err("选择的目录不存在。".to_string());
    }

    if !root.is_dir() {
        return Err("请选择一个目录，而不是文件。".to_string());
    }

    let mut results = Vec::new();
    let mut queue = VecDeque::from([root.clone()]);

    while let Some(current) = queue.pop_front() {
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(_) => continue,
        };

        for entry in entries.flatten() {
            let path = entry.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };

            if metadata.is_dir() {
                if should_skip_dir(&path, &metadata, options) {
                    continue;
                }

                queue.push_back(path);
                continue;
            }

            if !metadata.is_file()
                || !is_video_file(&path)
                || should_skip_file(&path, metadata.len(), options)
            {
                continue;
            }

            if results.len() >= options.max_files {
                return Err(format!(
                    "Scanning stopped after {} media files. Please choose a more specific media folder instead of a whole drive.",
                    options.max_files
                ));
            }
            results.push(media_file_from_path(&root, path, metadata.len()));
        }
    }

    results.sort_by(|a, b| {
        a.group_title
            .cmp(&b.group_title)
            .then(a.season.cmp(&b.season))
            .then(a.episode.cmp(&b.episode))
            .then(a.title.cmp(&b.title))
    });
    Ok(results)
}

fn media_file_from_path(root: &Path, path: PathBuf, size_bytes: u64) -> MediaFile {
    media_file_from_path_parts(root, path, size_bytes, None, None, true)
}

pub(crate) fn media_file_from_existing_path(
    root: &Path,
    path: PathBuf,
    size_bytes: u64,
    duration_ms: Option<u64>,
    modified_ms: Option<u128>,
    quick_fingerprint: Option<String>,
) -> MediaFile {
    let mut file =
        media_file_from_path_parts(root, path, size_bytes, duration_ms, modified_ms, false);
    if let Some(quick_fingerprint) = quick_fingerprint.filter(|value| !value.trim().is_empty()) {
        file.quick_fingerprint = quick_fingerprint;
    }
    file
}

fn media_file_from_path_parts(
    root: &Path,
    path: PathBuf,
    size_bytes: u64,
    existing_duration_ms: Option<u64>,
    existing_modified_ms: Option<u128>,
    read_file_properties: bool,
) -> MediaFile {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string();

    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    let file_stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();

    let relative_path = path
        .strip_prefix(root)
        .unwrap_or(&path)
        .to_string_lossy()
        .to_string();

    let movie_context = is_movie_context(&path);
    let episode_info =
        infer_episode_marker_for_context(&file_name, &relative_path, &path, movie_context);
    let season = episode_info.season;
    let episode = episode_info.episode;
    let year = parse_year(file_stem).or_else(|| parse_year(&relative_path));
    let kind_guess = guess_kind(&path, season, episode, movie_context);
    let title = clean_item_title(file_stem);
    let group_title = infer_group_title(root, &path, &title, kind_guess, season, episode);
    let modified_ms = if read_file_properties {
        fs::metadata(&path)
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis())
    } else {
        existing_modified_ms
    };
    let duration_ms = existing_duration_ms;
    let quick_fingerprint = quick_fingerprint(&path, size_bytes, modified_ms);

    MediaFile {
        path: path.to_string_lossy().to_string(),
        relative_path,
        file_name,
        title,
        group_title,
        extension,
        size_bytes,
        duration_ms,
        modified_ms,
        quick_fingerprint,
        kind_guess,
        year,
        season,
        episode,
        episode_sort_key: episode_info.episode_sort_key,
        episode_label: episode_info.episode_label,
        poster_path: None,
        backdrop_path: None,
    }
}

#[derive(Clone, Debug, Default)]
struct EpisodeInfo {
    season: Option<u32>,
    episode: Option<u32>,
    episode_sort_key: Option<u32>,
    episode_label: Option<String>,
}

impl EpisodeInfo {
    fn from_parts(season: Option<u32>, episode: Option<u32>) -> Self {
        Self {
            season,
            episode,
            episode_sort_key: episode.map(episode_sort_key),
            episode_label: None,
        }
    }
}

fn episode_sort_key(episode: u32) -> u32 {
    episode.saturating_mul(1000)
}

fn is_video_file(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };

    matches!(
        extension.to_ascii_lowercase().as_str(),
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "m4v" | "ts" | "m2ts" | "webm"
    )
}

fn should_skip_dir(path: &Path, metadata: &fs::Metadata, options: &ScanOptions) -> bool {
    if is_reparse_point(metadata) {
        return true;
    }

    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let lower_name = name.to_ascii_lowercase();

    options
        .ignored_dir_names
        .iter()
        .any(|ignored| lower_name == *ignored)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

fn should_skip_file(path: &Path, size_bytes: u64, options: &ScanOptions) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let lower_name = name.to_ascii_lowercase();

    if options
        .ignored_file_fragments
        .iter()
        .any(|ignored| lower_name.contains(ignored))
    {
        return true;
    }

    if is_extra_feature_file(path, &lower_name) {
        return true;
    }

    // Avoid importing tiny sample clips as real media. Keep the threshold conservative.
    size_bytes < 8 * 1024 * 1024 && lower_name.contains("sample")
}

fn is_extra_feature_file(path: &Path, lower_name: &str) -> bool {
    let lower_path = path.to_string_lossy().to_ascii_lowercase();
    let in_extra_dir = lower_path.contains("\\extra\\")
        || lower_path.contains("/extra/")
        || lower_path.contains("\\extras\\")
        || lower_path.contains("/extras/")
        || lower_path.contains("\\sps\\")
        || lower_path.contains("/sps/");

    if in_extra_dir {
        return true;
    }

    [
        "ncop",
        "nced",
        " menu ",
        "teaser",
        "trailer",
        "web yokoku",
        "yokoku",
        "pv",
        "cm",
    ]
    .iter()
    .any(|marker| lower_name.contains(marker))
}

fn clean_item_title(value: &str) -> String {
    let without_numeric_brackets = remove_numeric_bracket_tokens(value);
    let normalized = normalize_separators(&without_numeric_brackets);
    let without_episode = remove_episode_markers(&normalized);
    let without_year = strip_year(&without_episode);
    let without_release_tags = strip_release_tags(&without_year);
    compact_spaces(&without_release_tags)
}

fn remove_numeric_bracket_tokens(value: &str) -> String {
    let mut output = String::new();
    let mut inside_bracket = false;
    let mut token = String::new();

    for character in value.chars() {
        match character {
            '[' | '(' | '\u{3010}' | '\u{3016}' => {
                inside_bracket = true;
                token.clear();
            }
            ']' | ')' | '\u{3011}' | '\u{3017}' if inside_bracket => {
                let trimmed = token.trim();
                if !(trimmed.len() <= 3
                    && trimmed.chars().all(|character| character.is_ascii_digit()))
                {
                    output.push(' ');
                    output.push_str(trimmed);
                    output.push(' ');
                }
                inside_bracket = false;
                token.clear();
            }
            _ if inside_bracket => token.push(character),
            _ => output.push(character),
        }
    }

    if inside_bracket {
        output.push_str(&token);
    }

    output
}

fn infer_group_title(
    root: &Path,
    path: &Path,
    file_title: &str,
    kind: MediaKindGuess,
    season: Option<u32>,
    episode: Option<u32>,
) -> String {
    let parent = path.parent();

    match kind {
        MediaKindGuess::Movie => movie_parent_title(root, parent, file_title),
        MediaKindGuess::Series | MediaKindGuess::Anime => {
            let mut base_title = None;
            if season.is_some() || episode.is_some() {
                if let Some(title) = infer_series_group_from_ancestors(root, parent, file_title) {
                    base_title = Some(title);
                }
            }

            if base_title.is_none() && matches!(kind, MediaKindGuess::Anime) {
                base_title = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .and_then(infer_bracketed_series_title);
            }

            if base_title.is_none() {
                base_title = non_root_parent_title(root, parent)
                    .filter(|title| !is_generic_series_subdir(title));
            }

            let title = base_title.unwrap_or_else(|| file_title.to_string());
            format_season_group_title(&title, season)
        }
    }
}

fn non_root_parent_title(root: &Path, parent: Option<&Path>) -> Option<String> {
    let parent = parent?;
    if parent == root {
        return None;
    }

    parent
        .file_name()
        .and_then(|name| name.to_str())
        .map(clean_item_title)
        .filter(|title| !title.is_empty())
}

fn movie_parent_title(root: &Path, parent: Option<&Path>, file_title: &str) -> String {
    let Some(parent_path) = parent else {
        return file_title.to_string();
    };
    let Some(parent_title) = non_root_parent_title(root, Some(parent_path)) else {
        return file_title.to_string();
    };

    if is_disc_or_bluray_part_dir(&parent_title) {
        if let Some(grandparent_title) = non_root_parent_title(root, parent_path.parent()) {
            if !is_movie_category_dir(&grandparent_title)
                && !is_year_dir(&grandparent_title)
                && !is_generic_series_subdir(&grandparent_title)
            {
                return grandparent_title;
            }
        }
        return file_title.to_string();
    }

    if is_movie_category_dir(&parent_title)
        || parent_path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(parse_season_from_text)
            .is_some()
        || is_year_dir(&parent_title)
        || is_generic_series_subdir(&parent_title)
    {
        file_title.to_string()
    } else {
        parent_title
    }
}

fn is_disc_or_bluray_part_dir(title: &str) -> bool {
    let compact = title
        .to_ascii_lowercase()
        .replace(['.', '_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if matches!(compact.as_str(), "bdmv" | "stream" | "certificate") {
        return true;
    }
    let tokens = compact.split_whitespace().collect::<Vec<_>>();
    let Some(last) = tokens.last().copied() else {
        return false;
    };
    if matches!(
        last,
        "d1" | "d2"
            | "d3"
            | "d4"
            | "disc1"
            | "disc2"
            | "disc3"
            | "disc4"
            | "disk1"
            | "disk2"
            | "cd1"
            | "cd2"
    ) {
        return true;
    }
    tokens.len() >= 2
        && matches!(tokens[tokens.len() - 2], "disc" | "disk" | "cd")
        && tokens[tokens.len() - 1]
            .chars()
            .all(|character| character.is_ascii_digit())
}

fn infer_series_group_from_ancestors(
    root: &Path,
    parent: Option<&Path>,
    _file_title: &str,
) -> Option<String> {
    let mut current = parent;
    while let Some(dir) = current {
        if dir == root {
            break;
        }

        if is_season_dir(dir) {
            if let Some(title) = season_series_title_from_path(dir) {
                return Some(title);
            }
            if let Some(title) = non_root_parent_title(root, dir.parent()) {
                return Some(title);
            }
        }

        if let Some(title) = non_root_parent_title(root, Some(dir)) {
            if !is_generic_series_subdir(&title) {
                return Some(title);
            }
        }

        current = dir.parent();
    }

    None
}

fn infer_bracketed_series_title(value: &str) -> Option<String> {
    let mut inside_bracket = false;
    let mut token = String::new();
    let mut tokens = Vec::new();

    for character in value.chars() {
        match character {
            '[' | '(' | '\u{3010}' | '\u{3016}' => {
                inside_bracket = true;
                token.clear();
            }
            ']' | ')' | '\u{3011}' | '\u{3017}' if inside_bracket => {
                let title = clean_item_title(&token);
                if !title.is_empty() {
                    tokens.push(title);
                }
                inside_bracket = false;
                token.clear();
            }
            _ if inside_bracket => token.push(character),
            _ => {}
        }
    }

    tokens
        .into_iter()
        .find(|title| is_likely_series_title_token(title))
        .map(|title| title.trim_end_matches(['!', '\u{ff01}']).trim().to_string())
        .filter(|title| !title.is_empty())
}

fn is_likely_series_title_token(title: &str) -> bool {
    let compact = title
        .to_ascii_lowercase()
        .replace(['.', '_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    if compact.is_empty()
        || compact.chars().all(|character| character.is_ascii_digit())
        || compact.contains("raw")
        || compact.contains("sub")
        || compact.contains("subtitle")
        || compact.contains("1080p")
        || compact.contains("2160p")
        || compact.contains("720p")
        || compact.contains("baha")
        || compact.contains("web")
        || compact.contains("aac")
        || compact.contains("hevc")
    {
        return false;
    }

    title.chars().any(|character| {
        ('\u{4e00}'..='\u{9fff}').contains(&character) || character.is_ascii_alphabetic()
    })
}

fn season_series_title_from_path(path: &Path) -> Option<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(strip_season_text)
        .map(clean_item_title)
        .filter(|title| !title.is_empty() && !is_generic_series_subdir(title))
}

fn strip_season_text(value: &str) -> Option<&str> {
    let lower = value.to_ascii_lowercase();
    if let Some(index) = lower.find(" season ") {
        return Some(value[..index].trim());
    }
    if let Some(index) = lower.find("season") {
        return Some(value[..index].trim());
    }
    if let Some(index) = find_embedded_season_index(&lower) {
        return Some(value[..index].trim());
    }
    value
        .find('\u{7b2c}')
        .or_else(|| value.find('\u{5b63}'))
        .map(|index| value[..index].trim())
}

fn format_season_group_title(title: &str, season: Option<u32>) -> String {
    let clean_title = strip_display_season_suffix(title)
        .map(clean_item_title)
        .unwrap_or_else(|| title.to_string());
    let clean_title = compact_spaces(&clean_title);
    let Some(season) = season else {
        return clean_title;
    };
    if clean_title
        .chars()
        .any(|character| ('\u{4e00}'..='\u{9fff}').contains(&character))
    {
        format!("{clean_title} \u{7b2c}{season}\u{5b63}")
    } else {
        format!("{clean_title} Season {season}")
    }
}

fn strip_display_season_suffix(value: &str) -> Option<&str> {
    strip_season_text(value).filter(|title| !title.trim().is_empty())
}

fn is_generic_series_subdir(title: &str) -> bool {
    let normalized = title.to_ascii_lowercase().replace(['.', '_', '-'], " ");
    let compact = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.starts_with("www uindex org")
        || compact.contains("eztvx to")
        || compact.contains("rarbg")
        || compact.contains("torrent")
    {
        return true;
    }
    matches!(
        compact.as_str(),
        "1080p"
            | "2160p"
            | "720p"
            | "480p"
            | "4k"
            | "uhd"
            | "hdr"
            | "remux"
            | "bluray"
            | "blu ray"
            | "web dl"
            | "webrip"
            | "hevc"
            | "h264"
            | "h265"
            | "x264"
            | "x265"
            | "episodes"
            | "episode"
            | "video"
            | "videos"
            | "source"
            | "extra"
            | "extras"
            | "sps"
            | "anime"
            | "animation"
            | "show"
            | "shows"
            | "series"
            | "tv"
            | "tv series"
            | "\u{52a8}\u{6f2b}"
            | "\u{52a8}\u{753b}"
            | "\u{756a}\u{5267}"
            | "\u{5267}\u{96c6}"
            | "\u{7535}\u{89c6}\u{5267}"
    )
}

fn is_movie_category_dir(title: &str) -> bool {
    is_movie_root_dir(title) || is_movie_bucket_dir(title)
}

fn is_movie_root_dir(title: &str) -> bool {
    if title.contains('\u{7535}') && title.contains('\u{5f71}') && !is_series_root_dir(title) {
        return true;
    }
    let compact = title
        .to_ascii_lowercase()
        .replace(['.', '_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let tokens = compact.split_whitespace().collect::<Vec<_>>();
    if tokens
        .iter()
        .any(|token| matches!(*token, "movie" | "movies" | "film" | "films"))
    {
        return true;
    }
    matches!(
        compact.as_str(),
        "movie" | "movies" | "film" | "films" | "cinema" | "\u{7535}\u{5f71}"
    )
}

fn is_movie_bucket_dir(title: &str) -> bool {
    let compact = title
        .to_ascii_lowercase()
        .replace(['.', '_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        compact.as_str(),
        "watched"
            | "seen"
            | "unwatched"
            | "to watch"
            | "\u{5df2}\u{770b}"
            | "\u{5df2}\u{770b}\u{8fc7}"
            | "\u{672a}\u{770b}"
            | "\u{60f3}\u{770b}"
            | "\u{4e00}\u{5468}\u{60f3}\u{770b}"
            | "\u{4e2d}\u{56fd}"
            | "\u{65e5}\u{672c}"
            | "\u{97e9}\u{56fd}"
            | "\u{6b27}\u{6d32}"
            | "\u{82f1}\u{7f8e}"
            | "\u{7f8e}\u{56fd}"
            | "\u{82f1}\u{56fd}"
            | "\u{6cd5}\u{56fd}"
            | "\u{9999}\u{6e2f}"
            | "\u{53f0}\u{6e7e}"
    )
}

fn is_year_dir(title: &str) -> bool {
    let trimmed = title.trim();
    trimmed.len() == 4
        && trimmed.chars().all(|character| character.is_ascii_digit())
        && parse_year(trimmed).is_some()
}

fn is_series_root_dir(title: &str) -> bool {
    let compact = title
        .to_ascii_lowercase()
        .replace(['.', '_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        compact.as_str(),
        "series"
            | "show"
            | "shows"
            | "tv"
            | "tv series"
            | "\u{5267}\u{96c6}"
            | "\u{7535}\u{89c6}\u{5267}"
            | "\u{8fde}\u{7eed}\u{5267}"
    )
}

fn is_anime_root_dir(title: &str) -> bool {
    let compact = title
        .to_ascii_lowercase()
        .replace(['.', '_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        compact.as_str(),
        "anime" | "animation" | "\u{52a8}\u{6f2b}" | "\u{52a8}\u{753b}" | "\u{756a}\u{5267}"
    )
}

fn clean_path_component(component: &std::ffi::OsStr) -> Option<String> {
    component
        .to_str()
        .map(clean_item_title)
        .filter(|title| !title.is_empty())
}

fn path_has_component_matching(path: &Path, predicate: fn(&str) -> bool) -> bool {
    path.components().any(|component| {
        let std::path::Component::Normal(value) = component else {
            return false;
        };
        clean_path_component(value)
            .as_deref()
            .is_some_and(predicate)
    })
}

fn is_movie_context(path: &Path) -> bool {
    let has_movie_root = path_has_component_matching(path, is_movie_root_dir);
    if has_movie_root {
        return true;
    }

    let has_series_or_anime_root = path_has_component_matching(path, is_series_root_dir)
        || path_has_component_matching(path, is_anime_root_dir);
    !has_series_or_anime_root && path_has_component_matching(path, is_movie_bucket_dir)
}

fn is_season_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(parse_season_from_text)
        .is_some()
}

fn guess_kind(
    path: &Path,
    season: Option<u32>,
    episode: Option<u32>,
    movie_context: bool,
) -> MediaKindGuess {
    let lower_path = path.to_string_lossy().to_ascii_lowercase();
    let path_text = path.to_string_lossy();

    if movie_context && episode.is_none() {
        return MediaKindGuess::Movie;
    }

    if lower_path.contains("anime")
        || path_text.contains("\u{52a8}\u{6f2b}")
        || path_text.contains("\u{52a8}\u{753b}")
        || path_text.contains("\u{756a}\u{5267}")
    {
        return MediaKindGuess::Anime;
    }

    if season.is_some()
        || episode.is_some()
        || path_text.contains('\u{96c6}')
        || path_text.contains('\u{5b63}')
    {
        return MediaKindGuess::Series;
    }

    MediaKindGuess::Movie
}

#[cfg(test)]
fn infer_episode_marker(
    file_name: &str,
    relative_path: &str,
    path: &Path,
) -> (Option<u32>, Option<u32>) {
    let info = infer_episode_marker_for_context(file_name, relative_path, path, false);
    (info.season, info.episode)
}

fn infer_episode_marker_for_context(
    file_name: &str,
    relative_path: &str,
    path: &Path,
    movie_context: bool,
) -> EpisodeInfo {
    if movie_context {
        let file_info = parse_strong_episode_marker_info(file_name);
        let path_info = parse_strong_episode_marker_info(relative_path);
        return merge_episode_info(file_info, path_info, None);
    }

    let file_info = parse_episode_marker_info(file_name);
    let path_info = parse_episode_marker_info(relative_path);
    let standalone_episode = if file_info.episode.is_none() && path_info.episode.is_none() {
        if looks_like_series_path(relative_path, path) {
            parse_standalone_episode_number(file_name)
        } else {
            None
        }
    } else {
        None
    };
    merge_episode_info(
        file_info,
        path_info,
        infer_season_from_ancestors(path).or_else(|| standalone_episode.map(|_| 1)),
    )
    .with_standalone_episode(standalone_episode)
}

impl EpisodeInfo {
    fn with_standalone_episode(mut self, episode: Option<u32>) -> Self {
        if self.episode.is_none() {
            self.episode = episode;
            self.episode_sort_key = episode.map(episode_sort_key);
        }
        if self.season.is_none() && self.episode.is_some() {
            self.season = Some(1);
        }
        self
    }
}

fn merge_episode_info(
    file_info: EpisodeInfo,
    path_info: EpisodeInfo,
    fallback_season: Option<u32>,
) -> EpisodeInfo {
    let mut info = if file_info.episode.is_some() {
        EpisodeInfo {
            season: file_info.season.or(path_info.season).or(fallback_season),
            ..file_info
        }
    } else if path_info.episode.is_some() {
        EpisodeInfo {
            season: file_info.season.or(path_info.season).or(fallback_season),
            ..path_info
        }
    } else {
        EpisodeInfo {
            season: file_info.season.or(path_info.season).or(fallback_season),
            episode: None,
            episode_sort_key: None,
            episode_label: None,
        }
    };
    if info.season.is_none() && info.episode.is_some() {
        info.season = Some(1);
    }
    info
}

fn parse_strong_episode_marker_info(file_name: &str) -> EpisodeInfo {
    let lower = file_name.to_ascii_lowercase();

    if let Some((season, episode)) = parse_sxe_marker(&lower) {
        return EpisodeInfo::from_parts(season, episode);
    }

    if let Some((season, episode)) = parse_s_separated_episode(&lower) {
        return EpisodeInfo::from_parts(season, episode);
    }

    if let Some((season, episode)) = parse_season_episode_words(&lower) {
        if episode.is_some() {
            return EpisodeInfo::from_parts(season, episode);
        }
    }

    if let Some((season, episode)) = parse_chinese_season_episode(file_name) {
        if season.is_some() && episode.is_some() {
            return EpisodeInfo::from_parts(season, episode);
        }
    }

    EpisodeInfo::default()
}

#[cfg(test)]
fn parse_episode_marker(file_name: &str) -> (Option<u32>, Option<u32>) {
    let info = parse_episode_marker_info(file_name);
    (info.season, info.episode)
}

fn parse_episode_marker_info(file_name: &str) -> EpisodeInfo {
    let lower = file_name.to_ascii_lowercase();

    if let Some((season, episode)) = parse_sxe_marker(&lower) {
        return EpisodeInfo::from_parts(season, episode);
    }

    if let Some((season, episode)) = parse_s_separated_episode(&lower) {
        return EpisodeInfo::from_parts(season, episode);
    }

    if let Some((season, episode)) = parse_season_episode_words(&lower) {
        return EpisodeInfo::from_parts(season, episode);
    }

    if let Some((season, episode)) = parse_chinese_season_episode(file_name) {
        return EpisodeInfo::from_parts(season, episode);
    }

    if let Some(episode) = parse_chinese_episode(file_name) {
        return EpisodeInfo::from_parts(None, Some(episode));
    }

    if let Some(info) = parse_bracketed_episode(file_name) {
        return info;
    }

    EpisodeInfo::default()
}

fn parse_sxe_marker(value: &str) -> Option<(Option<u32>, Option<u32>)> {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index + 3 < bytes.len() {
        if bytes[index] != b's' {
            index += 1;
            continue;
        }

        let season_start = index + 1;
        let mut season_end = season_start;
        while season_end < bytes.len()
            && season_end - season_start < 2
            && bytes[season_end].is_ascii_digit()
        {
            season_end += 1;
        }
        if season_end == season_start || season_end >= bytes.len() || bytes[season_end] != b'e' {
            index += 1;
            continue;
        }

        let episode_start = season_end + 1;
        let mut episode_end = episode_start;
        while episode_end < bytes.len()
            && episode_end - episode_start < 3
            && bytes[episode_end].is_ascii_digit()
        {
            episode_end += 1;
        }
        if episode_end == episode_start {
            index += 1;
            continue;
        }

        let season = value[season_start..season_end].parse().ok();
        let episode = value[episode_start..episode_end].parse().ok();
        return Some((season, episode));
    }

    None
}

fn parse_season_episode_words(value: &str) -> Option<(Option<u32>, Option<u32>)> {
    let season = find_number_after(value, "season").or_else(|| parse_s_prefix_season(value));
    let episode = find_number_after(value, "episode ")
        .or_else(|| find_number_after(value, "episode"))
        .or_else(|| find_number_after(value, " ep"))
        .or_else(|| find_number_after(value, " ep."))
        .or_else(|| find_number_after(value, " e"))
        .or_else(|| find_number_after(value, ".e"));

    if season.is_some() || episode.is_some() {
        Some((season, episode))
    } else {
        None
    }
}

fn parse_s_separated_episode(value: &str) -> Option<(Option<u32>, Option<u32>)> {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index + 3 < bytes.len() {
        if bytes[index] != b's' {
            index += 1;
            continue;
        }

        let previous_ok = index == 0 || !bytes[index - 1].is_ascii_alphanumeric();
        if !previous_ok {
            index += 1;
            continue;
        }

        let season_start = index + 1;
        let mut season_end = season_start;
        while season_end < bytes.len()
            && season_end - season_start < 2
            && bytes[season_end].is_ascii_digit()
        {
            season_end += 1;
        }
        if season_end == season_start || season_end >= bytes.len() {
            index += 1;
            continue;
        }
        if bytes[season_end] == b'e' || bytes[season_end].is_ascii_alphanumeric() {
            index += 1;
            continue;
        }

        let first_delimiter = bytes[season_end];
        if first_delimiter == b'.' {
            index += 1;
            continue;
        }

        let mut cursor = season_end;
        while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t' | b'-' | b'_' | b'.') {
            cursor += 1;
        }
        if cursor == season_end || cursor >= bytes.len() {
            index += 1;
            continue;
        }

        let episode_start = cursor;
        let mut episode_end = episode_start;
        while episode_end < bytes.len()
            && episode_end - episode_start < 3
            && bytes[episode_end].is_ascii_digit()
        {
            episode_end += 1;
        }
        if episode_end == episode_start {
            index += 1;
            continue;
        }
        if episode_end < bytes.len() && bytes[episode_end].is_ascii_alphanumeric() {
            index += 1;
            continue;
        }
        if episode_end + 1 < bytes.len()
            && bytes[episode_end] == b'.'
            && bytes[episode_end + 1].is_ascii_digit()
        {
            index += 1;
            continue;
        }

        let season = value[season_start..season_end].parse().ok();
        let episode = value[episode_start..episode_end].parse().ok();
        return Some((season, episode));
    }

    None
}

fn parse_bracketed_episode(value: &str) -> Option<EpisodeInfo> {
    let mut inside_bracket = false;
    let mut token = String::new();
    for character in value.chars() {
        match character {
            '[' | '(' | '\u{3010}' | '\u{3016}' => {
                inside_bracket = true;
                token.clear();
            }
            ']' | ')' | '\u{3011}' | '\u{3017}' if inside_bracket => {
                let trimmed = token.trim();
                if let Some(info) = parse_episode_token(trimmed) {
                    return Some(info);
                }
                inside_bracket = false;
                token.clear();
            }
            _ if inside_bracket => token.push(character),
            _ => {}
        }
    }

    None
}

fn parse_episode_token(value: &str) -> Option<EpisodeInfo> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 5 {
        return None;
    }

    if trimmed.chars().all(|character| character.is_ascii_digit()) {
        let episode = trimmed.parse::<u32>().ok()?;
        return (1..=999)
            .contains(&episode)
            .then(|| EpisodeInfo::from_parts(None, Some(episode)));
    }

    let (integer, decimal) = trimmed.split_once('.')?;
    if integer.is_empty()
        || decimal.is_empty()
        || decimal.len() > 2
        || !integer.chars().all(|character| character.is_ascii_digit())
        || !decimal.chars().all(|character| character.is_ascii_digit())
    {
        return None;
    }

    let episode = integer.parse::<u32>().ok()?;
    let decimal_value = decimal.parse::<u32>().ok()?;
    if !(1..=999).contains(&episode) || decimal_value == 0 {
        return None;
    }
    let scale = if decimal.len() == 1 { 100 } else { 10 };
    let sort_key = episode_sort_key(episode).saturating_add(decimal_value.saturating_mul(scale));
    Some(EpisodeInfo {
        season: None,
        episode: Some(episode),
        episode_sort_key: Some(sort_key),
        episode_label: Some(trimmed.to_string()),
    })
}

fn parse_chinese_season_episode(file_name: &str) -> Option<(Option<u32>, Option<u32>)> {
    let season = parse_chinese_number_before_marker(file_name, '\u{5b63}');
    let episode = parse_chinese_number_before_marker(file_name, '\u{96c6}')
        .or_else(|| parse_chinese_number_before_marker(file_name, '\u{8bdd}'));

    if season.is_some() || episode.is_some() {
        Some((season, episode))
    } else {
        None
    }
}

fn parse_chinese_episode(file_name: &str) -> Option<u32> {
    parse_chinese_number_before_marker(file_name, '\u{96c6}')
        .or_else(|| parse_chinese_number_before_marker(file_name, '\u{8bdd}'))
}

fn infer_season_from_ancestors(path: &Path) -> Option<u32> {
    let mut current = path.parent();
    while let Some(dir) = current {
        if let Some(season) = dir
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(parse_season_from_text)
        {
            return Some(season);
        }
        current = dir.parent();
    }
    None
}

fn looks_like_series_path(relative_path: &str, path: &Path) -> bool {
    let lower = relative_path.to_ascii_lowercase();
    let text = path.to_string_lossy();
    lower.contains("season")
        || lower.contains("episode")
        || lower.contains("series")
        || lower.contains("anime")
        || text.contains('\u{5b63}')
        || text.contains('\u{96c6}')
        || text.contains('\u{8bdd}')
        || text.contains("\u{5267}\u{96c6}")
        || text.contains("\u{7535}\u{89c6}\u{5267}")
        || text.contains("\u{52a8}\u{6f2b}")
        || text.contains("\u{52a8}\u{753b}")
        || text.contains("\u{756a}\u{5267}")
        || path.ancestors().any(is_season_dir)
}

fn parse_standalone_episode_number(file_name: &str) -> Option<u32> {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(file_name)
        .trim();
    let cleaned = stem.trim_matches(|character: char| {
        character.is_whitespace()
            || matches!(
                character,
                '[' | ']' | '(' | ')' | '{' | '}' | '-' | '_' | '.'
            )
    });
    let candidate = cleaned
        .strip_prefix("EP")
        .or_else(|| cleaned.strip_prefix("Ep"))
        .or_else(|| cleaned.strip_prefix("ep"))
        .or_else(|| cleaned.strip_prefix('E'))
        .or_else(|| cleaned.strip_prefix('e'))
        .unwrap_or(cleaned)
        .trim();

    if candidate.is_empty()
        || candidate.len() > 3
        || !candidate
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        return None;
    }

    candidate
        .parse::<u32>()
        .ok()
        .filter(|episode| (1..=999).contains(episode))
}

fn parse_season_from_text(value: &str) -> Option<u32> {
    let lower = value.to_ascii_lowercase();
    find_number_after(&lower, "season")
        .or_else(|| parse_s_prefix_season(&lower))
        .or_else(|| parse_embedded_s_season(&lower))
        .or_else(|| parse_chinese_number_before_marker(value, '\u{5b63}'))
}

fn parse_s_prefix_season(value: &str) -> Option<u32> {
    let trimmed = value.trim();
    let rest = trimmed.strip_prefix('s')?;
    if rest.is_empty()
        || rest.len() > 2
        || !rest.chars().all(|character| character.is_ascii_digit())
    {
        return None;
    }
    rest.parse().ok()
}

fn parse_embedded_s_season(value: &str) -> Option<u32> {
    let index = find_embedded_season_index(value)?;
    let rest = value[index..].strip_prefix('s')?;
    let digits = rest
        .chars()
        .skip(0)
        .take_while(|character| character.is_ascii_digit())
        .collect::<String>();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    digits.parse().ok()
}

fn find_embedded_season_index(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    for index in 0..bytes.len() {
        if bytes[index] != b's' {
            continue;
        }
        let previous_ok = index == 0 || !bytes[index - 1].is_ascii_alphanumeric();
        if !previous_ok {
            continue;
        }
        let mut cursor = index + 1;
        while cursor < bytes.len() && cursor - index <= 3 && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if cursor == index + 1 {
            continue;
        }
        let next_ok = cursor >= bytes.len() || !bytes[cursor].is_ascii_alphanumeric();
        if next_ok {
            return Some(index);
        }
    }
    None
}

fn parse_chinese_number_before_marker(value: &str, end_marker: char) -> Option<u32> {
    let end = value.find(end_marker)?;
    let prefix = &value[..end];
    let start = prefix.rfind('\u{7b2c}')? + '\u{7b2c}'.len_utf8();
    parse_chinese_or_ascii_number(prefix[start..].trim())
}
fn parse_chinese_or_ascii_number(value: &str) -> Option<u32> {
    if value.is_empty() {
        return None;
    }

    if value.chars().all(|character| character.is_ascii_digit()) {
        return value.parse().ok();
    }

    let mut total = 0_u32;
    let mut current = 0_u32;
    let mut matched = false;

    for character in value.chars() {
        match character {
            '\u{96f6}' | '\u{3007}' => {
                current = 0;
                matched = true;
            }
            '\u{4e00}' => {
                current = 1;
                matched = true;
            }
            '\u{4e8c}' | '\u{4e24}' => {
                current = 2;
                matched = true;
            }
            '\u{4e09}' => {
                current = 3;
                matched = true;
            }
            '\u{56db}' => {
                current = 4;
                matched = true;
            }
            '\u{4e94}' => {
                current = 5;
                matched = true;
            }
            '\u{516d}' => {
                current = 6;
                matched = true;
            }
            '\u{4e03}' => {
                current = 7;
                matched = true;
            }
            '\u{516b}' => {
                current = 8;
                matched = true;
            }
            '\u{4e5d}' => {
                current = 9;
                matched = true;
            }
            '\u{5341}' => {
                total += if current == 0 { 10 } else { current * 10 };
                current = 0;
                matched = true;
            }
            _ => return None,
        }
    }

    if matched {
        Some(total + current)
    } else {
        None
    }
}

fn parse_year(value: &str) -> Option<u32> {
    let mut digits = String::new();

    for character in value.chars() {
        if character.is_ascii_digit() {
            digits.push(character);
            if digits.len() == 4 {
                let year = digits.parse::<u32>().ok()?;
                if (1888..=2100).contains(&year) {
                    return Some(year);
                }
                digits.remove(0);
            }
        } else {
            digits.clear();
        }
    }

    None
}
fn quick_fingerprint(path: &Path, size_bytes: u64, modified_ms: Option<u128>) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.to_string_lossy()
        .to_ascii_lowercase()
        .replace('\\', "/")
        .hash(&mut hasher);
    size_bytes.hash(&mut hasher);
    modified_ms.unwrap_or_default().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn normalize_separators(value: &str) -> String {
    value
        .replace(['.', '_', '-'], " ")
        .replace(['[', ']', '(', ')'], " ")
}

fn remove_episode_markers(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    let Some(index) = find_episode_marker_index(&lower) else {
        return value.to_string();
    };
    value[..index].to_string()
}

fn find_episode_marker_index(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    for index in 0..bytes.len() {
        if bytes[index] != b's' {
            continue;
        }
        let mut cursor = index + 1;
        while cursor < bytes.len() && cursor - index <= 3 && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if cursor > index + 1 && cursor < bytes.len() && bytes[cursor] == b'e' {
            return Some(index);
        }
    }

    value
        .find(" season ")
        .or_else(|| value.find(" episode "))
        .or_else(|| value.find(" ep"))
        .or_else(|| find_chinese_episode_marker_index(value))
}

fn find_chinese_episode_marker_index(value: &str) -> Option<usize> {
    for (index, character) in value.char_indices() {
        if character != '\u{7b2c}' {
            continue;
        }
        let mut saw_number = false;
        for marker in value[index + character.len_utf8()..].chars() {
            if marker.is_whitespace() {
                continue;
            }
            if marker.is_ascii_digit() || is_chinese_number_character(marker) {
                saw_number = true;
                continue;
            }
            if saw_number && matches!(marker, '\u{5b63}' | '\u{96c6}' | '\u{8bdd}') {
                return Some(index);
            }
            break;
        }
    }
    None
}

fn is_chinese_number_character(character: char) -> bool {
    matches!(
        character,
        '\u{96f6}'
            | '\u{3007}'
            | '\u{4e00}'
            | '\u{4e8c}'
            | '\u{4e24}'
            | '\u{4e09}'
            | '\u{56db}'
            | '\u{4e94}'
            | '\u{516d}'
            | '\u{4e03}'
            | '\u{516b}'
            | '\u{4e5d}'
            | '\u{5341}'
            | '\u{767e}'
    )
}
fn strip_year(value: &str) -> String {
    let Some(year) = parse_year(value) else {
        return value.to_string();
    };
    value.replace(&year.to_string(), " ")
}

fn strip_release_tags(value: &str) -> String {
    let tokens = value.split_whitespace().collect::<Vec<_>>();
    let mut kept = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        let lower = token.to_ascii_lowercase();
        if lower == "web"
            && tokens
                .get(index + 1)
                .is_some_and(|next| next.eq_ignore_ascii_case("dl"))
        {
            index += 2;
            continue;
        }
        if is_release_tag_token(&lower) {
            index += 1;
            continue;
        }
        kept.push(token);
        index += 1;
    }
    kept.join(" ")
}

fn is_release_tag_token(value: &str) -> bool {
    matches!(
        value,
        "2160p"
            | "1080p"
            | "720p"
            | "480p"
            | "bluray"
            | "webrip"
            | "hdr"
            | "hevc"
            | "x265"
            | "x264"
            | "aac"
            | "dts"
            | "remux"
            | "mkv"
            | "mp4"
            | "avi"
            | "mov"
            | "wmv"
            | "m2ts"
    )
}

fn compact_spaces(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .trim_matches(|character| {
            matches!(
                character,
                '"' | '\''
                    | '\u{201c}'
                    | '\u{201d}'
                    | '\u{2018}'
                    | '\u{2019}'
                    | '\u{300c}'
                    | '\u{300d}'
                    | '\u{300e}'
                    | '\u{300f}'
            )
        })
        .trim()
        .to_string()
}

fn find_number_after(value: &str, marker: &str) -> Option<u32> {
    let start = value.find(marker)? + marker.len();
    let tail = &value[start..];
    let mut chars = tail.chars().peekable();

    while let Some(character) = chars.peek().copied() {
        if character.is_whitespace() || matches!(character, '-' | '_' | '.') {
            chars.next();
        } else {
            break;
        }
    }

    let digits = chars
        .take_while(|character| character.is_ascii_digit())
        .collect::<String>();

    if digits.is_empty() {
        None
    } else {
        digits
            .parse::<u32>()
            .ok()
            .filter(|value| (1..=999).contains(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sxxexx_episode_markers() {
        let (season, episode) = parse_episode_marker("Show.Name.S02E09.mkv");

        assert_eq!(season, Some(2));
        assert_eq!(episode, Some(9));
    }

    #[test]
    fn parses_chinese_episode_markers() {
        let (season, episode) = parse_episode_marker("\u{67d0}\u{5267} \u{7b2c}12\u{96c6}.mkv");

        assert_eq!(season, None);
        assert_eq!(episode, Some(12));
    }

    #[test]
    fn parses_chinese_season_episode_markers() {
        let (season, episode) =
            parse_episode_marker("\u{67d0}\u{5267} \u{7b2c}2\u{5b63} \u{7b2c}03\u{96c6}.mkv");

        assert_eq!(season, Some(2));
        assert_eq!(episode, Some(3));
    }

    #[test]
    fn parses_short_sxe_and_chinese_anime_episode_markers() {
        let (season, episode) = parse_episode_marker("Show.Name.S1E2.mkv");
        assert_eq!(season, Some(1));
        assert_eq!(episode, Some(2));

        let (season, episode) =
            parse_episode_marker("\u{67d0}\u{52a8}\u{753b} \u{7b2c}01\u{8bdd}.mkv");
        assert_eq!(season, None);
        assert_eq!(episode, Some(1));
    }

    #[test]
    fn scans_standalone_episode_numbers_from_season_directory() {
        let root = unique_temp_dir("scanner-standalone-episodes")
            .join("\u{5f71}\u{89c6}\u{592a}\u{68d2}\u{4e86}");
        let season_dir = root
            .join("\u{7535}\u{89c6}\u{5267}")
            .join("\u{5267}\u{540d}")
            .join("\u{7b2c}1\u{5b63}");
        fs::create_dir_all(&season_dir).expect("create season dir");
        write_large_video(&season_dir.join("01.mkv"));
        write_large_video(&season_dir.join("02.mkv"));

        let results = scan_video_files(root.clone()).expect("scan root");

        assert_eq!(results.len(), 2);
        assert!(results
            .iter()
            .all(|file| file.group_title == "\u{5267}\u{540d} \u{7b2c}1\u{5b63}"));
        assert!(results.iter().all(|file| file.season == Some(1)));
        assert_eq!(results[0].episode, Some(1));
        assert_eq!(results[1].episode, Some(2));
        assert!(matches!(results[0].kind_guess, MediaKindGuess::Series));

        let temp_root = root.parent().expect("temp root").to_path_buf();
        fs::remove_dir_all(temp_root).expect("cleanup temp dir");
    }

    #[test]
    fn extracts_year_and_clean_title() {
        assert_eq!(parse_year("Movie.Name.2019.1080p"), Some(2019));
        assert_eq!(
            clean_item_title("Movie.Name.2019.1080p.WEB-DL"),
            "Movie Name"
        );
        assert_eq!(
            clean_item_title("\u{6307}\u{73af}\u{738b} \u{7b2c}1\u{90e8}.mkv"),
            "\u{6307}\u{73af}\u{738b} \u{7b2c}1\u{90e8}"
        );
        assert_eq!(
            clean_item_title("\u{6307}\u{73af}\u{738b} \u{7b2c}1\u{96c6}.mkv"),
            "\u{6307}\u{73af}\u{738b}"
        );
        assert_eq!(clean_item_title("Le.meraviglie.mkv"), "Le meraviglie");
    }

    #[test]
    fn handles_chinese_paths_and_titles_without_panicking() {
        let root = unique_temp_dir("scanner-chinese-path")
            .join("\u{5f71}\u{89c6}\u{592a}\u{68d2}\u{4e86}");
        let movie_dir = root.join("\u{7535}\u{5f71}");
        fs::create_dir_all(&movie_dir).expect("create movie dir");
        write_large_video(&movie_dir.join("\u{6d41}\u{6d6a}\u{5730}\u{7403}.mkv"));

        let results = scan_video_files(root.clone()).expect("scan chinese root");

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].file_name, "\u{6d41}\u{6d6a}\u{5730}\u{7403}.mkv");
        assert_eq!(results[0].title, "\u{6d41}\u{6d6a}\u{5730}\u{7403}");
        assert_eq!(results[0].group_title, "\u{6d41}\u{6d6a}\u{5730}\u{7403}");
        assert_eq!(results[0].year, None);

        let temp_root = root.parent().expect("temp root").to_path_buf();
        fs::remove_dir_all(temp_root).expect("cleanup temp dir");
    }

    #[test]
    fn movie_category_folders_do_not_become_movie_titles() {
        let root = PathBuf::from(r"G:\影视什么的最棒了！！！！！");
        let path = root
            .join("\u{7535}\u{5f71}")
            .join("\u{5df2}\u{770b}")
            .join("\u{201c}\u{5fc3}\u{8ff7}\u{5bab}\u{201c}.mp4");
        let title = clean_item_title("\u{201c}\u{5fc3}\u{8ff7}\u{5bab}\u{201c}");
        let group = infer_group_title(&root, &path, &title, MediaKindGuess::Movie, None, None);

        assert_eq!(group, "\u{5fc3}\u{8ff7}\u{5bab}");
    }

    #[test]
    fn bluray_disc_subfolders_use_movie_parent_title() {
        let root = PathBuf::from(r"G:\Media");
        let path = root
            .join("\u{7535}\u{5f71}")
            .join("\u{4e00}\u{5468}\u{60f3}\u{770b}")
            .join("\u{725f}\u{5dba}\u{8857}\u{5c11}\u{5e74}\u{6740}\u{4eba}\u{4e8b}\u{4ef6}")
            .join("BRIGHTER_SUMMER_DAY_A_D2")
            .join("00235.m2ts");
        let title = clean_item_title("00235");
        let group = infer_group_title(&root, &path, &title, MediaKindGuess::Movie, None, None);

        assert_eq!(
            group,
            "\u{725f}\u{5dba}\u{8857}\u{5c11}\u{5e74}\u{6740}\u{4eba}\u{4e8b}\u{4ef6}"
        );
    }

    #[test]
    fn movie_context_ignores_weak_season_and_episode_signals() {
        let root = unique_temp_dir("scanner-movie-context")
            .join("\u{5f71}\u{89c6}\u{4ec0}\u{4e48}\u{7684}\u{6700}\u{68d2}\u{4e86}");
        let movie_dir = root
            .join("\u{7535}\u{5f71}")
            .join("\u{5df2}\u{770b}")
            .join("\u{7b2c}\u{4e00}\u{5b63}");
        fs::create_dir_all(&movie_dir).expect("create movie dir");
        write_large_video(&movie_dir.join(
            "\u{4f60}\u{60f3}\u{6d3b}\u{51fa}\u{600e}\u{6837}\u{7684}\u{4eba}\u{751f} [01].mkv",
        ));
        write_large_video(
            &movie_dir.join(
                "The.Boy.and.the.Heron.2023.4K.HDR.DV.2160p.BDRemux.Ita.Eng.Jap.x265-NAHOM.mkv",
            ),
        );
        write_large_video(&movie_dir.join("\u{7231}\u{795e}.mp4"));
        write_large_video(&movie_dir.join("\u{201c}[\u{7231}\u{795e} Eros.2004]\u{201d}.mkv"));

        let results = scan_video_files(root.clone()).expect("scan movie context");

        assert_eq!(results.len(), 4);
        assert!(results.iter().any(|file| {
            file.group_title
                == "\u{4f60}\u{60f3}\u{6d3b}\u{51fa}\u{600e}\u{6837}\u{7684}\u{4eba}\u{751f}"
                && file.season.is_none()
                && file.episode.is_none()
                && matches!(file.kind_guess, MediaKindGuess::Movie)
        }));
        assert!(results.iter().any(|file| {
            file.group_title == "\u{7231}\u{795e}"
                && file.season.is_none()
                && file.episode.is_none()
                && matches!(file.kind_guess, MediaKindGuess::Movie)
        }));
        assert!(results.iter().any(|file| {
            file.file_name.contains("The.Boy.and.the.Heron")
                && file.season.is_none()
                && file.episode.is_none()
                && matches!(file.kind_guess, MediaKindGuess::Movie)
        }));
        assert!(results.iter().any(|file| {
            file.group_title == "\u{7231}\u{795e} Eros"
                && file.season.is_none()
                && file.episode.is_none()
                && matches!(file.kind_guess, MediaKindGuess::Movie)
        }));

        let temp_root = root.parent().expect("temp root").to_path_buf();
        fs::remove_dir_all(temp_root).expect("cleanup temp dir");
    }

    #[test]
    fn movie_series_numbers_do_not_become_seasons_or_episodes() {
        let root = unique_temp_dir("scanner-movie-series-number")
            .join("\u{5f71}\u{89c6}\u{4ec0}\u{4e48}\u{7684}\u{6700}\u{68d2}\u{4e86}");
        let movie_dir = root.join("\u{7535}\u{5f71}\u{5408}\u{96c6}");
        fs::create_dir_all(&movie_dir).expect("create movie dir");
        write_large_video(&movie_dir.join("\u{6307}\u{73af}\u{738b}1.mkv"));
        write_large_video(&movie_dir.join("\u{6307}\u{73af}\u{738b}2.mkv"));
        write_large_video(&movie_dir.join("\u{6307}\u{73af}\u{738b} \u{7b2c}3\u{90e8}.mkv"));
        write_large_video(&movie_dir.join("The.Lord.of.the.Rings.2001.EXTENDED.PROPER.2160p.BluRay.REMUX.HEVC.DTS-HD.MA.TrueHD.7.1.Atmos-FGT.mkv"));

        let results = scan_video_files(root.clone()).expect("scan movie root");

        assert_eq!(results.len(), 4);
        assert!(results.iter().all(|file| {
            file.season.is_none()
                && file.episode.is_none()
                && matches!(file.kind_guess, MediaKindGuess::Movie)
        }));
        assert!(results
            .iter()
            .any(|file| file.group_title == "\u{6307}\u{73af}\u{738b}1"));
        assert!(results
            .iter()
            .any(|file| file.group_title == "\u{6307}\u{73af}\u{738b}2"));
        assert!(results
            .iter()
            .any(|file| file.group_title == "\u{6307}\u{73af}\u{738b} \u{7b2c}3\u{90e8}"));
        assert!(results.iter().any(|file| {
            file.file_name.contains("The.Lord.of.the.Rings")
                && file.season.is_none()
                && file.episode.is_none()
                && matches!(file.kind_guess, MediaKindGuess::Movie)
        }));

        let temp_root = root.parent().expect("temp root").to_path_buf();
        fs::remove_dir_all(temp_root).expect("cleanup temp dir");
    }

    #[test]
    fn anime_root_groups_bracketed_release_files_by_title() {
        let root = unique_temp_dir("scanner-anime-bracket-title")
            .join("\u{5f71}\u{89c6}\u{4ec0}\u{4e48}\u{7684}\u{6700}\u{68d2}\u{4e86}");
        let anime_dir = root.join("\u{52a8}\u{6f2b}");
        fs::create_dir_all(&anime_dir).expect("create anime dir");
        write_large_video(
            &anime_dir.join("[DBD-Raws][\u{5b64}\u{72ec}\u{6447}\u{6eda}\u{ff01}][02][1080P].mkv"),
        );
        write_large_video(
            &anime_dir.join("[DBD-Raws][\u{5b64}\u{72ec}\u{6447}\u{6eda}\u{ff01}][03][1080P].mkv"),
        );
        write_large_video(
            &anime_dir
                .join("[DBD-Raws][\u{5b64}\u{72ec}\u{6447}\u{6eda}\u{ff01}][11.5][1080P].mkv"),
        );

        let results = scan_video_files(root.clone()).expect("scan anime root");

        assert_eq!(results.len(), 3);
        assert!(results.iter().all(|file| {
            file.group_title == "\u{5b64}\u{72ec}\u{6447}\u{6eda} \u{7b2c}1\u{5b63}"
                && file.season == Some(1)
                && matches!(file.kind_guess, MediaKindGuess::Anime)
        }));
        assert_eq!(results[0].episode, Some(2));
        assert_eq!(results[1].episode, Some(3));
        assert_eq!(results[2].episode, Some(11));
        assert_eq!(results[2].episode_label.as_deref(), Some("11.5"));
        assert_eq!(results[2].episode_sort_key, Some(11500));

        let temp_root = root.parent().expect("temp root").to_path_buf();
        fs::remove_dir_all(temp_root).expect("cleanup temp dir");
    }

    #[test]
    fn parses_space_separated_season_episode_markers() {
        let (season, episode) = parse_episode_marker("S1 01.mkv");
        assert_eq!(season, Some(1));
        assert_eq!(episode, Some(1));

        let (season, episode) = parse_episode_marker("S2 13.mkv");
        assert_eq!(season, Some(2));
        assert_eq!(episode, Some(13));

        let (season, episode) = parse_episode_marker("S1.5 12.5.mkv");
        assert_eq!(season, None);
        assert_eq!(episode, None);
    }

    #[test]
    fn parses_anime_bracket_episode_markers() {
        let (season, episode) = parse_episode_marker(
            "[DBD-Raws][\u{5b64}\u{72ec}\u{6447}\u{6eda}\u{ff01}][02][1080P].mkv",
        );
        assert_eq!(season, None);
        assert_eq!(episode, Some(2));

        let (season, episode) = parse_episode_marker(
            "[DBD-Raws][\u{5b64}\u{72ec}\u{6447}\u{6eda}\u{ff01}][11.5][1080P].mkv",
        );
        assert_eq!(season, None);
        assert_eq!(episode, Some(11));

        let info = parse_episode_marker_info(
            "[DBD-Raws][\u{5b64}\u{72ec}\u{6447}\u{6eda}\u{ff01}][11.5][1080P].mkv",
        );
        assert_eq!(info.episode_sort_key, Some(11500));
        assert_eq!(info.episode_label.as_deref(), Some("11.5"));
    }

    #[test]
    fn real_world_series_paths_group_by_season() {
        let root = PathBuf::from(r"G:\影视什么的最棒了！！！！！");

        let genv = root
            .join("\u{7535}\u{89c6}\u{5267}")
            .join("Gen.V.S02")
            .join("Gen V S02E01 New Year New U 2160p.mkv");
        let (season, episode) = infer_episode_marker(
            "Gen V S02E01 New Year New U 2160p.mkv",
            "\u{7535}\u{89c6}\u{5267}\\Gen.V.S02\\Gen V S02E01 New Year New U 2160p.mkv",
            &genv,
        );
        let group = infer_group_title(
            &root,
            &genv,
            &clean_item_title("Gen V S02E01 New Year New U 2160p"),
            MediaKindGuess::Series,
            season,
            episode,
        );
        assert_eq!(season, Some(2));
        assert_eq!(episode, Some(1));
        assert_eq!(group, "Gen V Season 2");

        let anime = root
            .join("\u{756a}\u{5267}")
            .join("\u{201c}\u{6211}\u{5fc3}\u{91cc}\u{5371}\u{9669}\u{7684}\u{4e1c}\u{897f} S1+S2\u{201d}")
            .join("S2 13.mkv");
        let (season, episode) = infer_episode_marker(
            "S2 13.mkv",
            "\u{756a}\u{5267}\\\u{201c}\u{6211}\u{5fc3}\u{91cc}\u{5371}\u{9669}\u{7684}\u{4e1c}\u{897f} S1+S2\u{201d}\\S2 13.mkv",
            &anime,
        );
        let group = infer_group_title(
            &root,
            &anime,
            &clean_item_title("S2 13"),
            MediaKindGuess::Anime,
            season,
            episode,
        );
        assert_eq!(season, Some(2));
        assert_eq!(episode, Some(13));
        assert_eq!(
            group,
            "\u{6211}\u{5fc3}\u{91cc}\u{5371}\u{9669}\u{7684}\u{4e1c}\u{897f} \u{7b2c}2\u{5b63}"
        );
    }

    #[test]
    fn download_pack_subfolders_do_not_split_series_group() {
        let root = PathBuf::from(r"G:\影视什么的最棒了！！！！！");
        let path = root
            .join("\u{7535}\u{89c6}\u{5267}")
            .join("The.Boys.S05")
            .join("www.UIndex.org    -    The Boys S05E01")
            .join("The Boys S05E01 Fifteen Inches.mkv");
        let (season, episode) = infer_episode_marker(
            "The Boys S05E01 Fifteen Inches.mkv",
            "\u{7535}\u{89c6}\u{5267}\\The.Boys.S05\\www.UIndex.org - The Boys S05E01\\The Boys S05E01 Fifteen Inches.mkv",
            &path,
        );
        let group = infer_group_title(
            &root,
            &path,
            &clean_item_title("The Boys S05E01 Fifteen Inches"),
            MediaKindGuess::Series,
            season,
            episode,
        );

        assert_eq!(group, "The Boys Season 5");
    }

    #[test]
    fn parses_chinese_episode_numbers() {
        assert_eq!(
            parse_chinese_episode("\u{67d0}\u{5267} \u{7b2c}12\u{96c6}.mkv"),
            Some(12)
        );
        assert_eq!(
            parse_chinese_episode("\u{67d0}\u{5267} \u{7b2c}\u{5341}\u{4e8c}\u{96c6}.mkv"),
            Some(12)
        );
        assert_eq!(
            parse_chinese_episode("\u{67d0}\u{5267} \u{7b2c}\u{4e8c}\u{5341}\u{4e00}\u{96c6}.mkv"),
            Some(21)
        );
    }

    #[test]
    fn infers_group_title_from_season_parent() {
        let root = Path::new(r"D:\Media");
        let path = Path::new(r"D:\Media\Shows\Some Show\Season 01\Some.Show.S01E02.mkv");
        let title = clean_item_title("Some.Show.S01E02");

        let group = infer_group_title(root, path, &title, MediaKindGuess::Series, Some(1), Some(2));

        assert_eq!(group, "Some Show Season 1");
    }

    #[test]
    fn infers_series_group_across_quality_subfolders() {
        let root = Path::new(r"D:\Media");
        let first = Path::new(r"D:\Media\Shows\Some Show\Season 01\1080p\Some.Show.S01E01.mkv");
        let second = Path::new(r"D:\Media\Shows\Some Show\Season 01\2160p\Some.Show.S01E02.mkv");
        let first_title = clean_item_title("Some.Show.S01E01");
        let second_title = clean_item_title("Some.Show.S01E02");

        let first_group = infer_group_title(
            root,
            first,
            &first_title,
            MediaKindGuess::Series,
            Some(1),
            Some(1),
        );
        let second_group = infer_group_title(
            root,
            second,
            &second_title,
            MediaKindGuess::Series,
            Some(1),
            Some(2),
        );

        assert_eq!(first_group, "Some Show Season 1");
        assert_eq!(second_group, "Some Show Season 1");
    }

    #[test]
    fn infers_chinese_series_group_from_episode_only_file() {
        let root = Path::new(r"D:\Media");
        let path = PathBuf::from(r"D:\Media")
            .join("Shows")
            .join("\u{5267}\u{540d}")
            .join("\u{7b2c}1\u{5b63}")
            .join("\u{7b2c}02\u{96c6}.mkv");
        let title = clean_item_title("\u{7b2c}02\u{96c6}");

        let group = infer_group_title(
            root,
            &path,
            &title,
            MediaKindGuess::Series,
            Some(1),
            Some(2),
        );

        assert_eq!(group, "\u{5267}\u{540d} \u{7b2c}1\u{5b63}");
    }

    #[test]
    fn infers_named_chinese_season_directory_as_single_season_group() {
        let root = Path::new(r"D:\Media");
        let path = PathBuf::from(r"D:\Media")
            .join("Shows")
            .join("TheBoys\u{7b2c}\u{4e94}\u{5b63}")
            .join("EP01.mkv");
        let (season, episode) = infer_episode_marker(
            "EP01.mkv",
            "Shows\\TheBoys\u{7b2c}\u{4e94}\u{5b63}\\EP01.mkv",
            &path,
        );
        let title = clean_item_title("EP01");
        let group = infer_group_title(root, &path, &title, MediaKindGuess::Series, season, episode);

        assert_eq!(season, Some(5));
        assert_eq!(episode, Some(1));
        assert_eq!(group, "TheBoys Season 5");
    }

    #[test]
    fn infers_anime_first_season_group_from_chinese_directory() {
        let root = Path::new(r"D:\Media");
        let path = PathBuf::from(r"D:\Media")
            .join("\u{52a8}\u{6f2b}")
            .join("\u{5b64}\u{72ec}\u{6447}\u{6eda}\u{7b2c}\u{4e00}\u{5b63}")
            .join("\u{7b2c}02\u{8bdd}.mkv");
        let (season, episode) = infer_episode_marker(
            "\u{7b2c}02\u{8bdd}.mkv",
            "\u{52a8}\u{6f2b}\\\u{5b64}\u{72ec}\u{6447}\u{6eda}\u{7b2c}\u{4e00}\u{5b63}\\\u{7b2c}02\u{8bdd}.mkv",
            &path,
        );
        let title = clean_item_title("\u{7b2c}02\u{8bdd}");
        let group = infer_group_title(root, &path, &title, MediaKindGuess::Anime, season, episode);

        assert_eq!(season, Some(1));
        assert_eq!(episode, Some(2));
        assert_eq!(group, "\u{5b64}\u{72ec}\u{6447}\u{6eda} \u{7b2c}1\u{5b63}");
    }

    #[test]
    fn skips_system_cache_and_sample_directories() {
        let root = unique_temp_dir("scanner-system-dirs");
        let movie_dir = root.join("Movies");
        let windows_dir = root.join("Windows");
        let app_data_dir = root.join("AppData");
        let sample_dir = root.join("Samples");
        fs::create_dir_all(&movie_dir).expect("create movie dir");
        fs::create_dir_all(&windows_dir).expect("create windows dir");
        fs::create_dir_all(&app_data_dir).expect("create appdata dir");
        fs::create_dir_all(&sample_dir).expect("create sample dir");
        write_large_video(&movie_dir.join("Real Movie.mkv"));
        write_large_video(&windows_dir.join("System Clip.mkv"));
        write_large_video(&app_data_dir.join("Cache Clip.mkv"));
        write_large_video(&sample_dir.join("Sample Clip.mkv"));

        let results = scan_video_files(root.clone()).expect("scan root");

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].file_name, "Real Movie.mkv");

        fs::remove_dir_all(&root).expect("cleanup temp dir");
    }

    #[test]
    fn stops_before_unbounded_scan_results() {
        let root = unique_temp_dir("scanner-max-files");
        fs::create_dir_all(&root).expect("create root");
        write_large_video(&root.join("First.mkv"));
        write_large_video(&root.join("Second.mkv"));
        write_large_video(&root.join("Third.mkv"));
        let mut options = ScanOptions::default();
        options.max_files = 2;

        let error =
            scan_video_files_with_options(root.clone(), &options).expect_err("max files error");

        assert!(error.contains("Scanning stopped after 2 media files"));

        fs::remove_dir_all(&root).expect("cleanup temp dir");
    }

    fn write_large_video(path: &Path) {
        fs::write(path, vec![0_u8; 9 * 1024 * 1024]).expect("write video");
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        std::env::temp_dir().join(format!("local-cinema-{label}-{suffix}"))
    }
}
