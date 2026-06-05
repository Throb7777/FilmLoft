use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{hash_map::DefaultHasher, HashMap},
    env, fs,
    hash::{Hash, Hasher},
    io::Write,
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone)]
pub struct MetadataSearchContext {
    pub media_item_id: i64,
    pub media_type: String,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub season: Option<i64>,
    pub file_names: Vec<String>,
    pub folder_names: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct MetadataSearchOptions {
    pub tmdb_api_key: Option<String>,
    pub bangumi_token: Option<String>,
    pub metadata_proxy_url: Option<String>,
    pub language: String,
    pub max_search_queries: usize,
    pub max_detail_candidates: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataCandidateDto {
    pub id: Option<i64>,
    pub media_item_id: i64,
    pub provider: String,
    pub external_id: String,
    pub media_type: String,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub rating: Option<f64>,
    pub countries: Option<String>,
    pub genres: Option<String>,
    pub duration_ms: Option<i64>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub cached_poster_path: Option<String>,
    pub cached_backdrop_path: Option<String>,
    #[serde(default)]
    pub extra_backdrop_urls: Vec<String>,
    pub confidence: f64,
    pub status: String,
    pub failure_reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ArtworkCacheRequest {
    pub url: String,
    pub provider: String,
    pub external_id: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataRuntimeConfigDto {
    pub default_tmdb_available: bool,
    pub default_tmdb_source: String,
    pub metadata_proxy_available: bool,
    pub metadata_proxy_source: String,
    pub bangumi_user_agent: String,
    pub tmdb_attribution: String,
}

const BUILTIN_METADATA_PROXY_URL: Option<&str> = option_env!("LOCAL_CINEMA_METADATA_PROXY_URL");
const REQUEST_CACHE_TTL: Duration = Duration::from_secs(60 * 60 * 24);
const MAX_CACHED_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const TMDB_USER_AGENT: &str = concat!(
    "local-cinema/local-cinema-library/",
    env!("CARGO_PKG_VERSION"),
    " (Windows desktop; TMDB metadata provider)"
);
const BANGUMI_USER_AGENT: &str = concat!(
    "local-cinema/local-cinema-library/",
    env!("CARGO_PKG_VERSION"),
    " (Windows desktop; Bangumi metadata provider)"
);

#[derive(Clone)]
struct CachedHttpResponse {
    body: String,
    cached_at: Instant,
}

static REQUEST_CACHE: OnceLock<Mutex<HashMap<String, CachedHttpResponse>>> = OnceLock::new();
static REQUEST_THROTTLE: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
static DETECTED_PROXY_URL: OnceLock<Option<String>> = OnceLock::new();
static HTTP_CLIENT: OnceLock<Result<reqwest::blocking::Client, String>> = OnceLock::new();

trait MetadataProvider {
    fn search(&self, context: &MetadataSearchContext) -> Result<Vec<Value>, String>;
    fn fetch_detail(&self, raw: &Value, media_type: &str) -> Result<Value, String>;
    fn fetch_artwork(&self, detail: &Value, media_type: &str) -> (Option<String>, Option<String>);
    fn normalize_result(
        &self,
        context: &MetadataSearchContext,
        raw: &Value,
        detail: &Value,
        media_type: &str,
    ) -> MetadataCandidateDto;
}

pub fn runtime_config() -> MetadataRuntimeConfigDto {
    let default_tmdb_source = if env::var("LOCAL_CINEMA_TMDB_API_KEY")
        .ok()
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
    {
        "runtime-env".to_string()
    } else {
        "not-configured".to_string()
    };
    let metadata_proxy_source = if env::var("LOCAL_CINEMA_METADATA_PROXY_URL")
        .ok()
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
    {
        "runtime-env".to_string()
    } else if BUILTIN_METADATA_PROXY_URL
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
    {
        "build-env".to_string()
    } else {
        "not-configured".to_string()
    };

    MetadataRuntimeConfigDto {
        default_tmdb_available: default_tmdb_api_key().is_some(),
        default_tmdb_source,
        metadata_proxy_available: default_metadata_proxy_url().is_some(),
        metadata_proxy_source,
        bangumi_user_agent: BANGUMI_USER_AGENT.to_string(),
        tmdb_attribution: String::new(),
    }
}

#[derive(Clone)]
struct TmdbAccessCandidate {
    source: &'static str,
    api_key: Option<String>,
    proxy_url: Option<String>,
}

fn tmdb_access_candidates(
    options: &MetadataSearchOptions,
) -> (Vec<TmdbAccessCandidate>, Vec<String>) {
    let mut candidates = Vec::new();
    let mut failures = Vec::new();
    let default_key = default_tmdb_api_key();

    if let Some(proxy_url) = metadata_proxy_url(options.metadata_proxy_url.as_deref()) {
        candidates.push(TmdbAccessCandidate {
            source: "proxy",
            api_key: None,
            proxy_url: Some(proxy_url),
        });
    }

    if let Some(user_key) = options
        .tmdb_api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        if looks_like_tmdb_read_access_token(user_key) {
            failures.push(
                "TMDB API Key field contains a Read Access Token; using the built-in API key instead."
                    .to_string(),
            );
        } else {
            candidates.push(TmdbAccessCandidate {
                source: "user",
                api_key: Some(user_key.to_string()),
                proxy_url: None,
            });
        }
    }

    if let Some(default_key) = default_key {
        if !candidates
            .iter()
            .any(|candidate| candidate.api_key.as_deref() == Some(default_key.as_str()))
        {
            candidates.push(TmdbAccessCandidate {
                source: "default",
                api_key: Some(default_key),
                proxy_url: None,
            });
        }
    }

    (candidates, failures)
}

#[cfg(test)]
fn resolve_tmdb_api_key(user_key: Option<&str>) -> Option<String> {
    tmdb_access_candidates(&MetadataSearchOptions {
        tmdb_api_key: user_key.map(ToOwned::to_owned),
        bangumi_token: None,
        metadata_proxy_url: None,
        language: "zh-CN".to_string(),
        max_search_queries: 1,
        max_detail_candidates: 1,
    })
    .0
    .into_iter()
    .find_map(|candidate| candidate.api_key)
}

fn default_tmdb_api_key() -> Option<String> {
    env::var("LOCAL_CINEMA_TMDB_API_KEY")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn default_metadata_proxy_url() -> Option<String> {
    env::var("LOCAL_CINEMA_METADATA_PROXY_URL")
        .ok()
        .or_else(|| BUILTIN_METADATA_PROXY_URL.map(ToOwned::to_owned))
        .and_then(|value| normalize_metadata_proxy_url(&value))
}

fn metadata_proxy_url(value: Option<&str>) -> Option<String> {
    value
        .and_then(normalize_metadata_proxy_url)
        .or_else(default_metadata_proxy_url)
}

fn normalize_metadata_proxy_url(value: &str) -> Option<String> {
    let trimmed = value.trim().trim_end_matches('/');
    if trimmed.starts_with("https://") {
        Some(trimmed.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod metadata_proxy_tests {
    use super::*;

    #[test]
    fn metadata_proxy_url_requires_https_and_trims_trailing_slash() {
        assert_eq!(
            normalize_metadata_proxy_url(" https://proxy.example.com/// "),
            Some("https://proxy.example.com".to_string())
        );
        assert_eq!(
            normalize_metadata_proxy_url("http://proxy.example.com"),
            None
        );
    }

    #[test]
    fn tmdb_proxy_candidate_is_preferred_over_direct_keys() {
        let (candidates, failures) = tmdb_access_candidates(&MetadataSearchOptions {
            tmdb_api_key: Some("manual-key".to_string()),
            bangumi_token: None,
            metadata_proxy_url: Some("https://proxy.example.com".to_string()),
            language: "zh-CN".to_string(),
            max_search_queries: 1,
            max_detail_candidates: 1,
        });
        assert!(failures.is_empty());
        assert_eq!(candidates[0].source, "proxy");
        assert_eq!(
            candidates[0].proxy_url.as_deref(),
            Some("https://proxy.example.com")
        );
    }
}

fn looks_like_tmdb_read_access_token(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.starts_with("eyJ") && trimmed.matches('.').count() >= 2
}

pub fn search_all_candidates(
    context: &MetadataSearchContext,
    options: &MetadataSearchOptions,
) -> Result<Vec<MetadataCandidateDto>, String> {
    let mut candidates = Vec::new();
    let mut failures = Vec::new();
    let mut provider_succeeded = false;

    let (tmdb_candidates, key_failures) = tmdb_access_candidates(options);
    failures.extend(key_failures);

    if !tmdb_candidates.is_empty() {
        let mut tmdb_succeeded = false;
        for candidate in tmdb_candidates {
            let tmdb = TmdbProvider {
                api_key: candidate.api_key.clone(),
                proxy_url: candidate.proxy_url.clone(),
                language: normalized_language(&options.language),
                max_search_queries: options.max_search_queries.max(1),
            };
            match tmdb.search(context) {
                Ok(values) => {
                    tmdb_succeeded = true;
                    provider_succeeded = true;
                    for raw in
                        select_tmdb_detail_candidates(values, options.max_detail_candidates.max(1))
                    {
                        let media_type = raw
                            .get("_local_media_type")
                            .and_then(Value::as_str)
                            .unwrap_or(context.media_type.as_str())
                            .to_string();
                        match tmdb.fetch_detail(&raw, &media_type) {
                            Ok(detail) => candidates.push(tmdb.normalize_result(
                                context,
                                &raw,
                                &detail,
                                &media_type,
                            )),
                            Err(error) => {
                                failures.push(format!("TMDB detail request failed: {error}"))
                            }
                        }
                    }
                    break;
                }
                Err(error) => {
                    failures.push(format!("TMDB {} request failed: {error}", candidate.source));
                    if candidate.source != "proxy" && !is_authentication_error(&error) {
                        break;
                    }
                }
            }
        }
        if !tmdb_succeeded && matches!(context.media_type.as_str(), "movie" | "series" | "unknown")
        {
            failures.push("TMDB metadata search was unavailable.".to_string());
        }
    } else if matches!(context.media_type.as_str(), "movie" | "series" | "unknown") {
        failures.push(
            "Default TMDB API Key is unavailable; configure a custom TMDB API Key in settings."
                .to_string(),
        );
    }

    if matches!(context.media_type.as_str(), "anime" | "unknown") {
        let mut bangumi_providers = Vec::new();
        if let Some(proxy_url) = metadata_proxy_url(options.metadata_proxy_url.as_deref()) {
            bangumi_providers.push((
                "proxy",
                BangumiProvider {
                    token: None,
                    proxy_url: Some(proxy_url),
                },
            ));
        }
        bangumi_providers.push((
            "direct",
            BangumiProvider {
                token: options
                    .bangumi_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned),
                proxy_url: None,
            },
        ));
        for (source, bangumi) in bangumi_providers {
            match bangumi.search(context) {
                Ok(values) => {
                    provider_succeeded = true;
                    for raw in values.into_iter().take(6) {
                        match bangumi.fetch_detail(&raw, "anime") {
                            Ok(detail) => candidates
                                .push(bangumi.normalize_result(context, &raw, &detail, "anime")),
                            Err(error) => {
                                failures.push(format!("Bangumi {source} request failed: {error}"))
                            }
                        }
                    }
                    break;
                }
                Err(error) => failures.push(format!("Bangumi {source} request failed: {error}")),
            }
        }
    }

    dedupe_and_sort_candidates(context, &mut candidates);

    if candidates.is_empty() && !failures.is_empty() && !provider_succeeded {
        return Err(failures.join("; "));
    }

    Ok(candidates)
}

fn select_tmdb_detail_candidates(values: Vec<Value>, limit: usize) -> Vec<Value> {
    let limit = limit.max(1);
    if values.len() <= limit {
        return values;
    }

    let mut selected_indices = Vec::new();
    let mut seen_queries = std::collections::HashSet::new();
    for (index, value) in values.iter().enumerate() {
        let query = value
            .get("_local_query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if seen_queries.insert(query) {
            selected_indices.push(index);
            if selected_indices.len() >= limit {
                break;
            }
        }
    }
    for index in 0..values.len() {
        if selected_indices.len() >= limit {
            break;
        }
        if !selected_indices.contains(&index) {
            selected_indices.push(index);
        }
    }

    values
        .into_iter()
        .enumerate()
        .filter_map(|(index, value)| {
            if selected_indices.contains(&index) {
                Some(value)
            } else {
                None
            }
        })
        .collect()
}

pub fn search_tmdb_backdrop_urls(
    context: &MetadataSearchContext,
    options: &MetadataSearchOptions,
    title: &str,
    original_title: Option<&str>,
    year: Option<i64>,
    limit: usize,
) -> Result<Vec<String>, String> {
    let (tmdb_candidates, key_failures) = tmdb_access_candidates(options);
    if tmdb_candidates.is_empty() {
        return if key_failures.is_empty() {
            Ok(Vec::new())
        } else {
            Err(key_failures.join("; "))
        };
    }

    let mut supplement_context = context.clone();
    supplement_context.title = title.trim().to_string();
    supplement_context.original_title = original_title
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    supplement_context.year = year.or(context.year);

    let mut failures = Vec::new();
    for candidate in tmdb_candidates {
        let tmdb = TmdbProvider {
            api_key: candidate.api_key.clone(),
            proxy_url: candidate.proxy_url.clone(),
            language: normalized_language(&options.language),
            max_search_queries: options.max_search_queries.max(1),
        };
        let values = match tmdb.search(&supplement_context) {
            Ok(values) => values,
            Err(error) => {
                failures.push(format!("TMDB {} request failed: {error}", candidate.source));
                if candidate.source != "proxy" && !is_authentication_error(&error) {
                    break;
                }
                continue;
            }
        };

        let mut urls = Vec::new();
        for raw in values
            .into_iter()
            .take(options.max_detail_candidates.max(1))
        {
            let media_type = raw
                .get("_local_media_type")
                .and_then(Value::as_str)
                .unwrap_or(supplement_context.media_type.as_str())
                .to_string();
            let detail = match tmdb.fetch_detail(&raw, &media_type) {
                Ok(detail) => detail,
                Err(error) => {
                    failures.push(format!("TMDB backdrop detail request failed: {error}"));
                    continue;
                }
            };
            let candidate = tmdb.normalize_result(&supplement_context, &raw, &detail, &media_type);
            if let Some(url) = candidate.backdrop_url {
                push_unique_url(&mut urls, url);
            }
            for url in candidate.extra_backdrop_urls {
                push_unique_url(&mut urls, url);
                if urls.len() >= limit {
                    break;
                }
            }
            if urls.len() >= limit {
                break;
            }
        }
        return Ok(urls);
    }

    if failures.is_empty() {
        Ok(Vec::new())
    } else {
        Err(failures.join("; "))
    }
}

pub fn search_tmdb_season_poster_url(
    options: &MetadataSearchOptions,
    tv_external_id: &str,
    season: i64,
) -> Result<Option<String>, String> {
    if season <= 0 {
        return Ok(None);
    }
    let (tmdb_candidates, key_failures) = tmdb_access_candidates(options);
    if tmdb_candidates.is_empty() {
        return if key_failures.is_empty() {
            Ok(None)
        } else {
            Err(key_failures.join("; "))
        };
    }
    for candidate in tmdb_candidates {
        let provider = TmdbProvider {
            api_key: candidate.api_key.clone(),
            proxy_url: candidate.proxy_url.clone(),
            language: normalized_language(&options.language),
            max_search_queries: 1,
        };
        let url = provider.season_url(tv_external_id, season);
        let detail = match http_request_json("GET", &url, None, None, TMDB_USER_AGENT) {
            Ok(detail) => detail,
            Err(error) => {
                if candidate.source == "proxy" || is_authentication_error(&error) {
                    continue;
                }
                return Err(format!(
                    "TMDB {} season request failed: {error}",
                    candidate.source
                ));
            }
        };
        if let Some(path) = detail.get("poster_path").and_then(Value::as_str) {
            return Ok(Some(format!("https://image.tmdb.org/t/p/w500{path}")));
        }
        let poster = detail
            .get("images")
            .and_then(|images| images.get("posters"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|image| image.get("file_path").and_then(Value::as_str))
            .next()
            .map(|path| format!("https://image.tmdb.org/t/p/w500{path}"));
        return Ok(poster);
    }
    Ok(None)
}

fn push_unique_url(urls: &mut Vec<String>, url: String) {
    if !url.trim().is_empty() && !urls.iter().any(|existing| existing == &url) {
        urls.push(url);
    }
}

fn is_authentication_error(error: &str) -> bool {
    let lower = error.to_lowercase();
    lower.contains("authentication")
        || lower.contains("unauthorized")
        || lower.contains("401")
        || lower.contains("403")
}

pub fn cache_remote_artwork(
    cache_dir: &Path,
    request: &ArtworkCacheRequest,
) -> Result<String, String> {
    let extension = request
        .url
        .split('?')
        .next()
        .and_then(|value| value.rsplit('.').next())
        .filter(|value| value.len() <= 5 && value.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("jpg");
    let file_name = format!(
        "{}-{}-{}-{}.{}",
        safe_file_part(&request.provider),
        safe_file_part(&request.kind),
        safe_file_part(&request.external_id),
        short_hash(&request.url),
        extension
    );
    fs::create_dir_all(cache_dir)
        .map_err(|error| format!("Create artwork cache directory failed: {error}"))?;
    let output_path = cache_dir.join(file_name);
    if output_path.exists() {
        return Ok(output_path.to_string_lossy().to_string());
    }

    let client = http_client()?;
    let response = client
        .get(&request.url)
        .header(
            reqwest::header::USER_AGENT,
            "LocalCinemaLibrary/0.1 metadata cache",
        )
        .send()
        .map_err(classify_http_transport_error)?;
    let status = response.status();
    if !status.is_success() {
        return Err(classify_http_status(status.as_u16()));
    }
    let bytes = response.bytes().map_err(|error| {
        format!("metadata_network_failed: Read artwork response failed: {error}")
    })?;
    let mut file = fs::File::create(&output_path)
        .map_err(|error| format!("Create artwork file failed: {error}"))?;
    file.write_all(&bytes)
        .map_err(|error| format!("Write artwork file failed: {error}"))?;
    Ok(output_path.to_string_lossy().to_string())
}

struct TmdbProvider {
    api_key: Option<String>,
    proxy_url: Option<String>,
    language: String,
    max_search_queries: usize,
}

impl TmdbProvider {
    fn search_url(&self, endpoint: &str, title: &str, year: Option<i64>) -> String {
        let mut url = if let Some(proxy_url) = self.proxy_url.as_deref() {
            format!(
                "{proxy_url}/tmdb/search/{endpoint}?language={}&query={}&include_adult=false&page=1",
                encode_component(&self.language),
                encode_component(title)
            )
        } else {
            format!(
                "https://api.themoviedb.org/3/search/{endpoint}?api_key={}&language={}&query={}&include_adult=false&page=1",
                encode_component(self.api_key.as_deref().unwrap_or_default()),
                encode_component(&self.language),
                encode_component(title)
            )
        };
        if let Some(year) = year {
            if endpoint == "movie" {
                url.push_str("&year=");
            } else {
                url.push_str("&first_air_date_year=");
            }
            url.push_str(&year.to_string());
        }
        url
    }

    fn detail_url(&self, media_type: &str, id: &str) -> String {
        let endpoint = if media_type == "series" {
            "tv"
        } else {
            "movie"
        };
        if let Some(proxy_url) = self.proxy_url.as_deref() {
            format!(
                "{proxy_url}/tmdb/{endpoint}/{id}?language={}&append_to_response=images&include_image_language=zh,null,en",
                encode_component(&self.language)
            )
        } else {
            format!(
                "https://api.themoviedb.org/3/{endpoint}/{id}?api_key={}&language={}&append_to_response=images&include_image_language=zh,null,en",
                encode_component(self.api_key.as_deref().unwrap_or_default()),
                encode_component(&self.language)
            )
        }
    }

    fn season_url(&self, tv_external_id: &str, season: i64) -> String {
        if let Some(proxy_url) = self.proxy_url.as_deref() {
            format!(
                "{proxy_url}/tmdb/tv/{}/season/{}?language={}&append_to_response=images&include_image_language=zh,null,en",
                encode_component(tv_external_id),
                season,
                encode_component(&self.language)
            )
        } else {
            format!(
                "https://api.themoviedb.org/3/tv/{}/season/{}?api_key={}&language={}&append_to_response=images&include_image_language=zh,null,en",
                encode_component(tv_external_id),
                season,
                encode_component(self.api_key.as_deref().unwrap_or_default()),
                encode_component(&self.language)
            )
        }
    }
}

fn tmdb_backdrop_gallery(detail: &Value) -> Vec<String> {
    detail
        .get("images")
        .and_then(|images| images.get("backdrops"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|image| image.get("file_path").and_then(Value::as_str))
        .take(10)
        .map(|path| format!("https://image.tmdb.org/t/p/w1280{path}"))
        .collect()
}

fn tmdb_search_year(endpoint: &str, context: &MetadataSearchContext) -> Option<i64> {
    if endpoint != "movie" && context.season.unwrap_or_default() > 1 {
        None
    } else {
        context.year
    }
}

fn tmdb_search_year_for_query(
    endpoint: &str,
    context: &MetadataSearchContext,
    query: &str,
) -> Option<i64> {
    let year = tmdb_search_year(endpoint, context)?;
    let normalized_query = normalize_title(query);
    let matches_current_title = std::iter::once(Some(context.title.as_str()))
        .chain(std::iter::once(context.original_title.as_deref()))
        .flatten()
        .any(|value| normalize_title(value) == normalized_query);
    if endpoint == "movie" && !matches_current_title {
        None
    } else {
        Some(year)
    }
}

fn tmdb_raw_candidate_year(raw: &Value) -> Option<i64> {
    year_from_date(string_field(raw, &["release_date", "first_air_date"]).as_deref())
}

fn tmdb_raw_candidate_score(context: &MetadataSearchContext, raw: &Value) -> f64 {
    let media_type = raw
        .get("_local_media_type")
        .and_then(Value::as_str)
        .unwrap_or(context.media_type.as_str());
    let title = string_field(raw, &["title", "name"]).unwrap_or_else(|| search_title(context));
    let original_title = string_field(raw, &["original_title", "original_name"]);
    score_candidate(
        context,
        &title,
        original_title.as_deref(),
        tmdb_raw_candidate_year(raw),
        media_type,
        "tmdb",
    )
}

impl MetadataProvider for TmdbProvider {
    fn search(&self, context: &MetadataSearchContext) -> Result<Vec<Value>, String> {
        let mut all = Vec::new();
        let endpoints = match context.media_type.as_str() {
            "movie" => vec![("movie", "movie")],
            "series" => vec![("tv", "series")],
            "anime" => vec![("tv", "anime")],
            _ => vec![("movie", "movie"), ("tv", "series")],
        };

        for (endpoint, media_type) in endpoints {
            let mut query_failures = Vec::new();
            let mut query_succeeded = false;
            for query in search_queries(context)
                .into_iter()
                .take(self.max_search_queries)
            {
                let response = match http_request_json(
                    "GET",
                    &self.search_url(
                        endpoint,
                        &query,
                        tmdb_search_year_for_query(endpoint, context, &query),
                    ),
                    None,
                    None,
                    TMDB_USER_AGENT,
                ) {
                    Ok(response) => {
                        query_succeeded = true;
                        response
                    }
                    Err(error) => {
                        query_failures.push(error);
                        continue;
                    }
                };
                let mut results = response
                    .get("results")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for value in &mut results {
                    if let Some(object) = value.as_object_mut() {
                        object.insert(
                            "_local_media_type".to_string(),
                            Value::String(media_type.to_string()),
                        );
                        object.insert("_local_query".to_string(), Value::String(query.clone()));
                    }
                }
                all.extend(results.into_iter().take(8));
                if all.len() >= 24 {
                    break;
                }
            }
            if !query_succeeded && !query_failures.is_empty() && all.is_empty() {
                return Err(query_failures.join("; "));
            }
        }

        let mut seen = std::collections::HashSet::new();
        all.retain(|value| {
            let id = value
                .get("id")
                .and_then(value_to_string)
                .unwrap_or_default();
            let media_type = value
                .get("_local_media_type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            !id.is_empty() && seen.insert((media_type, id))
        });
        all.sort_by(|a, b| {
            tmdb_raw_candidate_score(context, b)
                .partial_cmp(&tmdb_raw_candidate_score(context, a))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(
                    tmdb_raw_candidate_year(a)
                        .unwrap_or(i64::MAX)
                        .cmp(&tmdb_raw_candidate_year(b).unwrap_or(i64::MAX)),
                )
        });
        Ok(all)
    }

    fn fetch_detail(&self, raw: &Value, media_type: &str) -> Result<Value, String> {
        let id = raw
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| "缂傚搫鐨?TMDB ID".to_string())?;
        http_request_json(
            "GET",
            &self.detail_url(media_type, &id.to_string()),
            None,
            None,
            TMDB_USER_AGENT,
        )
    }

    fn fetch_artwork(&self, detail: &Value, _media_type: &str) -> (Option<String>, Option<String>) {
        let poster = detail
            .get("poster_path")
            .and_then(Value::as_str)
            .map(|path| format!("https://image.tmdb.org/t/p/w500{path}"));
        let backdrop = detail
            .get("backdrop_path")
            .and_then(Value::as_str)
            .map(|path| format!("https://image.tmdb.org/t/p/w1280{path}"));
        (poster, backdrop)
    }

    fn normalize_result(
        &self,
        context: &MetadataSearchContext,
        raw: &Value,
        detail: &Value,
        media_type: &str,
    ) -> MetadataCandidateDto {
        let title = string_field(detail, &["title", "name"])
            .or_else(|| string_field(raw, &["title", "name"]))
            .unwrap_or_else(|| search_title(context));
        let original_title = string_field(detail, &["original_title", "original_name"]);
        let year = year_from_date(
            string_field(detail, &["release_date", "first_air_date"])
                .or_else(|| string_field(raw, &["release_date", "first_air_date"]))
                .as_deref(),
        );
        let genres = array_names(detail.get("genres"), "name");
        let countries = array_names(detail.get("production_countries"), "name")
            .or_else(|| array_strings(detail.get("origin_country")));
        let rating = detail.get("vote_average").and_then(Value::as_f64);
        let overview = string_field(detail, &["overview"]);
        let duration_ms = tmdb_duration_ms(detail, media_type);
        let (poster_url, backdrop_url) = self.fetch_artwork(detail, media_type);
        let mut extra_backdrop_urls = tmdb_backdrop_gallery(detail);
        if let Some(primary_backdrop) = backdrop_url.as_deref() {
            extra_backdrop_urls.retain(|url| url != primary_backdrop);
        }
        let confidence = adjust_tmdb_confidence(
            detail,
            media_type,
            poster_url.is_some(),
            duration_ms,
            score_candidate(
                context,
                &title,
                original_title.as_deref(),
                year,
                media_type,
                "tmdb",
            ),
            context,
        );

        MetadataCandidateDto {
            id: None,
            media_item_id: context.media_item_id,
            provider: "tmdb".to_string(),
            external_id: detail
                .get("id")
                .or_else(|| raw.get("id"))
                .and_then(value_to_string)
                .unwrap_or_default(),
            media_type: media_type.to_string(),
            title,
            original_title,
            year,
            overview,
            rating,
            countries,
            genres,
            duration_ms,
            poster_url,
            backdrop_url,
            cached_poster_path: None,
            cached_backdrop_path: None,
            extra_backdrop_urls,
            confidence,
            status: "candidate".to_string(),
            failure_reason: None,
        }
    }
}

struct BangumiProvider {
    token: Option<String>,
    proxy_url: Option<String>,
}

impl MetadataProvider for BangumiProvider {
    fn search(&self, context: &MetadataSearchContext) -> Result<Vec<Value>, String> {
        let body = serde_json::json!({
            "keyword": search_title(context),
            "sort": "match",
            "filter": { "type": [2] }
        })
        .to_string();
        let url = self
            .proxy_url
            .as_deref()
            .map(|proxy_url| format!("{proxy_url}/bangumi/search/subjects"))
            .unwrap_or_else(|| "https://api.bgm.tv/v0/search/subjects".to_string());
        let response = http_request_json(
            "POST",
            &url,
            Some(&body),
            if self.proxy_url.is_some() {
                None
            } else {
                self.token.as_deref()
            },
            BANGUMI_USER_AGENT,
        )?;
        Ok(response
            .get("data")
            .or_else(|| response.get("results"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    fn fetch_detail(&self, raw: &Value, _media_type: &str) -> Result<Value, String> {
        let id = raw
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| "缂傚搫鐨?Bangumi ID".to_string())?;
        let url = self
            .proxy_url
            .as_deref()
            .map(|proxy_url| format!("{proxy_url}/bangumi/subjects/{id}"))
            .unwrap_or_else(|| format!("https://api.bgm.tv/v0/subjects/{id}"));
        http_request_json(
            "GET",
            &url,
            None,
            if self.proxy_url.is_some() {
                None
            } else {
                self.token.as_deref()
            },
            BANGUMI_USER_AGENT,
        )
    }

    fn fetch_artwork(&self, detail: &Value, _media_type: &str) -> (Option<String>, Option<String>) {
        let poster = detail
            .get("images")
            .and_then(|images| string_field(images, &["large", "common", "medium", "grid"]));
        (poster, None)
    }

    fn normalize_result(
        &self,
        context: &MetadataSearchContext,
        raw: &Value,
        detail: &Value,
        media_type: &str,
    ) -> MetadataCandidateDto {
        let title = string_field(detail, &["name_cn", "name"])
            .or_else(|| string_field(raw, &["name_cn", "name"]))
            .unwrap_or_else(|| search_title(context));
        let original_title = string_field(detail, &["name"])
            .filter(|value| value != &title)
            .or_else(|| string_field(raw, &["name"]).filter(|value| value != &title));
        let year = year_from_date(
            string_field(detail, &["date", "air_date"])
                .or_else(|| string_field(raw, &["date", "air_date"]))
                .as_deref(),
        );
        let rating = detail
            .get("rating")
            .and_then(|rating| rating.get("score"))
            .and_then(Value::as_f64)
            .or_else(|| raw.get("score").and_then(Value::as_f64));
        let overview =
            string_field(detail, &["summary"]).or_else(|| string_field(raw, &["summary"]));
        let genres = bangumi_tags(detail).or_else(|| bangumi_tags(raw));
        let duration_ms = bangumi_duration_ms(detail).or_else(|| bangumi_duration_ms(raw));
        let (poster_url, backdrop_url) = self.fetch_artwork(detail, media_type);
        let confidence = score_candidate(
            context,
            &title,
            original_title.as_deref(),
            year,
            media_type,
            "bangumi",
        );

        MetadataCandidateDto {
            id: None,
            media_item_id: context.media_item_id,
            provider: "bangumi".to_string(),
            external_id: detail
                .get("id")
                .or_else(|| raw.get("id"))
                .and_then(value_to_string)
                .unwrap_or_default(),
            media_type: media_type.to_string(),
            title,
            original_title,
            year,
            overview,
            rating,
            countries: Some("日本".to_string()),
            genres,
            duration_ms,
            poster_url,
            backdrop_url,
            cached_poster_path: None,
            cached_backdrop_path: None,
            extra_backdrop_urls: Vec::new(),
            confidence,
            status: "candidate".to_string(),
            failure_reason: None,
        }
    }
}

fn http_request_json(
    method: &str,
    url: &str,
    body: Option<&str>,
    bearer_token: Option<&str>,
    user_agent: &str,
) -> Result<Value, String> {
    let cache_key = request_cache_key(method, url, body, bearer_token);
    if let Some(value) = cached_http_json(&cache_key) {
        return Ok(value);
    }

    throttle_request(url);

    let client = http_client()?;
    let mut request = match method {
        "POST" => client.post(url),
        _ => client.get(url),
    }
    .header(reqwest::header::USER_AGENT, user_agent);
    if let Some(token) = bearer_token
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string());
    }

    let response = request.send().map_err(classify_http_transport_error)?;
    let status = response.status();
    let response_body = response
        .text()
        .map_err(|error| {
            format!("metadata_network_failed: Read metadata response failed: {error}")
        })?
        .trim()
        .to_string();
    if !status.is_success() {
        return Err(classify_http_status_with_body(
            status.as_u16(),
            &response_body,
        ));
    }
    let parsed = serde_json::from_str(&response_body).map_err(|error| {
        format!("metadata_parse_failed: Parse metadata response failed: {error}")
    })?;
    store_http_json(cache_key, response_body);
    Ok(parsed)
}

fn http_client() -> Result<reqwest::blocking::Client, String> {
    HTTP_CLIENT
        .get_or_init(|| {
            let mut builder = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(15))
                .connect_timeout(Duration::from_secs(7));
            if let Some(proxy_url) = detected_proxy_url() {
                let proxy = reqwest::Proxy::all(&proxy_url).map_err(|error| {
                    format!("metadata_network_failed: Configure proxy failed: {error}")
                })?;
                builder = builder.proxy(proxy);
            }
            builder.build().map_err(|error| {
                format!("metadata_network_failed: Create HTTP client failed: {error}")
            })
        })
        .as_ref()
        .map(Clone::clone)
        .map_err(Clone::clone)
}

fn detected_proxy_url() -> Option<String> {
    DETECTED_PROXY_URL
        .get_or_init(|| {
            for name in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
                if let Ok(value) = env::var(name) {
                    let trimmed = value.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
            for port in [7890_u16, 7897, 10809, 1080, 8080] {
                let address = SocketAddr::from(([127, 0, 0, 1], port));
                if TcpStream::connect_timeout(&address, Duration::from_millis(180)).is_ok() {
                    return Some(format!("http://127.0.0.1:{port}"));
                }
            }
            None
        })
        .clone()
}

fn request_cache_key(
    method: &str,
    url: &str,
    body: Option<&str>,
    bearer_token: Option<&str>,
) -> String {
    let token_fingerprint = bearer_token
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(short_hash)
        .unwrap_or_else(|| "public".to_string());
    format!(
        "{}:{}:{}:{}",
        method,
        url,
        body.map(short_hash).unwrap_or_else(|| "empty".to_string()),
        token_fingerprint
    )
}

fn cached_http_json(cache_key: &str) -> Option<Value> {
    let mut cache = REQUEST_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()?;
    let cached = cache.get(cache_key)?;
    if cached.cached_at.elapsed() > REQUEST_CACHE_TTL {
        cache.remove(cache_key);
        return None;
    }
    serde_json::from_str(&cached.body).ok()
}

fn store_http_json(cache_key: String, body: String) {
    if body.len() > MAX_CACHED_RESPONSE_BYTES {
        return;
    }
    if let Ok(mut cache) = REQUEST_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        cache.insert(
            cache_key,
            CachedHttpResponse {
                body,
                cached_at: Instant::now(),
            },
        );
    }
}

fn throttle_request(url: &str) {
    let interval = min_request_interval(url);
    if interval.is_zero() {
        return;
    }
    let bucket = throttle_bucket(url).to_string();
    let wait = {
        let mut throttle = match REQUEST_THROTTLE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
        {
            Ok(throttle) => throttle,
            Err(_) => return,
        };
        let now = Instant::now();
        let next_allowed = throttle.get(&bucket).copied().unwrap_or(now);
        let wait = next_allowed.saturating_duration_since(now);
        throttle.insert(bucket, now + wait + interval);
        wait
    };
    if !wait.is_zero() {
        thread::sleep(wait);
    }
}

fn min_request_interval(url: &str) -> Duration {
    if url.contains("api.bgm.tv") {
        Duration::from_millis(1100)
    } else if url.contains("api.themoviedb.org") {
        Duration::from_millis(260)
    } else {
        Duration::from_millis(0)
    }
}

fn throttle_bucket(url: &str) -> &'static str {
    if url.contains("api.bgm.tv") {
        "bangumi"
    } else if url.contains("api.themoviedb.org") {
        "tmdb"
    } else {
        "other"
    }
}
pub fn score_candidate(
    context: &MetadataSearchContext,
    title: &str,
    original_title: Option<&str>,
    year: Option<i64>,
    media_type: &str,
    provider: &str,
) -> f64 {
    let title_score = candidate_title_score(context, title, original_title);
    let context_score = context
        .folder_names
        .iter()
        .chain(context.file_names.iter())
        .map(|value| string_similarity(value, title))
        .fold(0.0_f64, f64::max);
    let year_score = match (context.year, year) {
        (Some(left), Some(right)) if left == right => 1.0,
        (Some(left), Some(right)) if (left - right).abs() == 1 => 0.72,
        (Some(_), Some(_)) => 0.25,
        _ => 0.55,
    };
    let type_score = if context.media_type == "unknown" || context.media_type == media_type {
        1.0
    } else if context.media_type == "series" && media_type == "anime" {
        0.84
    } else {
        0.45
    };
    let provider_bonus = if context.media_type == "anime" && provider == "bangumi" {
        0.06
    } else if context.media_type == "movie" && provider == "tmdb" {
        0.04
    } else {
        0.0
    };

    let part_adjustment =
        movie_part_alignment_adjustment(context, title, original_title, media_type);
    let season_adjustment =
        series_season_alignment_adjustment(context, title, original_title, media_type, provider);
    let series_title_adjustment =
        series_title_core_alignment_adjustment(context, title, original_title, media_type);
    let original_title_adjustment = original_title_alignment_adjustment(context, original_title);

    ((title_score * 0.52
        + context_score * 0.12
        + year_score * 0.18
        + type_score * 0.18
        + provider_bonus
        + part_adjustment
        + season_adjustment
        + series_title_adjustment
        + original_title_adjustment)
        * 100.0)
        .clamp(0.0, 100.0)
        .round()
        / 100.0
}

pub fn candidate_local_hint_score(
    context: &MetadataSearchContext,
    title: &str,
    original_title: Option<&str>,
    countries: Option<&str>,
) -> f64 {
    let mut score = 0.0_f64;
    let mut remote_titles = vec![title.to_string()];
    if let Some(original_title) = original_title {
        remote_titles.push(original_title.to_string());
    }
    let remote_titles = remote_titles
        .into_iter()
        .map(|value| normalize_title(&value))
        .filter(|value| value.len() >= 2)
        .fold(Vec::new(), |mut values, value| {
            if !values.contains(&value) {
                values.push(value);
            }
            values
        });

    let mut seen_local_hints = std::collections::HashSet::new();
    for local in local_hint_values(context) {
        let normalized_local = normalize_title(&local);
        if normalized_local.len() < 2 {
            continue;
        }
        if !seen_local_hints.insert(normalized_local.clone()) {
            continue;
        }
        let contains_cjk = local.chars().any(is_cjk);
        for remote in &remote_titles {
            if normalized_local == *remote {
                score += if contains_cjk { 0.45 } else { 0.30 };
            } else if contains_cjk && string_similarity(&normalized_local, remote) >= 0.94 {
                score += 0.24;
            }
        }
    }

    if has_unmatched_cjk_folder_leaf_for_titles(context, &remote_titles) {
        score -= 0.30;
    }

    if let Some(original_title) = original_title {
        let remote_original = normalize_title(original_title);
        if remote_original.len() >= 3 {
            let mut original_probes = context
                .file_names
                .iter()
                .map(|file_name| {
                    file_name
                        .rsplit_once('.')
                        .map(|(left, _)| left)
                        .unwrap_or(file_name)
                        .to_string()
                })
                .collect::<Vec<_>>();
            for folder in &context.folder_names {
                let normalized = folder.replace('/', "\\");
                original_probes.extend(
                    normalized
                        .split('\\')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(ToOwned::to_owned),
                );
            }
            let exact_original = original_probes
                .iter()
                .any(|value| normalize_title(value) == remote_original);
            if exact_original {
                score += 0.35;
            }
        }
    }

    if let Some(countries) = countries {
        for hint in context_country_hints(context) {
            if country_list_matches_hint(countries, hint) {
                score += 0.28;
                break;
            }
        }
    }

    score.clamp(0.0, 1.0)
}

fn has_unmatched_cjk_folder_leaf_for_titles(
    context: &MetadataSearchContext,
    remote_titles: &[String],
) -> bool {
    context.folder_names.iter().any(|folder_name| {
        folder_name
            .replace('/', "\\")
            .split('\\')
            .rev()
            .take(1)
            .map(str::trim)
            .filter(|component| component.chars().any(is_cjk))
            .any(|component| {
                let normalized = normalize_title(component);
                normalized.len() >= 2
                    && !remote_titles
                        .iter()
                        .any(|remote| string_similarity(&normalized, remote) >= 0.72)
            })
    })
}

pub fn accepted_match_needs_local_hint_repair(
    context: &MetadataSearchContext,
    accepted: &MetadataCandidateDto,
    candidates: &[MetadataCandidateDto],
) -> bool {
    let accepted_hint = candidate_local_hint_score(
        context,
        &accepted.title,
        accepted.original_title.as_deref(),
        accepted.countries.as_deref(),
    );
    let accepted_confidence = accepted.confidence;
    let better_local_candidate = candidates.iter().any(|candidate| {
        candidate.id != accepted.id
            && candidate.confidence >= accepted_confidence - 0.03
            && candidate_local_hint_score(
                context,
                &candidate.title,
                candidate.original_title.as_deref(),
                candidate.countries.as_deref(),
            ) > accepted_hint + 0.08
    });
    better_local_candidate
        || (has_unmatched_cjk_folder_leaf(context, accepted) && accepted_hint < 0.98)
        || has_unmatched_country_hint(context, accepted.countries.as_deref())
}

fn candidate_title_score(
    context: &MetadataSearchContext,
    title: &str,
    original_title: Option<&str>,
) -> f64 {
    let mut local_titles = search_queries(context);
    push_query_variant(&mut local_titles, search_title(context));
    let mut remote_titles = vec![title.to_string()];
    if let Some(original_title) = original_title {
        remote_titles.push(original_title.to_string());
    }
    local_titles
        .iter()
        .flat_map(|local| {
            remote_titles
                .iter()
                .map(move |remote| string_similarity(local, remote))
        })
        .fold(0.0_f64, f64::max)
}

fn local_hint_values(context: &MetadataSearchContext) -> Vec<String> {
    let mut values = Vec::new();
    values.push(context.title.clone());
    if let Some(original_title) = context.original_title.as_ref() {
        values.push(original_title.clone());
    }
    values.extend(context.file_names.iter().map(|file_name| {
        file_name
            .rsplit_once('.')
            .map(|(left, _)| left)
            .unwrap_or(file_name)
            .to_string()
    }));
    for folder_name in &context.folder_names {
        for component in folder_name.replace('/', "\\").split('\\') {
            let component = component.trim();
            if !component.is_empty() {
                values.push(component.to_string());
            }
        }
    }
    values
}

fn has_unmatched_cjk_folder_leaf(
    context: &MetadataSearchContext,
    accepted: &MetadataCandidateDto,
) -> bool {
    let remote_titles = std::iter::once(Some(accepted.title.as_str()))
        .chain(std::iter::once(accepted.original_title.as_deref()))
        .flatten()
        .map(normalize_title)
        .filter(|value| value.len() >= 2)
        .collect::<Vec<_>>();
    context.folder_names.iter().any(|folder_name| {
        folder_name
            .replace('/', "\\")
            .split('\\')
            .rev()
            .take(1)
            .map(str::trim)
            .filter(|component| component.chars().any(is_cjk))
            .any(|component| {
                let normalized = normalize_title(component);
                normalized.len() >= 2
                    && !remote_titles
                        .iter()
                        .any(|remote| string_similarity(&normalized, remote) >= 0.72)
            })
    })
}

fn has_unmatched_country_hint(context: &MetadataSearchContext, countries: Option<&str>) -> bool {
    let hints = context_country_hints(context);
    if hints.is_empty() {
        return false;
    }
    let Some(countries) = countries else {
        return false;
    };
    !hints
        .into_iter()
        .any(|hint| country_list_matches_hint(countries, hint))
}

fn context_country_hints(context: &MetadataSearchContext) -> Vec<&'static str> {
    let mut hints = Vec::new();
    for value in context.folder_names.iter().chain(context.file_names.iter()) {
        let lower = value.to_lowercase();
        let checks: [(&str, &[&str]); 3] = [
            (
                "south_korea",
                &["韩国", "韓國", "south korea", "korea", "korean"],
            ),
            ("japan", &["日本", "japan", "japanese"]),
            ("italy", &["意大利", "義大利", "italy", "italia", "italian"]),
        ];
        for (hint, aliases) in checks {
            if aliases.iter().any(|alias| lower.contains(alias)) && !hints.contains(&hint) {
                hints.push(hint);
            }
        }
    }
    hints
}

fn country_list_matches_hint(countries: &str, hint: &str) -> bool {
    let lower = countries.to_lowercase();
    match hint {
        "south_korea" => [
            "south korea",
            "korea",
            "kr",
            "韩国",
            "韓國",
            "republic of korea",
        ]
        .iter()
        .any(|alias| lower.contains(alias)),
        "japan" => ["japan", "jp", "日本"]
            .iter()
            .any(|alias| lower.contains(alias)),
        "italy" => ["italy", "it", "italia", "意大利", "義大利"]
            .iter()
            .any(|alias| lower.contains(alias)),
        _ => false,
    }
}

fn original_title_alignment_adjustment(
    context: &MetadataSearchContext,
    original_title: Option<&str>,
) -> f64 {
    let Some(original_title) = original_title else {
        return 0.0;
    };
    let remote = normalize_title(original_title);
    if remote.len() < 3 {
        return 0.0;
    }

    let mut local_titles = Vec::new();
    push_original_title_probe(&mut local_titles, &context.title);
    if let Some(value) = context.original_title.as_deref() {
        push_original_title_probe(&mut local_titles, value);
    }
    for file_name in &context.file_names {
        let stem = file_name
            .rsplit_once('.')
            .map(|(left, _)| left)
            .unwrap_or(file_name);
        push_original_title_probe(&mut local_titles, stem);
    }
    for folder_name in &context.folder_names {
        for component in folder_name.replace('/', "\\").split('\\') {
            push_original_title_probe(&mut local_titles, component);
        }
    }

    let best = local_titles
        .iter()
        .map(|local| {
            let local = normalize_title(local);
            if local == remote {
                1.0
            } else {
                string_similarity(&local, &remote)
            }
        })
        .fold(0.0_f64, f64::max);
    if best >= 1.0 {
        0.04
    } else if best >= 0.92 {
        0.025
    } else {
        0.0
    }
}

fn push_original_title_probe(values: &mut Vec<String>, value: &str) {
    let cleaned = clean_search_query(value);
    if cleaned.is_empty() {
        return;
    }
    if !values
        .iter()
        .any(|existing| normalize_title(existing) == normalize_title(&cleaned))
    {
        values.push(cleaned);
    }
}

fn series_title_core_alignment_adjustment(
    context: &MetadataSearchContext,
    title: &str,
    original_title: Option<&str>,
    media_type: &str,
) -> f64 {
    if !matches!(context.media_type.as_str(), "series" | "anime")
        || !matches!(media_type, "series" | "anime")
    {
        return 0.0;
    }
    let mut local_cores = Vec::new();
    for value in std::iter::once(search_title(context))
        .chain(std::iter::once(context.title.clone()))
        .chain(context.file_names.iter().map(|file_name| {
            file_name
                .rsplit_once('.')
                .map(|(left, _)| left)
                .unwrap_or(file_name)
                .to_string()
        }))
        .chain(context.folder_names.iter().flat_map(|folder_path| {
            folder_path
                .replace('/', "\\")
                .split('\\')
                .map(str::to_string)
                .collect::<Vec<_>>()
        }))
    {
        push_meaningful_series_core(&mut local_cores, &value);
    }

    let mut remote_cores = Vec::new();
    push_meaningful_series_core(&mut remote_cores, title);
    if let Some(original_title) = original_title {
        push_meaningful_series_core(&mut remote_cores, original_title);
    }
    if local_cores.is_empty() || remote_cores.is_empty() {
        return 0.0;
    }
    let core_score = local_cores
        .iter()
        .flat_map(|local| {
            remote_cores
                .iter()
                .map(move |remote| string_similarity(local, remote))
        })
        .fold(0.0_f64, f64::max);
    if core_score < 0.52 {
        -0.38
    } else if core_score < 0.70 {
        -0.16
    } else {
        0.0
    }
}

fn push_meaningful_series_core(values: &mut Vec<String>, value: &str) {
    let normalized_input = value.replace([':', '：'], " ");
    let cleaned = clean_search_query(&normalized_input);
    let core = strip_series_episode_query_noise(&cleaned);
    let normalized = normalize_title(&core);
    if normalized.len() < 2 || is_ignored_query(&core) {
        return;
    }
    if !values
        .iter()
        .any(|existing| normalize_title(existing) == normalized)
    {
        values.push(core);
    }
}

fn movie_part_alignment_adjustment(
    context: &MetadataSearchContext,
    title: &str,
    original_title: Option<&str>,
    media_type: &str,
) -> f64 {
    if context.media_type != "movie" || media_type != "movie" {
        return 0.0;
    }
    let local_part = context
        .file_names
        .iter()
        .chain(context.folder_names.iter())
        .chain(std::iter::once(&context.title))
        .find_map(|value| movie_part_marker(value));
    let Some(local_part) = local_part else {
        return 0.0;
    };
    let remote_has_part = std::iter::once(title)
        .chain(original_title.into_iter())
        .any(|value| movie_part_marker(value) == Some(local_part));
    if remote_has_part {
        0.28
    } else if local_part == 1 {
        let remote_has_any_part = std::iter::once(title)
            .chain(original_title.into_iter())
            .any(|value| movie_part_marker(value).is_some());
        if remote_has_any_part {
            -0.48
        } else {
            0.0
        }
    } else {
        -0.48
    }
}

fn series_season_alignment_adjustment(
    context: &MetadataSearchContext,
    title: &str,
    original_title: Option<&str>,
    media_type: &str,
    provider: &str,
) -> f64 {
    if !matches!(context.media_type.as_str(), "series" | "anime")
        || !matches!(media_type, "series" | "anime")
    {
        return 0.0;
    }
    let Some(local_season) = context.season.filter(|season| *season > 0) else {
        return 0.0;
    };
    let remote_season = std::iter::once(title)
        .chain(original_title.into_iter())
        .find_map(season_marker);

    match remote_season {
        Some(remote) if remote == local_season => 0.24,
        Some(_) => -0.42,
        None if local_season == 1 && provider == "tmdb" => 0.04,
        None if provider == "bangumi" && local_season > 1 => -0.24,
        None => 0.0,
    }
}

fn season_marker(value: &str) -> Option<i64> {
    let compact = value
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>();
    if let Some(number) = compact_season_marker(&compact) {
        return Some(number);
    }

    let cleaned = value.replace(['.', '_', '-', '[', ']', '(', ')', '\\', '/', ':'], " ");
    let parts = cleaned.split_whitespace().collect::<Vec<_>>();
    for (index, part) in parts.iter().enumerate() {
        let lower = part.to_ascii_lowercase();
        if lower == "season" {
            if let Some(number) = parts
                .get(index + 1)
                .and_then(|value| parse_season_number(value))
            {
                return Some(number);
            }
        }
        if let Some(rest) = lower.strip_prefix("season") {
            if let Some(number) = parse_season_number(rest) {
                return Some(number);
            }
        }
        if let Some(rest) = lower.strip_prefix('s') {
            if rest.len() <= 2 {
                if let Some(number) = parse_season_number(rest) {
                    return Some(number);
                }
            }
        }
    }
    None
}

fn compact_season_marker(value: &str) -> Option<i64> {
    for suffix in ['季', '期'] {
        let Some(end) = value.find(suffix) else {
            continue;
        };
        let Some(start) = value[..end].rfind('第') else {
            continue;
        };
        let marker = &value[start + '第'.len_utf8()..end];
        if let Some(number) = parse_season_number(marker) {
            return Some(number);
        }
    }
    None
}

fn parse_season_number(value: &str) -> Option<i64> {
    let normalized = value
        .trim()
        .trim_matches(|character: char| !character.is_alphanumeric());
    if normalized.is_empty() {
        return None;
    }
    if let Ok(number) = normalized.parse::<i64>() {
        if (1..=30).contains(&number) {
            return Some(number);
        }
    }
    match normalized {
        "一" => Some(1),
        "二" => Some(2),
        "三" => Some(3),
        "四" => Some(4),
        "五" => Some(5),
        "六" => Some(6),
        "七" => Some(7),
        "八" => Some(8),
        "九" => Some(9),
        "十" => Some(10),
        _ => None,
    }
}

fn movie_part_marker(value: &str) -> Option<i64> {
    let value = value
        .rsplit_once('.')
        .filter(|(_, extension)| extension.len() <= 5)
        .map(|(left, _)| left)
        .unwrap_or(value);
    let cleaned = value.replace(
        ['.', '_', '-', '[', ']', '(', ')', '\\', '/', ':', '：'],
        " ",
    );
    let normalized = cleaned
        .split_whitespace()
        .map(|part| part.trim_matches(|character: char| !character.is_alphanumeric()))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    if normalized.len() == 1
        && normalized[0]
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        return None;
    }
    for (index, part) in normalized.iter().enumerate().rev().take(4) {
        if let Some(number) = explicit_movie_part_marker(part) {
            return Some(number);
        }
        let is_trailing_token = index + 1 == normalized.len();
        if is_trailing_token {
            if let Some(number) = standalone_movie_part_marker(part) {
                return Some(number);
            }
        }
        if let Some(number) = title_suffix_movie_part_marker(part) {
            return Some(number);
        }
    }
    None
}

fn explicit_movie_part_marker(value: &str) -> Option<i64> {
    let compact = value.trim();
    if compact.len() < 3 {
        return None;
    }
    if compact.starts_with('第') && (compact.ends_with('部') || compact.ends_with('集')) {
        let inner = compact
            .trim_start_matches('第')
            .trim_end_matches(['部', '集']);
        return parse_part_number(inner);
    }
    None
}

fn standalone_movie_part_marker(value: &str) -> Option<i64> {
    parse_part_number(value)
}

fn title_suffix_movie_part_marker(value: &str) -> Option<i64> {
    let lower = value.to_ascii_lowercase();
    if lower
        .chars()
        .any(|character| character.is_ascii_alphabetic())
    {
        return None;
    }
    let mut chars = value.chars();
    let last = chars.next_back()?;
    let prefix = chars.collect::<String>();
    if prefix.is_empty() || prefix.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    if let Some(digit) = last.to_digit(10) {
        let number = digit as i64;
        if (1..=20).contains(&number) {
            return Some(number);
        }
    }
    chinese_part_number(last)
}

fn parse_part_number(value: &str) -> Option<i64> {
    let lower = value.to_ascii_lowercase();
    if let Ok(number) = lower.parse::<i64>() {
        if (1..=20).contains(&number) {
            return Some(number);
        }
    }
    let roman = match lower.as_str() {
        "i" => Some(1),
        "ii" => Some(2),
        "iii" => Some(3),
        "iv" => Some(4),
        "v" => Some(5),
        "vi" => Some(6),
        "vii" => Some(7),
        "viii" => Some(8),
        "ix" => Some(9),
        "x" => Some(10),
        _ => None,
    };
    if roman.is_some() {
        return roman;
    }
    if lower.chars().count() == 1 {
        return lower.chars().next().and_then(chinese_part_number);
    }
    None
}

fn chinese_part_number(character: char) -> Option<i64> {
    match character {
        '一' => Some(1),
        '二' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        '十' => Some(10),
        _ => None,
    }
}

fn adjust_tmdb_confidence(
    detail: &Value,
    media_type: &str,
    has_poster: bool,
    duration_ms: Option<i64>,
    base_score: f64,
    context: &MetadataSearchContext,
) -> f64 {
    let mut score = base_score;
    let vote_count = detail
        .get("vote_count")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let popularity = detail
        .get("popularity")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);

    if media_type == "movie" {
        if let Some(duration_ms) = duration_ms {
            let minutes = duration_ms / 60_000;
            if minutes < 40 {
                score -= 0.24;
            } else if minutes >= 70 {
                score += 0.03;
            }
        }
    }

    if has_poster {
        score += 0.02;
    } else {
        score -= 0.06;
    }

    if vote_count >= 1000 || popularity >= 20.0 {
        score += 0.03;
    } else if vote_count < 10 && popularity < 2.0 {
        score -= 0.08;
    }

    if context.year.is_none() && media_type == "movie" && vote_count < 20 {
        score -= 0.04;
    }
    if media_type == "movie" && tmdb_detail_is_tv_movie(detail) {
        score -= 0.05;
    }

    (score * 100.0).clamp(0.0, 99.0).round() / 100.0
}

fn tmdb_detail_is_tv_movie(detail: &Value) -> bool {
    detail
        .get("genre_ids")
        .and_then(Value::as_array)
        .map(|genres| genres.iter().any(|genre| genre.as_i64() == Some(10770)))
        .unwrap_or(false)
        || detail
            .get("genres")
            .and_then(Value::as_array)
            .map(|genres| {
                genres.iter().any(|genre| {
                    genre
                        .get("id")
                        .and_then(Value::as_i64)
                        .map(|id| id == 10770)
                        .unwrap_or(false)
                        || genre
                            .get("name")
                            .and_then(Value::as_str)
                            .map(|name| {
                                let normalized = name.to_ascii_lowercase();
                                normalized == "tv movie" || name == "电视电影"
                            })
                            .unwrap_or(false)
                })
            })
            .unwrap_or(false)
}

pub fn string_similarity(left: &str, right: &str) -> f64 {
    let left = normalize_title(left);
    let right = normalize_title(right);
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    if left == right {
        return 1.0;
    }
    let left_chars: Vec<char> = left.chars().collect();
    let right_chars: Vec<char> = right.chars().collect();
    let distance = levenshtein_distance(&left_chars, &right_chars) as f64;
    let max_len = left_chars.len().max(right_chars.len()) as f64;
    let edit_score = 1.0 - distance / max_len;
    let containment = if left.contains(&right) || right.contains(&left) {
        0.88
    } else {
        0.0
    };
    edit_score.max(containment).clamp(0.0, 1.0)
}

fn levenshtein_distance(left: &[char], right: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (i, left_char) in left.iter().enumerate() {
        current[0] = i + 1;
        for (j, right_char) in right.iter().enumerate() {
            let cost = usize::from(left_char != right_char);
            current[j + 1] = (current[j] + 1)
                .min(previous[j + 1] + 1)
                .min(previous[j] + cost);
        }
        previous.clone_from(&current);
    }
    previous[right.len()]
}

fn normalize_title(value: &str) -> String {
    value
        .to_lowercase()
        .replace('&', " and ")
        .replace(['.', '_', '-', '[', ']', '(', ')', '【', '】'], " ")
        .chars()
        .filter(|character| {
            character.is_alphanumeric() || character.is_whitespace() || is_cjk(*character)
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("")
}

fn is_cjk(character: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&character)
        || ('\u{3040}'..='\u{30ff}').contains(&character)
        || ('\u{ac00}'..='\u{d7af}').contains(&character)
}

fn search_title(context: &MetadataSearchContext) -> String {
    context
        .original_title
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(&context.title)
        .trim()
        .to_string()
}

fn search_queries(context: &MetadataSearchContext) -> Vec<String> {
    let mut queries = Vec::new();
    push_search_query(&mut queries, context.original_title.as_deref());
    push_collection_base_folder_queries(&mut queries, context);
    push_series_base_search_queries(&mut queries, context);
    push_search_query(&mut queries, Some(&context.title));

    for file_name in &context.file_names {
        let stem = file_name
            .rsplit_once('.')
            .map(|(left, _)| left)
            .unwrap_or(file_name);
        push_search_query(&mut queries, Some(stem));
    }

    for folder_path in context.folder_names.iter().rev() {
        for component in folder_path.replace('/', "\\").split('\\').rev().take(4) {
            push_search_query(&mut queries, Some(component));
        }
    }

    queries
}

fn push_series_base_search_queries(queries: &mut Vec<String>, context: &MetadataSearchContext) {
    if !matches!(context.media_type.as_str(), "series" | "anime") {
        return;
    }
    let mut values = Vec::new();
    values.push(search_title(context));
    values.extend(context.file_names.iter().map(|file_name| {
        file_name
            .rsplit_once('.')
            .map(|(left, _)| left)
            .unwrap_or(file_name)
            .to_string()
    }));
    for folder_path in context.folder_names.iter().rev() {
        let normalized = folder_path.replace('/', "\\");
        for component in normalized.split('\\').rev().take(4) {
            values.push(component.to_string());
        }
    }
    for value in values {
        let cleaned = clean_search_query(&value);
        let base = strip_series_episode_query_noise(&cleaned);
        if base != cleaned {
            push_search_query(queries, Some(&base));
        }
    }
}

fn push_collection_base_folder_queries(queries: &mut Vec<String>, context: &MetadataSearchContext) {
    for folder_path in context.folder_names.iter().rev() {
        for component in folder_path.replace('/', "\\").split('\\').rev().take(4) {
            let cleaned = clean_search_query(component);
            let without_collection_suffix = strip_collection_suffix(&cleaned);
            if without_collection_suffix != cleaned && without_collection_suffix.chars().any(is_cjk)
            {
                push_search_query(queries, Some(&without_collection_suffix));
            }
        }
    }
}

fn push_search_query(queries: &mut Vec<String>, value: Option<&str>) {
    let Some(value) = value else {
        return;
    };
    for candidate in search_query_variants(value) {
        let normalized = normalize_title(&candidate);
        if normalized.len() < 2 || is_ignored_query(&candidate) {
            continue;
        }
        if !queries
            .iter()
            .any(|existing| normalize_title(existing) == normalized)
        {
            queries.push(candidate);
        }
    }
}

fn search_query_variants(value: &str) -> Vec<String> {
    let cleaned = clean_search_query(value);
    let mut variants = Vec::new();
    push_query_variant(&mut variants, cleaned.clone());
    push_query_variant(&mut variants, strip_series_episode_query_noise(&cleaned));
    let without_noise = strip_trailing_query_noise(&cleaned);
    push_query_variant(&mut variants, without_noise.clone());
    push_query_variant(
        &mut variants,
        strip_series_episode_query_noise(&without_noise),
    );
    let without_collection_suffix = strip_collection_suffix(&cleaned);
    push_query_variant(&mut variants, without_collection_suffix.clone());
    push_query_variant(
        &mut variants,
        strip_series_episode_query_noise(&without_collection_suffix),
    );

    variants
}

fn push_query_variant(variants: &mut Vec<String>, value: String) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    let normalized = normalize_title(value);
    if !variants
        .iter()
        .any(|existing| normalize_title(existing) == normalized)
    {
        variants.push(value.to_string());
    }
}

fn clean_search_query(value: &str) -> String {
    let without_extension = value
        .rsplit_once('.')
        .filter(|(_, extension)| extension.len() <= 5)
        .map(|(left, _)| left)
        .unwrap_or(value);
    without_extension
        .replace(['_', '.', '-', '[', ']', '(', ')'], " ")
        .split_whitespace()
        .filter(|part| !is_quality_or_disc_token(part))
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

fn strip_series_episode_query_noise(value: &str) -> String {
    let parts = value.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 2 {
        return value.trim().to_string();
    }

    let mut kept = Vec::new();
    let mut index = 0;
    while index < parts.len() {
        let part = parts[index].trim_matches(|character: char| !character.is_alphanumeric());
        let lower = part.to_ascii_lowercase();
        if lower == "season" {
            break;
        }
        if lower.starts_with("season")
            && lower["season".len()..]
                .chars()
                .all(|character| character.is_ascii_digit())
        {
            break;
        }
        if is_season_episode_token(&lower) || (part.starts_with('第') && part.contains('季')) {
            break;
        }
        kept.push(parts[index]);
        index += 1;
    }

    let stripped = kept.join(" ");
    strip_trailing_year(stripped.trim()).to_string()
}

fn is_season_episode_token(value: &str) -> bool {
    let Some(rest) = value.strip_prefix('s') else {
        return false;
    };
    if rest.len() < 2 {
        return false;
    }
    let mut split = rest.split('e');
    let season = split.next().unwrap_or_default();
    let episode = split.next();
    !season.is_empty()
        && season.chars().all(|character| character.is_ascii_digit())
        && episode
            .map(|value| value.chars().all(|character| character.is_ascii_digit()))
            .unwrap_or(true)
}

fn strip_trailing_year(value: &str) -> &str {
    let Some((left, last)) = value.rsplit_once(' ') else {
        return value;
    };
    let Ok(year) = last.parse::<i64>() else {
        return value;
    };
    if (1900..=2099).contains(&year) {
        left.trim()
    } else {
        value
    }
}

fn strip_trailing_query_noise(value: &str) -> String {
    let mut parts = value.split_whitespace().collect::<Vec<_>>();
    while let Some(last) = parts.last().copied() {
        let lower = last.to_lowercase();
        if matches!(
            lower.as_str(),
            "china"
                | "chinese"
                | "japan"
                | "japanese"
                | "korea"
                | "korean"
                | "usa"
                | "us"
                | "uk"
                | "france"
                | "italy"
                | "italian"
                | "brazil"
                | "巴西"
                | "意大利"
                | "日本"
                | "韩国"
                | "中国"
                | "香港"
                | "台湾"
        ) || is_quality_or_disc_token(last)
            || (last.len() == 1
                && last
                    .chars()
                    .all(|character| character.is_ascii_alphabetic()))
        {
            parts.pop();
        } else {
            break;
        }
    }
    parts.join(" ")
}

fn strip_collection_suffix(value: &str) -> String {
    let trimmed = value.trim();
    for suffix in ["系列", "合集", "collection", "series", "trilogy"] {
        if trimmed.to_lowercase().ends_with(suffix) {
            return trimmed[..trimmed.len() - suffix.len()].trim().to_string();
        }
    }
    trimmed.to_string()
}

fn is_quality_or_disc_token(value: &str) -> bool {
    let lower = value.trim().to_lowercase();
    if lower.is_empty() {
        return true;
    }
    matches!(
        lower.as_str(),
        "1080p"
            | "2160p"
            | "720p"
            | "uhd"
            | "bluray"
            | "blu"
            | "ray"
            | "remux"
            | "web"
            | "webdl"
            | "webrip"
            | "hdr"
            | "dv"
            | "hevc"
            | "h264"
            | "h265"
            | "x264"
            | "x265"
            | "aac"
            | "dts"
            | "truehd"
            | "atmos"
            | "proper"
    ) || lower.starts_with("disc")
        || lower.starts_with("disk")
        || lower.starts_with("cd")
        || (lower.starts_with('d')
            && lower[1..]
                .chars()
                .all(|character| character.is_ascii_digit()))
}

fn is_ignored_query(value: &str) -> bool {
    let normalized = normalize_title(value);
    normalized.is_empty()
        || normalized
            .chars()
            .all(|character| character.is_ascii_digit())
        || matches!(
            normalized.as_str(),
            "电影"
                | "影片"
                | "电视剧"
                | "剧集"
                | "动漫"
                | "动画"
                | "movie"
                | "movies"
                | "tv"
                | "anime"
                | "series"
                | "一周想看"
                | "想看"
                | "待看"
                | "其他"
                | "英美"
                | "欧美"
                | "日韩"
                | "国产"
                | "华语"
                | "港片"
                | "日剧"
                | "韩剧"
                | "美剧"
                | "英剧"
        )
}

fn normalized_language(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        "zh-CN".to_string()
    } else {
        value.to_string()
    }
}

fn year_from_date(value: Option<&str>) -> Option<i64> {
    value
        .and_then(|value| value.get(0..4))
        .and_then(|value| value.parse::<i64>().ok())
}

fn string_field(value: &Value, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        value
            .get(*name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
    })
}

fn array_names(value: Option<&Value>, field: &str) -> Option<String> {
    let values = value?
        .as_array()?
        .iter()
        .filter_map(|item| item.get(field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    join_values(values)
}

fn array_strings(value: Option<&Value>) -> Option<String> {
    let values = value?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    join_values(values)
}

fn bangumi_tags(value: &Value) -> Option<String> {
    let values = value
        .get("tags")?
        .as_array()?
        .iter()
        .filter_map(|item| string_field(item, &["name"]))
        .take(8)
        .collect::<Vec<_>>();
    join_values(values)
}

fn tmdb_duration_ms(detail: &Value, media_type: &str) -> Option<i64> {
    if media_type == "movie" {
        return minutes_to_ms(detail.get("runtime").and_then(Value::as_i64));
    }

    let minutes = detail
        .get("episode_run_time")
        .and_then(Value::as_array)
        .and_then(|values| {
            values
                .iter()
                .filter_map(Value::as_i64)
                .find(|value| *value > 0)
        });
    minutes_to_ms(minutes)
}

fn bangumi_duration_ms(value: &Value) -> Option<i64> {
    let infobox = value.get("infobox")?.as_array()?;
    for item in infobox {
        let key = string_field(item, &["key"])?.to_lowercase();
        if !(key.contains("时长")
            || key.contains("片长")
            || key.contains("放送时间")
            || key.contains("duration")
            || key.contains("runtime"))
        {
            continue;
        }

        if let Some(minutes) = item
            .get("value")
            .and_then(parse_bangumi_duration_minutes_from_value)
        {
            return minutes_to_ms(Some(minutes));
        }
    }
    None
}

fn parse_bangumi_duration_minutes_from_value(value: &Value) -> Option<i64> {
    if let Some(text) = value.as_str() {
        return parse_duration_minutes_text(text);
    }
    if let Some(values) = value.as_array() {
        return values
            .iter()
            .find_map(parse_bangumi_duration_minutes_from_value);
    }
    if let Some(object) = value.as_object() {
        for field in ["v", "value", "name"] {
            if let Some(minutes) = object
                .get(field)
                .and_then(parse_bangumi_duration_minutes_from_value)
            {
                return Some(minutes);
            }
        }
    }
    None
}

fn parse_duration_minutes_text(value: &str) -> Option<i64> {
    let text = value.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }

    let clock_parts = text
        .split(':')
        .filter_map(|part| part.trim().parse::<i64>().ok())
        .collect::<Vec<_>>();
    let minutes = match clock_parts.as_slice() {
        [hours, minutes, seconds] => hours * 60 + minutes + i64::from(*seconds >= 30),
        [minutes, seconds] => minutes + i64::from(*seconds >= 30),
        _ => 0,
    };
    if minutes > 0 {
        return Some(minutes);
    }

    if let Some(marker_index) = text
        .find('m')
        .or_else(|| text.find("分钟"))
        .or_else(|| text.find("分"))
    {
        if let Some(number) = first_positive_number(&text[..marker_index]) {
            return Some(number);
        }
    }

    first_positive_number(&text)
}

fn first_positive_number(value: &str) -> Option<i64> {
    let mut digits = String::new();
    for character in value.chars() {
        if character.is_ascii_digit() {
            digits.push(character);
        } else if !digits.is_empty() {
            break;
        }
    }
    let number = digits.parse::<i64>().ok()?;
    (number > 0).then_some(number)
}

fn minutes_to_ms(minutes: Option<i64>) -> Option<i64> {
    minutes
        .filter(|value| *value > 0)
        .map(|value| value.saturating_mul(60_000))
}

fn join_values(values: Vec<String>) -> Option<String> {
    if values.is_empty() {
        None
    } else {
        Some(values.join(","))
    }
}

fn value_to_string(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(ToOwned::to_owned)
        .or_else(|| value.as_i64().map(|value| value.to_string()))
}

fn dedupe_and_sort_candidates(
    context: &MetadataSearchContext,
    candidates: &mut Vec<MetadataCandidateDto>,
) {
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|candidate| {
        seen.insert((candidate.provider.clone(), candidate.external_id.clone()))
    });
    candidates.sort_by(|a, b| {
        let confidence_order = b
            .confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal);
        if confidence_order != std::cmp::Ordering::Equal {
            return confidence_order;
        }
        let a_hint = candidate_local_hint_score(
            context,
            &a.title,
            a.original_title.as_deref(),
            a.countries.as_deref(),
        );
        let b_hint = candidate_local_hint_score(
            context,
            &b.title,
            b.original_title.as_deref(),
            b.countries.as_deref(),
        );
        if (a_hint - b_hint).abs() > 0.001 {
            return b_hint
                .partial_cmp(&a_hint)
                .unwrap_or(std::cmp::Ordering::Equal);
        }
        if normalize_title(&a.title) == normalize_title(&b.title) {
            return a
                .year
                .unwrap_or(i64::MAX)
                .cmp(&b.year.unwrap_or(i64::MAX))
                .then(a.title.cmp(&b.title));
        }
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.title.cmp(&b.title))
    });
}

fn classify_http_transport_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        format!("metadata_timeout: Metadata request timed out: {error}")
    } else if error.is_connect() {
        format!("metadata_network_failed: Metadata provider connection failed: {error}")
    } else {
        format!("metadata_network_failed: Metadata request failed: {error}")
    }
}

fn classify_http_status(status: u16) -> String {
    classify_http_status_with_body(status, "")
}

fn classify_http_status_with_body(status: u16, body: &str) -> String {
    let summary = body
        .trim()
        .chars()
        .take(180)
        .collect::<String>()
        .replace(['\r', '\n'], " ");
    let suffix = if summary.is_empty() {
        String::new()
    } else {
        format!(" Body: {summary}")
    };
    match status {
        401 | 403 => format!(
            "metadata_auth_failed: Metadata provider authentication failed ({status}).{suffix}"
        ),
        404 => format!("metadata_not_found: Metadata provider returned 404.{suffix}"),
        429 => {
            format!("metadata_rate_limited: Metadata provider rate limit reached (429).{suffix}")
        }
        500..=599 => {
            format!("metadata_provider_failed: Metadata provider returned {status}.{suffix}")
        }
        _ => format!("metadata_request_failed: Metadata provider returned {status}.{suffix}"),
    }
}

fn encode_component(value: &str) -> String {
    value
        .as_bytes()
        .iter()
        .flat_map(|byte| match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                vec![*byte as char]
            }
            _ => format!("%{byte:02X}").chars().collect(),
        })
        .collect()
}

fn safe_file_part(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .chars()
        .take(48)
        .collect()
}

fn short_hash(value: &str) -> String {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

pub fn default_artwork_cache_dir(app_data_dir: PathBuf) -> PathBuf {
    env::var_os("LOCAL_CINEMA_ARTWORK_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| app_data_dir.join("artwork-cache").join("remote"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> MetadataSearchContext {
        MetadataSearchContext {
            media_item_id: 7,
            media_type: "movie".to_string(),
            title: "流浪地球".to_string(),
            original_title: None,
            year: Some(2019),
            season: None,
            file_names: vec!["流浪地球.The.Wandering.Earth.2019.mkv".to_string()],
            folder_names: vec!["科幻电影".to_string()],
        }
    }

    #[test]
    fn custom_tmdb_key_overrides_default_resolution() {
        assert_eq!(
            resolve_tmdb_api_key(Some(" user-key ")).as_deref(),
            Some("user-key")
        );
    }

    #[test]
    fn request_cache_key_uses_token_fingerprint() {
        let key = request_cache_key("GET", "https://example.test", None, Some("secret-token"));
        assert!(key.contains("https://example.test"));
        assert!(!key.contains("secret-token"));
    }

    #[test]
    fn tmdb_detail_candidate_selection_covers_multiple_queries() {
        let values = vec![
            serde_json::json!({ "id": 1427653, "title": "Departures", "_local_query": "Departures" }),
            serde_json::json!({ "id": 1561687, "title": "韩国制造的我", "_local_query": "Departures" }),
            serde_json::json!({ "id": 16804, "title": "入殓师", "_local_query": "入殓师" }),
        ];

        let selected = select_tmdb_detail_candidates(values, 2);

        let ids = selected
            .iter()
            .filter_map(|value| value.get("id").and_then(Value::as_i64))
            .collect::<Vec<_>>();
        assert_eq!(ids, vec![1427653, 16804]);
    }

    #[test]
    fn tmdb_movie_search_omits_stale_year_for_alternative_local_query() {
        let context = MetadataSearchContext {
            media_item_id: 27,
            media_type: "movie".to_string(),
            title: "Departures".to_string(),
            original_title: Some("Departures".to_string()),
            year: Some(2026),
            season: None,
            file_names: vec!["入殓师".to_string(), "Departures.m2ts".to_string()],
            folder_names: vec!["电影\\韩国\\入殓师".to_string()],
        };

        assert_eq!(
            tmdb_search_year_for_query("movie", &context, "Departures"),
            Some(2026)
        );
        assert_eq!(
            tmdb_search_year_for_query("movie", &context, "入殓师"),
            None
        );
    }

    #[test]
    fn query_encoding_preserves_chinese_text() {
        assert_eq!(
            encode_component("流浪地球 2"),
            "%E6%B5%81%E6%B5%AA%E5%9C%B0%E7%90%83%202"
        );
    }

    #[test]
    fn search_queries_clean_disc_country_and_numeric_noise() {
        let context = MetadataSearchContext {
            media_item_id: 9,
            media_type: "movie".to_string(),
            title: "BRIGHTER SUMMER DAY A D2".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["00235.m2ts".to_string()],
            folder_names: vec![
                "电影\\一周想看\\牯嶺街少年殺人事件\\BRIGHTER_SUMMER_DAY_A_D2".to_string(),
                "电影\\其他\\上帝之城-巴西".to_string(),
                "电影\\中国\\英雄本色系列".to_string(),
            ],
        };
        let queries = search_queries(&context);
        assert!(queries.iter().any(|query| query == "BRIGHTER SUMMER DAY"));
        assert!(queries.iter().any(|query| query == "上帝之城"));
        assert!(queries.iter().any(|query| query == "英雄本色"));
        assert!(!queries.iter().any(|query| query == "00235"));
    }

    #[test]
    fn search_queries_ignore_category_folders_for_matrix_paths() {
        let context = MetadataSearchContext {
            media_item_id: 19,
            media_type: "movie".to_string(),
            title: "黑客帝国1".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["The.Matrix.mkv".to_string()],
            folder_names: vec!["电影\\英美\\黑客帝国系列\\黑客帝国1".to_string()],
        };
        let queries = search_queries(&context);

        assert!(queries.iter().any(|query| query == "黑客帝国"));
        assert!(queries.iter().any(|query| query == "The Matrix"));
        assert!(!queries.iter().any(|query| query == "英美"));
        assert!(
            queries.iter().take(4).any(|query| query == "黑客帝国")
                && queries.iter().take(4).any(|query| query == "The Matrix"),
            "matrix title queries should fit the early TMDB batch: {queries:?}"
        );
    }

    #[test]
    fn search_queries_prioritize_chinese_collection_base_title() {
        let context = MetadataSearchContext {
            media_item_id: 16,
            media_type: "movie".to_string(),
            title: "CHINESE GHOST STORY".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["CHINESE_GHOST_STORY.m2ts".to_string()],
            folder_names: vec!["电影\\一周想看\\[倩女幽魂系列]\\CHINESE_GHOST_STORY".to_string()],
        };
        let queries = search_queries(&context);
        let chinese_position = queries
            .iter()
            .position(|query| query == "倩女幽魂")
            .expect("chinese collection base query");
        let english_position = queries
            .iter()
            .position(|query| query == "CHINESE GHOST STORY")
            .expect("english query");
        assert!(
            chinese_position <= english_position + 1,
            "chinese collection base should be near the front: {queries:?}"
        );
        assert!(
            chinese_position < 3,
            "query should fit the first TMDB batch: {queries:?}"
        );
    }

    #[test]
    fn search_queries_prioritize_local_group_title_for_translated_file_name() {
        let context = MetadataSearchContext {
            media_item_id: 27,
            media_type: "movie".to_string(),
            title: "Departures".to_string(),
            original_title: Some("Departures".to_string()),
            year: None,
            season: None,
            file_names: vec!["入殓师".to_string(), "Departures.m2ts".to_string()],
            folder_names: vec!["电影\\韩国\\入殓师".to_string()],
        };
        let queries = search_queries(&context);

        assert_eq!(queries.first().map(String::as_str), Some("Departures"));
        assert!(
            queries.iter().take(3).any(|query| query == "入殓师"),
            "local group title should fit the first TMDB batch: {queries:?}"
        );
    }

    #[test]
    fn search_queries_include_base_series_title_without_season_noise() {
        let context = MetadataSearchContext {
            media_item_id: 10,
            media_type: "series".to_string(),
            title: "Gen V Season 1".to_string(),
            original_title: None,
            year: None,
            season: Some(1),
            file_names: vec!["Gen.V.S01E01.1080p.WEB.h264.mkv".to_string()],
            folder_names: vec!["Series\\Gen.V.S01".to_string()],
        };
        let queries = search_queries(&context);
        assert!(queries.iter().any(|query| query == "Gen V"));
        assert!(
            queries
                .iter()
                .position(|query| query == "Gen V")
                .expect("base title query")
                < 2
        );
    }

    #[test]
    fn confidence_keeps_base_series_title_match_strong() {
        let context = MetadataSearchContext {
            media_item_id: 11,
            media_type: "series".to_string(),
            title: "Love Death and Robots Season 1".to_string(),
            original_title: None,
            year: Some(2019),
            season: Some(1),
            file_names: vec!["Love.Death.and.Robots.S01E01.1080p.mkv".to_string()],
            folder_names: vec!["Series\\Love.Death.and.Robots\\Season 1".to_string()],
        };
        let score = score_candidate(
            &context,
            "Love, Death & Robots",
            None,
            Some(2019),
            "series",
            "tmdb",
        );
        assert!(score >= 0.88, "base series title score was {score}");
    }

    #[test]
    fn tmdb_tv_search_omits_first_air_year_for_later_seasons() {
        let context = MetadataSearchContext {
            media_item_id: 19,
            media_type: "series".to_string(),
            title: "Peaky Blinders Season 3".to_string(),
            original_title: None,
            year: Some(2016),
            season: Some(3),
            file_names: vec!["Peaky.Blinders.S03E01.mkv".to_string()],
            folder_names: vec!["Peaky.Blinders\\Peaky.Blinders.S03".to_string()],
        };
        assert_eq!(tmdb_search_year("tv", &context), None);
        assert_eq!(tmdb_search_year("movie", &context), Some(2016));
    }

    #[test]
    fn bangumi_season_scoring_prefers_matching_anime_season() {
        let context = MetadataSearchContext {
            media_item_id: 43,
            media_type: "anime".to_string(),
            title: "我心里危险的东西".to_string(),
            original_title: Some("僕の心のヤバイやつ".to_string()),
            year: Some(2024),
            season: Some(2),
            file_names: vec!["Boku.no.Kokoro.S02E01.mkv".to_string()],
            folder_names: vec!["我心里危险的东西\\S02".to_string()],
        };
        let first = score_candidate(
            &context,
            "我心里危险的东西",
            Some("僕の心のヤバイやつ"),
            Some(2023),
            "anime",
            "bangumi",
        );
        let second = score_candidate(
            &context,
            "我心里危险的东西 第二季",
            Some("僕の心のヤバイやつ 第2期"),
            Some(2024),
            "anime",
            "bangumi",
        );
        assert!(
            second > first,
            "matching season should outrank base season: first={first}, second={second}"
        );
        assert!(second >= 0.88, "season two should auto-apply: {second}");
    }

    #[test]
    fn confidence_penalizes_movie_part_mismatch() {
        let context = MetadataSearchContext {
            media_item_id: 12,
            media_type: "movie".to_string(),
            title: "A Better Tomorrow III".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["A.Better.Tomorrow.III.mkv".to_string()],
            folder_names: vec!["Movies\\A Better Tomorrow III".to_string()],
        };
        let mismatched_score =
            score_candidate(&context, "A Better Tomorrow", None, None, "movie", "tmdb");
        let matched_score = score_candidate(
            &context,
            "A Better Tomorrow III",
            None,
            None,
            "movie",
            "tmdb",
        );
        assert!(
            mismatched_score < 0.88,
            "part mismatch should stay below auto-apply threshold, got {mismatched_score}"
        );
        assert!(
            matched_score > mismatched_score,
            "matching part should beat mismatched part: {matched_score} <= {mismatched_score}"
        );
    }

    #[test]
    fn confidence_prefers_translated_movie_sequel_with_matching_part() {
        let hero_context = MetadataSearchContext {
            media_item_id: 13,
            media_type: "movie".to_string(),
            title: "A Better Tomorrow III".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["A.Better.Tomorrow.III.ts".to_string()],
            folder_names: vec!["Movies\\英雄本色系列\\A Better Tomorrow III".to_string()],
        };
        let hero_first =
            score_candidate(&hero_context, "英雄本色", None, Some(1986), "movie", "tmdb");
        let hero_third = score_candidate(
            &hero_context,
            "英雄本色3：夕阳之歌",
            None,
            Some(1989),
            "movie",
            "tmdb",
        );
        assert!(
            hero_third > hero_first,
            "third movie should outrank first movie: {hero_third} <= {hero_first}"
        );

        let ghost_context = MetadataSearchContext {
            media_item_id: 14,
            media_type: "movie".to_string(),
            title: "CHINESE GHOST STORY 2".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["倩女幽魂2.m2ts".to_string()],
            folder_names: vec!["Movies\\[倩女幽魂系列]\\CHINESE_GHOST_STORY_2".to_string()],
        };
        let ghost_remake = score_candidate(
            &ghost_context,
            "倩女幽魂",
            None,
            Some(2011),
            "movie",
            "tmdb",
        );
        let ghost_second = score_candidate(
            &ghost_context,
            "倩女幽魂2：人间道",
            None,
            Some(1990),
            "movie",
            "tmdb",
        );
        assert!(
            ghost_second > ghost_remake,
            "second movie should outrank remake without part marker: {ghost_second} <= {ghost_remake}"
        );
    }

    #[test]
    fn confidence_prefers_matrix_sequels_with_matching_part() {
        let first_context = MetadataSearchContext {
            media_item_id: 16,
            media_type: "movie".to_string(),
            title: "黑客帝国1".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["The.Matrix.mkv".to_string()],
            folder_names: vec!["Movies\\黑客帝国系列\\黑客帝国1".to_string()],
        };
        let first_movie = score_candidate(
            &first_context,
            "黑客帝国",
            Some("The Matrix"),
            Some(1999),
            "movie",
            "tmdb",
        );
        let second_movie = score_candidate(
            &first_context,
            "黑客帝国2：重装上阵",
            Some("The Matrix Reloaded"),
            Some(2003),
            "movie",
            "tmdb",
        );
        assert!(
            first_movie > second_movie,
            "first matrix movie should outrank sequel for local part 1: {first_movie} <= {second_movie}"
        );
        assert!(
            first_movie >= 0.88,
            "first matrix movie should auto-apply: {first_movie}"
        );

        let reloaded_context = MetadataSearchContext {
            media_item_id: 17,
            media_type: "movie".to_string(),
            title: "黑客帝国2".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["The.Matrix.Reloaded.mkv".to_string()],
            folder_names: vec!["Movies\\黑客帝国系列\\黑客帝国2".to_string()],
        };
        let first = score_candidate(
            &reloaded_context,
            "黑客帝国",
            Some("The Matrix"),
            Some(1999),
            "movie",
            "tmdb",
        );
        let reloaded = score_candidate(
            &reloaded_context,
            "黑客帝国2：重装上阵",
            Some("The Matrix Reloaded"),
            Some(2003),
            "movie",
            "tmdb",
        );
        assert!(
            reloaded > first,
            "second matrix movie should outrank first movie: {reloaded} <= {first}"
        );
        assert!(
            reloaded >= 0.88,
            "second matrix movie should auto-apply: {reloaded}"
        );

        let revolutions_context = MetadataSearchContext {
            media_item_id: 18,
            media_type: "movie".to_string(),
            title: "黑客帝国3".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["00016.m2ts".to_string()],
            folder_names: vec!["Movies\\黑客帝国系列\\黑客帝国3".to_string()],
        };
        let first = score_candidate(
            &revolutions_context,
            "黑客帝国",
            Some("The Matrix"),
            Some(1999),
            "movie",
            "tmdb",
        );
        let revolutions = score_candidate(
            &revolutions_context,
            "黑客帝国3：矩阵革命",
            Some("The Matrix Revolutions"),
            Some(2003),
            "movie",
            "tmdb",
        );
        assert!(
            revolutions > first,
            "third matrix movie should outrank first movie: {revolutions} <= {first}"
        );
        assert!(
            revolutions >= 0.88,
            "third matrix movie should auto-apply: {revolutions}"
        );
    }

    #[test]
    fn confidence_penalizes_series_candidates_with_only_season_word_match() {
        let context = MetadataSearchContext {
            media_item_id: 23,
            media_type: "series".to_string(),
            title: "Gen V Season 1".to_string(),
            original_title: None,
            year: None,
            season: Some(1),
            file_names: vec!["Gen.V.S01E01.mkv".to_string()],
            folder_names: vec!["剧集\\Gen V\\Season 1".to_string()],
        };
        let correct = score_candidate(&context, "Gen V", None, Some(2023), "series", "tmdb");
        let wrong = score_candidate(
            &context,
            "Big Lex Baddie Collection:Season 1 Miami",
            None,
            Some(2023),
            "series",
            "tmdb",
        );

        assert!(
            correct > wrong,
            "Gen V should outrank unrelated title with matching season word: {correct} <= {wrong}"
        );
        assert!(
            wrong < 0.88,
            "unrelated season-word match should not auto-apply: {wrong}"
        );
    }

    #[test]
    fn confidence_treats_unmarked_remote_title_as_first_movie() {
        let ghost_context = MetadataSearchContext {
            media_item_id: 15,
            media_type: "movie".to_string(),
            title: "CHINESE GHOST STORY 1".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["Ghost.Story.1.m2ts".to_string()],
            folder_names: vec![
                "Movies\\[A Chinese Ghost Story Series]\\CHINESE_GHOST_STORY_1".to_string(),
            ],
        };
        let first = score_candidate(
            &ghost_context,
            "A Chinese Ghost Story",
            None,
            Some(1987),
            "movie",
            "tmdb",
        );
        let second = score_candidate(
            &ghost_context,
            "A Chinese Ghost Story II",
            None,
            Some(1990),
            "movie",
            "tmdb",
        );

        assert!(
            first >= 0.88,
            "first movie without a remote part marker should stay auto-apply eligible: {first}"
        );
        assert!(
            first > second,
            "first movie should outrank marked sequels: {first} <= {second}"
        );
    }

    #[test]
    fn movie_part_marker_ignores_video_extension_digits() {
        assert_eq!(movie_part_marker("倩女幽魂1.m2ts"), Some(1));
        assert_eq!(movie_part_marker("Movie.1080p.x265.mkv"), None);
        assert_eq!(movie_part_marker("00016.m2ts"), None);
    }

    #[test]
    fn candidate_sort_prefers_earlier_same_title_when_confidence_ties() {
        let original = MetadataCandidateDto {
            id: None,
            media_item_id: 1,
            provider: "tmdb".to_string(),
            external_id: "30421".to_string(),
            media_type: "movie".to_string(),
            title: "A Chinese Ghost Story".to_string(),
            original_title: None,
            year: Some(1987),
            overview: None,
            rating: None,
            countries: None,
            genres: None,
            duration_ms: None,
            poster_url: None,
            backdrop_url: None,
            cached_poster_path: None,
            cached_backdrop_path: None,
            extra_backdrop_urls: Vec::new(),
            confidence: 0.99,
            status: "candidate".to_string(),
            failure_reason: None,
        };
        let mut remake = original.clone();
        remake.external_id = "70530".to_string();
        remake.year = Some(2011);

        let mut candidates = vec![remake, original.clone()];
        dedupe_and_sort_candidates(&context(), &mut candidates);

        assert_eq!(candidates[0].external_id, original.external_id);
    }

    #[test]
    fn original_title_file_match_breaks_translated_title_ties() {
        let context = MetadataSearchContext {
            media_item_id: 32,
            media_type: "movie".to_string(),
            title: "奇迹 意大利".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["Le.meraviglie.mkv".to_string()],
            folder_names: vec!["电影\\欧洲\\奇迹-意大利".to_string()],
        };
        let italian = score_candidate(
            &context,
            "奇迹",
            Some("Le meraviglie"),
            Some(2014),
            "movie",
            "tmdb",
        );
        let hong_kong =
            score_candidate(&context, "奇迹", Some("奇蹟"), Some(1989), "movie", "tmdb");

        assert!(
            italian > hong_kong,
            "Italian original-title match should outrank same translated title: {italian} <= {hong_kong}"
        );
    }

    #[test]
    fn local_hints_prefer_italian_wonders_over_same_chinese_title() {
        let context = MetadataSearchContext {
            media_item_id: 32,
            media_type: "movie".to_string(),
            title: "奇迹 意大利".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["Le.meraviglie.mkv".to_string()],
            folder_names: vec!["电影\\欧洲\\奇迹-意大利".to_string()],
        };
        let italian = candidate_local_hint_score(
            &context,
            "奇迹",
            Some("Le meraviglie"),
            Some("Germany,Italy,Switzerland"),
        );
        let hong_kong =
            candidate_local_hint_score(&context, "奇迹", Some("奇蹟"), Some("Hong Kong"));

        assert!(
            italian > hong_kong + 0.20,
            "Italian local hint should beat Hong Kong same-title candidate: {italian} <= {hong_kong}"
        );
    }

    #[test]
    fn local_hints_prefer_korean_new_world_over_english_title_match() {
        let context = MetadataSearchContext {
            media_item_id: 47,
            media_type: "movie".to_string(),
            title: "新世界".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["A New World.m2ts".to_string()],
            folder_names: vec!["电影\\韩国\\新世界".to_string()],
        };
        let korean =
            candidate_local_hint_score(&context, "新世界", Some("신세계"), Some("South Korea"));
        let english = candidate_local_hint_score(
            &context,
            "新世界",
            Some("The New World"),
            Some("United States of America,United Kingdom"),
        );

        assert!(
            korean > english + 0.08,
            "Korean country hint should break the translated-title tie: {korean} <= {english}"
        );
    }

    #[test]
    fn local_hints_mark_departures_with_cjk_folder_for_repair() {
        let context = MetadataSearchContext {
            media_item_id: 27,
            media_type: "movie".to_string(),
            title: "Departures".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["Departures.m2ts".to_string()],
            folder_names: vec!["电影\\韩国\\入殓师".to_string()],
        };
        let accepted = MetadataCandidateDto {
            id: Some(1),
            media_item_id: 27,
            provider: "tmdb".to_string(),
            external_id: "1427653".to_string(),
            media_type: "movie".to_string(),
            title: "Departures".to_string(),
            original_title: Some("Departures".to_string()),
            year: Some(2026),
            overview: None,
            rating: None,
            countries: Some("United Kingdom".to_string()),
            genres: None,
            duration_ms: None,
            poster_url: None,
            backdrop_url: None,
            cached_poster_path: None,
            cached_backdrop_path: None,
            extra_backdrop_urls: Vec::new(),
            confidence: 0.99,
            status: "accepted".to_string(),
            failure_reason: None,
        };

        assert!(accepted_match_needs_local_hint_repair(
            &context,
            &accepted,
            &[accepted.clone()]
        ));
    }

    #[test]
    fn movie_part_marker_keeps_leading_numbers_as_title_words() {
        assert_eq!(movie_part_marker("12.Angry.Men.m2ts"), None);
        assert_eq!(movie_part_marker("12怒汉"), None);
        assert_eq!(movie_part_marker("A.Better.Tomorrow.II.ts"), Some(2));
        assert_eq!(movie_part_marker("英雄本色3：夕阳之歌.mkv"), Some(3));
        assert_eq!(movie_part_marker("黑客帝国2：重装上阵"), Some(2));
        assert_eq!(movie_part_marker("黑客帝国3：矩阵革命"), Some(3));
    }

    #[test]
    fn tmdb_adjustment_penalizes_tv_movie_when_local_media_is_movie() {
        let context = MetadataSearchContext {
            media_item_id: 15,
            media_type: "movie".to_string(),
            title: "12 Angry Men".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["12.Angry.Men.m2ts".to_string()],
            folder_names: vec!["Movies\\12怒汉".to_string()],
        };
        let theatrical = serde_json::json!({
            "vote_count": 12000,
            "popularity": 35.0,
            "runtime": 97,
            "genres": [{ "id": 18, "name": "Drama" }]
        });
        let tv_movie = serde_json::json!({
            "vote_count": 900,
            "popularity": 10.0,
            "runtime": 117,
            "genres": [{ "id": 10770, "name": "TV Movie" }]
        });
        let base = score_candidate(&context, "12 Angry Men", None, None, "movie", "tmdb");
        let theatrical_score = adjust_tmdb_confidence(
            &theatrical,
            "movie",
            true,
            Some(97 * 60_000),
            base,
            &context,
        );
        let tv_movie_score =
            adjust_tmdb_confidence(&tv_movie, "movie", true, Some(117 * 60_000), base, &context);
        assert!(
            theatrical_score > tv_movie_score,
            "theatrical classic should outrank TV movie remake: {theatrical_score} <= {tv_movie_score}"
        );
    }

    #[test]
    fn title_similarity_handles_chinese_and_year_noise() {
        assert!(string_similarity("流浪地球.2019", "流浪地球") > 0.85);
        assert!(string_similarity("三体", "流浪地球") < 0.5);
    }

    #[test]
    fn confidence_prefers_same_title_year_and_type() {
        let score = score_candidate(&context(), "流浪地球", None, Some(2019), "movie", "tmdb");
        let weak = score_candidate(&context(), "流浪地球2", None, Some(2023), "series", "tmdb");
        assert!(score > 0.9);
        assert!(weak < score);
    }

    #[test]
    fn tmdb_normalization_reads_detail_payload() {
        let provider = TmdbProvider {
            api_key: Some("key".to_string()),
            proxy_url: None,
            language: "zh-CN".to_string(),
            max_search_queries: 8,
        };
        let raw =
            serde_json::json!({ "id": 535167, "title": "流浪地球", "_local_media_type": "movie" });
        let detail = serde_json::json!({
            "id": 535167,
            "title": "流浪地球",
            "original_title": "The Wandering Earth",
            "release_date": "2019-02-05",
            "overview": "太阳即将毁灭。",
            "vote_average": 7.9,
            "poster_path": "/poster.jpg",
            "backdrop_path": "/backdrop.jpg",
            "images": { "backdrops": [{ "file_path": "/backdrop.jpg" }, { "file_path": "/still-a.jpg" }, { "file_path": "/still-b.jpg" }] },
            "genres": [{ "name": "科幻" }],
            "production_countries": [{ "name": "中国" }]
        });
        let candidate = provider.normalize_result(&context(), &raw, &detail, "movie");
        assert_eq!(candidate.title, "流浪地球");
        assert_eq!(candidate.year, Some(2019));
        assert_eq!(candidate.genres.as_deref(), Some("科幻"));
        assert_eq!(
            candidate.poster_url.as_deref(),
            Some("https://image.tmdb.org/t/p/w500/poster.jpg")
        );
        assert_eq!(candidate.extra_backdrop_urls.len(), 2);
        assert!(candidate
            .extra_backdrop_urls
            .iter()
            .any(|url| url.ends_with("still-a.jpg")));
    }

    #[test]
    #[ignore]
    fn live_tmdb_search_returns_runtime_and_poster() {
        let context = MetadataSearchContext {
            media_item_id: 701,
            media_type: "movie".to_string(),
            title: "七武士".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["七武士.mkv".to_string()],
            folder_names: vec!["电影\\日本\\七武士".to_string()],
        };
        let candidates = search_all_candidates(
            &context,
            &MetadataSearchOptions {
                tmdb_api_key: env::var("LOCAL_CINEMA_TMDB_API_KEY").ok(),
                bangumi_token: None,
                metadata_proxy_url: None,
                language: "zh-CN".to_string(),
                max_search_queries: 8,
                max_detail_candidates: 16,
            },
        )
        .expect("live tmdb search should succeed");
        let best = candidates.first().expect("live tmdb candidate");
        assert_eq!(best.provider, "tmdb");
        assert!(best.duration_ms.unwrap_or_default() > 0);
        assert!(best.poster_url.is_some());
        assert!(best.backdrop_url.is_some());
    }

    #[test]
    #[ignore]
    fn live_tmdb_prefers_1957_twelve_angry_men() {
        let context = MetadataSearchContext {
            media_item_id: 705,
            media_type: "movie".to_string(),
            title: "12怒汉".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["12.Angry.Men.m2ts".to_string()],
            folder_names: vec!["电影\\英美\\12怒汉".to_string()],
        };
        let candidates = search_all_candidates(
            &context,
            &MetadataSearchOptions {
                tmdb_api_key: env::var("LOCAL_CINEMA_TMDB_API_KEY").ok(),
                bangumi_token: None,
                metadata_proxy_url: None,
                language: "zh-CN".to_string(),
                max_search_queries: 6,
                max_detail_candidates: 6,
            },
        )
        .expect("live tmdb search should succeed");
        let best = candidates.first().expect("live tmdb candidate");
        assert_eq!(best.provider, "tmdb");
        assert_eq!(best.external_id, "389");
        assert_eq!(best.year, Some(1957));
        assert!(best.poster_url.is_some());
        assert!(best.backdrop_url.is_some() || !best.extra_backdrop_urls.is_empty());
    }

    #[test]
    #[ignore]
    fn live_tmdb_artwork_cache_downloads_poster_and_backdrop_bytes() {
        let context = MetadataSearchContext {
            media_item_id: 704,
            media_type: "movie".to_string(),
            title: "七武士".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["七武士.mkv".to_string()],
            folder_names: vec!["电影\\日本\\七武士".to_string()],
        };
        let candidates = search_all_candidates(
            &context,
            &MetadataSearchOptions {
                tmdb_api_key: env::var("LOCAL_CINEMA_TMDB_API_KEY").ok(),
                bangumi_token: None,
                metadata_proxy_url: None,
                language: "zh-CN".to_string(),
                max_search_queries: 8,
                max_detail_candidates: 16,
            },
        )
        .expect("live tmdb search should succeed");
        let best = candidates.first().expect("live tmdb candidate");
        let poster_url = best.poster_url.as_ref().expect("live tmdb poster url");
        let backdrop_url = best.backdrop_url.as_ref().expect("live tmdb backdrop url");
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let cache_dir = env::temp_dir().join(format!("local-cinema-live-artwork-{nonce}"));
        let cached_path = cache_remote_artwork(
            &cache_dir,
            &ArtworkCacheRequest {
                url: poster_url.clone(),
                provider: best.provider.clone(),
                external_id: best.external_id.clone(),
                kind: "poster".to_string(),
            },
        )
        .expect("live tmdb poster cache should succeed");
        let poster_metadata = fs::metadata(&cached_path).expect("cached poster file metadata");
        assert!(poster_metadata.len() > 1024);
        let cached_backdrop_path = cache_remote_artwork(
            &cache_dir,
            &ArtworkCacheRequest {
                url: backdrop_url.clone(),
                provider: best.provider.clone(),
                external_id: best.external_id.clone(),
                kind: "backdrop".to_string(),
            },
        )
        .expect("live tmdb backdrop cache should succeed");
        let backdrop_metadata =
            fs::metadata(&cached_backdrop_path).expect("cached backdrop file metadata");
        assert!(backdrop_metadata.len() > 1024);
        let _ = fs::remove_dir_all(cache_dir);
    }

    #[test]
    #[ignore]
    fn live_bangumi_artwork_cache_downloads_cover_bytes() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let cache_dir = env::temp_dir().join(format!("local-cinema-live-bangumi-artwork-{nonce}"));
        let cached_path = cache_remote_artwork(
            &cache_dir,
            &ArtworkCacheRequest {
                url: "https://lain.bgm.tv/pic/cover/l/e2/e7/328609_2EHLJ.jpg".to_string(),
                provider: "bangumi".to_string(),
                external_id: "328609".to_string(),
                kind: "poster".to_string(),
            },
        )
        .expect("live bangumi cover cache should succeed");
        let poster_metadata = fs::metadata(&cached_path).expect("cached bangumi poster metadata");
        assert!(poster_metadata.len() > 1024);
        let _ = fs::remove_dir_all(cache_dir);
    }

    #[test]
    #[ignore]
    fn live_tmdb_search_uses_folder_and_cleaned_queries() {
        let options = MetadataSearchOptions {
            tmdb_api_key: env::var("LOCAL_CINEMA_TMDB_API_KEY").ok(),
            bangumi_token: None,
            metadata_proxy_url: None,
            language: "zh-CN".to_string(),
            max_search_queries: 8,
            max_detail_candidates: 16,
        };
        let hero_context = MetadataSearchContext {
            media_item_id: 702,
            media_type: "movie".to_string(),
            title: "A Better Tomorrow".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["A Better Tomorrow.ts".to_string()],
            folder_names: vec!["电影\\中国\\英雄本色系列\\A Better Tomorrow".to_string()],
        };
        let hero_candidates =
            search_all_candidates(&hero_context, &options).expect("hero tmdb search");
        assert!(hero_candidates
            .iter()
            .any(|candidate| candidate.title.contains("英雄本色")));

        let city_context = MetadataSearchContext {
            media_item_id: 703,
            media_type: "movie".to_string(),
            title: "上帝之城 巴西".to_string(),
            original_title: None,
            year: None,
            season: None,
            file_names: vec!["00008.m2ts".to_string()],
            folder_names: vec!["电影\\其他\\上帝之城-巴西".to_string()],
        };
        let city_candidates =
            search_all_candidates(&city_context, &options).expect("city tmdb search");
        assert!(city_candidates
            .iter()
            .any(|candidate| candidate.title == "上帝之城"));
    }

    #[test]
    #[ignore]
    fn live_tmdb_prefers_movie_sequel_part_matches() {
        let options = MetadataSearchOptions {
            tmdb_api_key: env::var("LOCAL_CINEMA_TMDB_API_KEY").ok(),
            bangumi_token: None,
            metadata_proxy_url: None,
            language: "zh-CN".to_string(),
            max_search_queries: 6,
            max_detail_candidates: 6,
        };
        let cases = [
            (
                "A Better Tomorrow",
                "A Better Tomorrow.ts",
                "电影\\中国\\英雄本色系列\\A Better Tomorrow",
                "11471",
            ),
            (
                "A Better Tomorrow II",
                "A Better Tomorrow II.ts",
                "电影\\中国\\英雄本色系列\\A Better Tomorrow II",
                "18305",
            ),
            (
                "A Better Tomorrow III",
                "A Better Tomorrow III.ts",
                "电影\\中国\\英雄本色系列\\A Better Tomorrow III",
                "41244",
            ),
            (
                "CHINESE GHOST STORY",
                "CHINESE_GHOST_STORY.m2ts",
                "电影\\一周想看\\[倩女幽魂系列]\\CHINESE_GHOST_STORY",
                "30421",
            ),
            (
                "CHINESE GHOST STORY 1",
                "倩女幽魂1.m2ts",
                "电影\\一周想看\\[倩女幽魂系列]\\CHINESE_GHOST_STORY_1",
                "30421",
            ),
            (
                "CHINESE GHOST STORY 2",
                "倩女幽魂2.m2ts",
                "电影\\一周想看\\[倩女幽魂系列]\\CHINESE_GHOST_STORY_2",
                "9050",
            ),
            (
                "CHINESE GHOST STORY 3",
                "倩女幽魂3.m2ts",
                "电影\\一周想看\\[倩女幽魂系列]\\CHINESE_GHOST_STORY_3",
                "9048",
            ),
        ];
        for (index, (title, file_name, folder_name, expected_id)) in cases.into_iter().enumerate() {
            let context = MetadataSearchContext {
                media_item_id: 720 + index as i64,
                media_type: "movie".to_string(),
                title: title.to_string(),
                original_title: None,
                year: None,
                season: None,
                file_names: vec![file_name.to_string()],
                folder_names: vec![folder_name.to_string()],
            };
            let candidates = search_all_candidates(&context, &options)
                .unwrap_or_else(|error| panic!("live tmdb search failed for {title}: {error}"));
            let best = candidates
                .first()
                .unwrap_or_else(|| panic!("missing live tmdb candidate for {title}"));
            assert_eq!(
                best.external_id, expected_id,
                "{title} should prefer {expected_id}, got {} {} {}",
                best.external_id, best.title, best.confidence
            );
            assert!(best.poster_url.is_some(), "{title} missing poster url");
            assert!(best.backdrop_url.is_some(), "{title} missing backdrop url");
        }
    }

    #[test]
    #[ignore]
    fn live_tmdb_prefers_matrix_trilogy_part_matches() {
        let options = MetadataSearchOptions {
            tmdb_api_key: env::var("LOCAL_CINEMA_TMDB_API_KEY").ok(),
            bangumi_token: None,
            metadata_proxy_url: None,
            language: "zh-CN".to_string(),
            max_search_queries: 6,
            max_detail_candidates: 6,
        };
        let cases = [
            (
                "黑客帝国1",
                "The.Matrix.mkv",
                "电影\\英美\\黑客帝国系列\\黑客帝国1",
                "603",
            ),
            (
                "黑客帝国2",
                "The.Matrix.Reloaded.mkv",
                "电影\\英美\\黑客帝国系列\\黑客帝国2",
                "604",
            ),
            (
                "黑客帝国3",
                "00016.m2ts",
                "电影\\英美\\黑客帝国系列\\黑客帝国3",
                "605",
            ),
        ];
        for (index, (title, file_name, folder_name, expected_id)) in cases.into_iter().enumerate() {
            let context = MetadataSearchContext {
                media_item_id: 740 + index as i64,
                media_type: "movie".to_string(),
                title: title.to_string(),
                original_title: None,
                year: None,
                season: None,
                file_names: vec![file_name.to_string()],
                folder_names: vec![folder_name.to_string()],
            };
            let candidates = search_all_candidates(&context, &options)
                .unwrap_or_else(|error| panic!("live tmdb search failed for {title}: {error}"));
            let best = candidates
                .first()
                .unwrap_or_else(|| panic!("missing live tmdb candidate for {title}"));
            assert_eq!(
                best.external_id, expected_id,
                "{title} should prefer {expected_id}, got {} {} {}",
                best.external_id, best.title, best.confidence
            );
            assert!(best.poster_url.is_some(), "{title} missing poster url");
            assert!(best.backdrop_url.is_some(), "{title} missing backdrop url");
        }
    }

    #[test]
    #[ignore]
    fn live_tmdb_finds_peaky_blinders_later_season_without_year_filter() {
        let options = MetadataSearchOptions {
            tmdb_api_key: env::var("LOCAL_CINEMA_TMDB_API_KEY").ok(),
            bangumi_token: None,
            metadata_proxy_url: None,
            language: "zh-CN".to_string(),
            max_search_queries: 6,
            max_detail_candidates: 6,
        };
        let context = MetadataSearchContext {
            media_item_id: 19,
            media_type: "series".to_string(),
            title: "Peaky Blinders Season 3".to_string(),
            original_title: None,
            year: Some(2016),
            season: Some(3),
            file_names: vec!["Peaky.Blinders.S03E01.mkv".to_string()],
            folder_names: vec!["Peaky.Blinders\\Peaky.Blinders.S03".to_string()],
        };
        let candidates = search_all_candidates(&context, &options)
            .unwrap_or_else(|error| panic!("live tmdb search failed: {error}"));
        let best = candidates.first().expect("missing peaky candidate");
        assert_eq!(best.provider, "tmdb");
        assert_eq!(best.external_id, "60574");
        assert!(
            best.poster_url.is_some(),
            "peaky season candidate missing poster"
        );
    }

    #[test]
    #[ignore]
    fn live_tmdb_proxy_prefers_gen_v_seasons() {
        let proxy_url = env::var("LOCAL_CINEMA_METADATA_PROXY_URL").unwrap_or_else(|_| {
            "https://filmloft-metadata-proxy.filmloft-peter.workers.dev".to_string()
        });
        let options = MetadataSearchOptions {
            tmdb_api_key: None,
            bangumi_token: None,
            metadata_proxy_url: Some(proxy_url),
            language: "zh-CN".to_string(),
            max_search_queries: 8,
            max_detail_candidates: 6,
        };
        let cases = [
            (
                "Gen V Season 1",
                1,
                "Gen.V.S01E01.mkv",
                "剧集\\Gen V\\Season 1",
            ),
            (
                "Gen V Season 2",
                2,
                "Gen.V.S02E01.mkv",
                "剧集\\Gen V\\Season 2",
            ),
        ];
        for (index, (title, season, file_name, folder_name)) in cases.into_iter().enumerate() {
            let context = MetadataSearchContext {
                media_item_id: 760 + index as i64,
                media_type: "series".to_string(),
                title: title.to_string(),
                original_title: None,
                year: None,
                season: Some(season),
                file_names: vec![file_name.to_string()],
                folder_names: vec![folder_name.to_string()],
            };
            let candidates = search_all_candidates(&context, &options)
                .unwrap_or_else(|error| panic!("live tmdb search failed for {title}: {error}"));
            let best = candidates
                .first()
                .unwrap_or_else(|| panic!("missing live tmdb candidate for {title}"));
            assert_eq!(
                best.external_id, "205715",
                "{title} should match Gen V, got {} {} {}",
                best.external_id, best.title, best.confidence
            );
            assert!(best.poster_url.is_some(), "{title} missing poster url");
            assert!(
                best.backdrop_url.is_some() || !best.extra_backdrop_urls.is_empty(),
                "{title} missing backdrop url"
            );
        }
    }

    #[test]
    #[ignore]
    fn live_bangumi_prefers_dangers_in_my_heart_second_season() {
        let options = MetadataSearchOptions {
            tmdb_api_key: None,
            bangumi_token: env::var("LOCAL_CINEMA_BANGUMI_TOKEN").ok(),
            metadata_proxy_url: None,
            language: "zh-CN".to_string(),
            max_search_queries: 6,
            max_detail_candidates: 6,
        };
        let context = MetadataSearchContext {
            media_item_id: 43,
            media_type: "anime".to_string(),
            title: "我心里危险的东西".to_string(),
            original_title: Some("僕の心のヤバイやつ".to_string()),
            year: Some(2024),
            season: Some(2),
            file_names: vec!["Boku.no.Kokoro.no.Yabai.Yatsu.S02E01.mkv".to_string()],
            folder_names: vec!["我心里危险的东西\\S02".to_string()],
        };
        let candidates = search_all_candidates(&context, &options)
            .unwrap_or_else(|error| panic!("live bangumi search failed: {error}"));
        let best = candidates.first().expect("missing bangumi candidate");
        assert_eq!(best.provider, "bangumi");
        assert_eq!(best.external_id, "441795");
        assert!(
            best.poster_url.is_some(),
            "season two candidate missing poster"
        );
    }

    #[test]
    fn bangumi_normalization_reads_chinese_title_tags_and_rating() {
        let provider = BangumiProvider {
            token: None,
            proxy_url: None,
        };
        let raw = serde_json::json!({ "id": 265, "name": "Cowboy Bebop", "name_cn": "星际牛仔" });
        let detail = serde_json::json!({
            "id": 265,
            "name": "Cowboy Bebop",
            "name_cn": "星际牛仔",
            "date": "1998-04-03",
            "summary": "赏金猎人的故事。",
            "rating": { "score": 8.9 },
            "tags": [{ "name": "科幻" }, { "name": "原创" }],
            "images": { "large": "https://lain.bgm.tv/pic/cover/l/test.jpg" }
        });
        let candidate = provider.normalize_result(&context(), &raw, &detail, "anime");
        assert_eq!(candidate.title, "星际牛仔");
        assert_eq!(candidate.year, Some(1998));
        assert_eq!(candidate.genres.as_deref(), Some("科幻,原创"));
        assert_eq!(candidate.rating, Some(8.9));
    }
}
