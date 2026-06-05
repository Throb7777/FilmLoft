mod db;
mod local_metadata;
mod metadata;
mod scanner;

use db::{
    AppState, FileWatchStateDto, FolderEntryDto, ManagementItemDto, MediaItemDto, MediaSourceDto,
    PersonalSectionsDto,
};
use scanner::MediaFile;
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, LogicalSize, Manager, Size, State, WindowEvent,
};

const METADATA_MAX_TRANSIENT_ATTEMPTS: i64 = 3;
const AUTOMATIC_BACKDROP_CACHE_LIMIT: usize = 5;

#[derive(Debug)]
struct ExitBehaviorState {
    behavior: Mutex<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayerCandidate {
    id: String,
    label: String,
    path: String,
    exists: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryMaintenanceReport {
    scanned_sources: i64,
    skipped_sources: i64,
    failed_sources: i64,
    files_found: i64,
    changed: bool,
    last_error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CacheInfoDto {
    app_data_dir: String,
    database_path: String,
    database_bytes: u64,
    artwork_cache_dir: String,
    artwork_bytes: u64,
    artwork_files: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AutoMetadataReport {
    checked_items: i64,
    candidate_items: i64,
    applied_items: i64,
    skipped_items: i64,
    failed_items: i64,
    changed: bool,
    last_error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataQueueReport {
    queued_items: i64,
    pending_items: i64,
    running_items: i64,
    completed_items: i64,
    failed_items: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataJobRunReport {
    ran: bool,
    media_item_id: Option<i64>,
    updated_item: Option<MediaItemDto>,
    candidate_items: i64,
    applied_items: i64,
    failed_items: i64,
    changed: bool,
    pending_items: i64,
    last_error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataWorkerStatus {
    running: bool,
    cancel_requested: bool,
    total_items: i64,
    completed_items: i64,
    deferred_items: i64,
    failed_items: i64,
    applied_items: i64,
    candidate_items: i64,
    changed_items: i64,
    pending_items: i64,
    last_error: Option<String>,
}

#[tauri::command]
fn maintain_media_library(
    max_source_age_ms: Option<i64>,
    force: Option<bool>,
    state: State<'_, AppState>,
) -> Result<LibraryMaintenanceReport, String> {
    let max_source_age_ms = max_source_age_ms
        .unwrap_or(6 * 60 * 60 * 1000)
        .clamp(60_000, 7 * 24 * 60 * 60 * 1000);
    let maintenance_changes = state.with_connection(|connection| {
        let repaired = db::repair_existing_local_hint_matches(connection)?;
        let cleared_backdrops = db::clear_loose_bangumi_backdrops(connection)?;
        Ok(repaired + cleared_backdrops)
    })?;
    let now = current_ms();
    let sources = state.with_connection(|connection| db::list_media_sources(connection))?;

    let mut scanned_sources = 0_i64;
    let mut skipped_sources = 0_i64;
    let mut failed_sources = 0_i64;
    let mut files_found = 0_i64;
    let mut last_error = None;

    for source in sources {
        if !force.unwrap_or(false) && now.saturating_sub(source.updated_at_ms) < max_source_age_ms {
            skipped_sources += 1;
            continue;
        }

        let root_path = PathBuf::from(&source.path);
        match scanner::scan_video_files(root_path.clone()) {
            Ok(files) => {
                files_found += files.len() as i64;
                state.with_connection(|connection| {
                    db::save_scan_results(connection, &root_path, &files)
                })?;
                scanned_sources += 1;
            }
            Err(error) => {
                failed_sources += 1;
                last_error = Some(error);
            }
        }
    }

    Ok(LibraryMaintenanceReport {
        scanned_sources,
        skipped_sources,
        failed_sources,
        files_found,
        changed: scanned_sources > 0 || maintenance_changes > 0,
        last_error,
    })
}

#[tauri::command]
fn auto_match_media_library(
    limit: Option<i64>,
    min_confidence: Option<f64>,
    tmdb_api_key: Option<String>,
    bangumi_token: Option<String>,
    language: Option<String>,
    state: State<'_, AppState>,
) -> Result<AutoMetadataReport, String> {
    let limit = limit.unwrap_or(2).clamp(1, 5);
    let min_confidence = min_confidence.unwrap_or(0.88).clamp(0.5, 0.99);
    let retry_after_ms = 7 * 24 * 60 * 60 * 1000;
    let contexts = state.with_connection(|connection| {
        db::list_auto_metadata_contexts(connection, limit, retry_after_ms)
    })?;
    let options = metadata::MetadataSearchOptions {
        tmdb_api_key,
        bangumi_token,
        metadata_proxy_url: None,
        language: language.unwrap_or_else(|| "zh-CN".to_string()),
        max_search_queries: 3,
        max_detail_candidates: 4,
    };

    let mut checked_items = 0_i64;
    let mut candidate_items = 0_i64;
    let mut applied_items = 0_i64;
    let mut skipped_items = 0_i64;
    let mut failed_items = 0_i64;
    let mut last_error = None;

    for context in contexts {
        checked_items += 1;
        let mut candidates = match metadata::search_all_candidates(&context, &options) {
            Ok(candidates) => candidates,
            Err(error) => {
                failed_items += 1;
                let _ = state.with_connection(|connection| {
                    db::record_metadata_scan_state(
                        connection,
                        context.media_item_id,
                        "failed",
                        0,
                        Some(&error),
                    )
                });
                last_error = Some(error);
                continue;
            }
        };
        enrich_candidate_backdrops_for_candidates(&mut candidates, &context, &options);

        if candidates.is_empty() {
            skipped_items += 1;
            state.with_connection(|connection| {
                db::record_metadata_scan_state(connection, context.media_item_id, "empty", 0, None)
            })?;
            continue;
        }
        candidate_items += 1;

        state.with_connection(|connection| {
            db::replace_metadata_candidates(connection, context.media_item_id, &candidates)
        })?;

        if !should_auto_apply_candidate(&candidates, min_confidence) {
            skipped_items += 1;
            state.with_connection(|connection| {
                db::record_metadata_scan_state(
                    connection,
                    context.media_item_id,
                    "candidates",
                    candidates.len() as i64,
                    None,
                )
            })?;
            continue;
        }

        let best_candidate_id = state.with_connection(|connection| {
            db::best_metadata_candidate_id(connection, context.media_item_id)
        })?;

        if let Some(metadata_match_id) = best_candidate_id {
            state.with_connection(|connection| {
                db::apply_metadata_match_automatic(connection, metadata_match_id)
            })?;
            state.with_connection(|connection| {
                db::record_metadata_scan_state(
                    connection,
                    context.media_item_id,
                    "applied",
                    candidates.len() as i64,
                    None,
                )
            })?;
            applied_items += 1;
        } else {
            skipped_items += 1;
            state.with_connection(|connection| {
                db::record_metadata_scan_state(
                    connection,
                    context.media_item_id,
                    "skipped",
                    candidates.len() as i64,
                    None,
                )
            })?;
        }
    }

    Ok(AutoMetadataReport {
        checked_items,
        candidate_items,
        applied_items,
        skipped_items,
        failed_items,
        changed: applied_items > 0 || candidate_items > 0,
        last_error,
    })
}

#[tauri::command]
fn enqueue_metadata_jobs(
    limit: Option<i64>,
    priority: Option<i64>,
    state: State<'_, AppState>,
) -> Result<MetadataQueueReport, String> {
    let retry_after_ms = 7 * 24 * 60 * 60 * 1000;
    let queued_items = state.with_connection(|connection| {
        let primary = db::enqueue_metadata_jobs(
            connection,
            limit.unwrap_or(200).clamp(1, 500),
            priority.unwrap_or(0),
            retry_after_ms,
        )?;
        let repair = db::enqueue_missing_artwork_metadata_jobs(
            connection,
            limit.unwrap_or(200).clamp(1, 500),
            priority.unwrap_or(0) + 1,
        )?;
        Ok::<i64, String>(primary + repair)
    })?;
    let (pending_items, running_items, completed_items, failed_items) =
        state.with_connection(db::metadata_job_counts)?;
    Ok(MetadataQueueReport {
        queued_items,
        pending_items,
        running_items,
        completed_items,
        failed_items,
    })
}

#[tauri::command]
fn run_next_metadata_job(
    min_confidence: Option<f64>,
    tmdb_api_key: Option<String>,
    bangumi_token: Option<String>,
    language: Option<String>,
    state: State<'_, AppState>,
) -> Result<MetadataJobRunReport, String> {
    run_metadata_job_once(
        &state,
        min_confidence,
        tmdb_api_key,
        bangumi_token,
        language,
        None,
    )
}

fn run_metadata_job_once(
    state: &AppState,
    min_confidence: Option<f64>,
    tmdb_api_key: Option<String>,
    bangumi_token: Option<String>,
    language: Option<String>,
    artwork_cache_dir: Option<&Path>,
) -> Result<MetadataJobRunReport, String> {
    let min_confidence = min_confidence.unwrap_or(0.88).clamp(0.5, 0.99);
    let Some(job) = state.with_connection(db::take_next_metadata_job)? else {
        let (pending_items, _, _, _) = state.with_connection(db::metadata_job_counts)?;
        return Ok(MetadataJobRunReport {
            ran: false,
            media_item_id: None,
            updated_item: None,
            candidate_items: 0,
            applied_items: 0,
            failed_items: 0,
            changed: false,
            pending_items,
            last_error: None,
        });
    };
    let context = state.with_connection(|connection| {
        db::get_metadata_search_context(connection, job.media_item_id)
    })?;
    let options = metadata::MetadataSearchOptions {
        tmdb_api_key,
        bangumi_token,
        metadata_proxy_url: None,
        language: language.unwrap_or_else(|| "zh-CN".to_string()),
        max_search_queries: 6,
        max_detail_candidates: 6,
    };

    let mut report = MetadataJobRunReport {
        ran: true,
        media_item_id: Some(job.media_item_id),
        updated_item: None,
        candidate_items: 0,
        applied_items: 0,
        failed_items: 0,
        changed: false,
        pending_items: 0,
        last_error: None,
    };

    if let Some(cache_dir) = artwork_cache_dir {
        if let Some(mut accepted_candidate) =
            accepted_candidate_needing_artwork(state, job.media_item_id)?
        {
            enrich_candidate_backdrops(&mut accepted_candidate, &context, &options);
            let require_poster = accepted_candidate.poster_url.is_some()
                && !state.with_connection(|connection| {
                    db::selected_artwork_exists(connection, job.media_item_id, "poster")
                })?;
            match cache_candidate_artwork(
                state,
                cache_dir,
                accepted_candidate.id.unwrap_or_default(),
                &accepted_candidate,
                require_poster,
            ) {
                Ok(cached_count) if cached_count > 0 => {
                    let metadata_match_id = accepted_candidate.id.unwrap_or_default();
                    let updated_item = state.with_connection(|connection| {
                        db::apply_metadata_match_automatic(connection, metadata_match_id)
                    })?;
                    report.updated_item = Some(updated_item);
                    report.applied_items = 1;
                    report.changed = true;
                    state.with_connection(|connection| {
                        db::record_metadata_scan_state(
                            connection,
                            job.media_item_id,
                            "applied",
                            1,
                            None,
                        )?;
                        db::finish_metadata_job(connection, job.id, "completed", None)
                    })?;
                    let (pending_items, _, _, _) =
                        state.with_connection(db::metadata_job_counts)?;
                    report.pending_items = pending_items;
                    return Ok(report);
                }
                Ok(_) => {}
                Err(error) => {
                    report.last_error = Some(error.clone());
                    let next_attempt_count = job.attempt_count + 1;
                    state.with_connection(|connection| {
                        db::record_metadata_scan_state(
                            connection,
                            job.media_item_id,
                            "deferred",
                            1,
                            Some(&error),
                        )?;
                        if is_transient_metadata_error(&error)
                            && next_attempt_count < METADATA_MAX_TRANSIENT_ATTEMPTS
                        {
                            db::defer_metadata_job(
                                connection,
                                job.id,
                                metadata_retry_delay_ms(&error),
                                Some(&error),
                            )
                        } else {
                            report.failed_items = 1;
                            db::finish_metadata_job(connection, job.id, "failed", Some(&error))
                        }
                    })?;
                    let (pending_items, _, _, _) =
                        state.with_connection(db::metadata_job_counts)?;
                    report.pending_items = pending_items;
                    return Ok(report);
                }
            }
        }
    }

    let mut candidates = match metadata::search_all_candidates(&context, &options) {
        Ok(candidates) => candidates,
        Err(error) => {
            report.last_error = Some(error.clone());
            let next_attempt_count = job.attempt_count + 1;
            if is_transient_metadata_error(&error)
                && next_attempt_count < METADATA_MAX_TRANSIENT_ATTEMPTS
            {
                state.with_connection(|connection| {
                    db::record_metadata_scan_state(
                        connection,
                        job.media_item_id,
                        "deferred",
                        0,
                        Some(&error),
                    )?;
                    db::defer_metadata_job(
                        connection,
                        job.id,
                        metadata_retry_delay_ms(&error),
                        Some(&error),
                    )
                })?;
            } else {
                report.failed_items = 1;
                state.with_connection(|connection| {
                    db::record_metadata_scan_state(
                        connection,
                        job.media_item_id,
                        "failed",
                        0,
                        Some(&error),
                    )?;
                    db::finish_metadata_job(connection, job.id, "failed", Some(&error))
                })?;
            }
            let (pending_items, _, _, _) = state.with_connection(db::metadata_job_counts)?;
            report.pending_items = pending_items;
            return Ok(report);
        }
    };
    enrich_candidate_backdrops_for_candidates(&mut candidates, &context, &options);

    if candidates.is_empty() {
        let error = "No metadata candidates found.".to_string();
        report.last_error = Some(error.clone());
        report.failed_items = 1;
        state.with_connection(|connection| {
            db::record_metadata_scan_state(
                connection,
                job.media_item_id,
                "empty",
                0,
                Some(&error),
            )?;
            db::finish_metadata_job(connection, job.id, "failed", Some(&error))
        })?;
    } else {
        report.candidate_items = 1;
        report.changed = true;
        state.with_connection(|connection| {
            db::replace_metadata_candidates(connection, job.media_item_id, &candidates)
        })?;
        let best_candidate_id = state.with_connection(|connection| {
            db::best_metadata_candidate_id(connection, job.media_item_id)
        })?;
        if let (Some(cache_dir), Some(metadata_match_id)) = (artwork_cache_dir, best_candidate_id) {
            let best_candidate = state.with_connection(|connection| {
                db::get_metadata_candidate_by_id(connection, metadata_match_id)
            })?;
            match cache_candidate_artwork(
                state,
                cache_dir,
                metadata_match_id,
                &best_candidate,
                true,
            ) {
                Ok(cached_count) => {
                    if cached_count > 0 {
                        report.changed = true;
                    }
                }
                Err(error) => {
                    report.last_error = Some(error.clone());
                    state.with_connection(|connection| {
                        db::record_metadata_scan_state(
                            connection,
                            job.media_item_id,
                            "deferred",
                            candidates.len() as i64,
                            Some(&error),
                        )?;
                        db::defer_metadata_job(
                            connection,
                            job.id,
                            metadata_retry_delay_ms(&error),
                            Some(&error),
                        )
                    })?;
                    let (pending_items, _, _, _) =
                        state.with_connection(db::metadata_job_counts)?;
                    report.pending_items = pending_items;
                    return Ok(report);
                }
            }
        }
        if should_auto_apply_candidate(&candidates, min_confidence) {
            if let Some(metadata_match_id) = best_candidate_id {
                let updated_item = state.with_connection(|connection| {
                    db::apply_metadata_match_automatic(connection, metadata_match_id)
                })?;
                report.updated_item = Some(updated_item);
                report.applied_items = 1;
                state.with_connection(|connection| {
                    db::record_metadata_scan_state(
                        connection,
                        job.media_item_id,
                        "applied",
                        candidates.len() as i64,
                        None,
                    )?;
                    db::finish_metadata_job(connection, job.id, "completed", None)
                })?;
            } else {
                state.with_connection(|connection| {
                    db::record_metadata_scan_state(
                        connection,
                        job.media_item_id,
                        "skipped",
                        candidates.len() as i64,
                        None,
                    )?;
                    db::finish_metadata_job(connection, job.id, "completed", None)
                })?;
            }
        } else {
            state.with_connection(|connection| {
                db::record_metadata_scan_state(
                    connection,
                    job.media_item_id,
                    "candidates",
                    candidates.len() as i64,
                    None,
                )?;
                db::finish_metadata_job(connection, job.id, "completed", None)
            })?;
        }
    }
    let (pending_items, _, _, _) = state.with_connection(db::metadata_job_counts)?;
    report.pending_items = pending_items;
    Ok(report)
}

fn accepted_candidate_needing_artwork(
    state: &AppState,
    media_item_id: i64,
) -> Result<Option<metadata::MetadataCandidateDto>, String> {
    state.with_connection(|connection| {
        let accepted = db::list_metadata_matches(connection, media_item_id)?
            .into_iter()
            .find(|candidate| candidate.status == "accepted");
        let Some(candidate) = accepted else {
            return Ok(None);
        };
        let missing_poster = candidate.poster_url.is_some()
            && !db::selected_artwork_exists(connection, media_item_id, "poster")?;
        let can_auto_select_backdrop = candidate.provider == "tmdb"
            && (candidate.backdrop_url.is_some()
                || candidate.cached_backdrop_path.is_some()
                || !candidate.extra_backdrop_urls.is_empty());
        let missing_backdrop = can_auto_select_backdrop
            && !db::selected_artwork_exists(connection, media_item_id, "backdrop")?;
        if missing_poster || missing_backdrop {
            Ok(Some(candidate))
        } else {
            Ok(None)
        }
    })
}

fn enrich_candidate_backdrops_for_candidates(
    candidates: &mut [metadata::MetadataCandidateDto],
    context: &metadata::MetadataSearchContext,
    options: &metadata::MetadataSearchOptions,
) {
    for candidate in candidates.iter_mut().take(3) {
        enrich_candidate_backdrops(candidate, context, options);
    }
}

fn enrich_candidate_backdrops(
    candidate: &mut metadata::MetadataCandidateDto,
    context: &metadata::MetadataSearchContext,
    options: &metadata::MetadataSearchOptions,
) {
    if matches!(candidate.media_type.as_str(), "series" | "anime")
        && context.season.unwrap_or_default() > 0
        && candidate.provider == "tmdb"
    {
        if let Ok(Some(poster_url)) = metadata::search_tmdb_season_poster_url(
            options,
            &candidate.external_id,
            context.season.unwrap_or_default(),
        ) {
            candidate.poster_url = Some(poster_url);
        }
    }
    if candidate.backdrop_url.is_some() || !candidate.extra_backdrop_urls.is_empty() {
        return;
    }
    if candidate.provider != "tmdb" {
        return;
    }
    let Ok(urls) = metadata::search_tmdb_backdrop_urls(
        context,
        options,
        &candidate.title,
        candidate.original_title.as_deref(),
        candidate.year,
        AUTOMATIC_BACKDROP_CACHE_LIMIT,
    ) else {
        return;
    };
    for url in urls {
        if candidate.backdrop_url.is_none() {
            candidate.backdrop_url = Some(url);
        } else if !candidate
            .extra_backdrop_urls
            .iter()
            .any(|existing| existing == &url)
        {
            candidate.extra_backdrop_urls.push(url);
        }
    }
}

fn is_transient_metadata_error(error: &str) -> bool {
    let lower = error.to_lowercase();
    lower.contains("metadata_timeout")
        || lower.contains("metadata_network_failed")
        || lower.contains("metadata_provider_failed")
        || lower.contains("metadata_rate_limited")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("connection")
}

fn metadata_retry_delay_ms(error: &str) -> i64 {
    let lower = error.to_lowercase();
    if lower.contains("metadata_rate_limited") || lower.contains("429") {
        30 * 60 * 1000
    } else if lower.contains("metadata_timeout") || lower.contains("timeout") {
        10 * 60 * 1000
    } else {
        15 * 60 * 1000
    }
}

fn keep_running_metadata_worker(worker: &mut db::MetadataWorkerState) -> bool {
    if !worker.running {
        return false;
    }
    worker.cancel_requested = false;
    true
}

#[tauri::command]
fn start_metadata_worker(
    limit: Option<i64>,
    priority: Option<i64>,
    min_confidence: Option<f64>,
    tmdb_api_key: Option<String>,
    bangumi_token: Option<String>,
    language: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<MetadataWorkerStatus, String> {
    if state.with_metadata_worker(keep_running_metadata_worker)? {
        return metadata_worker_status(state);
    }

    let retry_after_ms = 7 * 24 * 60 * 60 * 1000;
    state.with_connection(|connection| {
        db::reset_running_metadata_jobs(connection)?;
        db::clear_loose_bangumi_backdrops(connection)?;
        db::enqueue_metadata_jobs(
            connection,
            limit.unwrap_or(200).clamp(1, 500),
            priority.unwrap_or(0),
            retry_after_ms,
        )?;
        db::enqueue_missing_artwork_metadata_jobs(
            connection,
            limit.unwrap_or(200).clamp(1, 500),
            priority.unwrap_or(0) + 1,
        )
    })?;
    let (pending_items, running_items, _completed_items, failed_items, deferred_items) =
        state.with_connection(db::metadata_job_progress_counts)?;
    let total_items = pending_items + running_items + failed_items + deferred_items;

    state.with_metadata_worker(|worker| {
        worker.running = pending_items > 0;
        worker.cancel_requested = false;
        worker.total_items = total_items;
        worker.completed_items = 0;
        worker.deferred_items = deferred_items;
        worker.failed_items = failed_items;
        worker.applied_items = 0;
        worker.candidate_items = 0;
        worker.changed_items = 0;
        worker.last_error = None;
    })?;

    if pending_items > 0 {
        let app_handle = app.clone();
        thread::spawn(move || {
            let artwork_cache_dir = app_handle
                .path()
                .app_data_dir()
                .ok()
                .map(metadata::default_artwork_cache_dir);
            let app_state = app_handle.state::<AppState>();
            loop {
                let should_stop = app_state
                    .with_metadata_worker(|worker| worker.cancel_requested)
                    .unwrap_or(true);
                if should_stop {
                    break;
                }

                match run_metadata_job_once(
                    &app_state,
                    min_confidence,
                    tmdb_api_key.clone(),
                    bangumi_token.clone(),
                    language.clone(),
                    artwork_cache_dir.as_deref(),
                ) {
                    Ok(report) => {
                        let _ = app_state.with_metadata_worker(|worker| {
                            if report.ran {
                                worker.completed_items += 1;
                                if report.failed_items > 0 {
                                    worker.failed_items += report.failed_items;
                                } else if report
                                    .last_error
                                    .as_deref()
                                    .is_some_and(is_transient_metadata_error)
                                {
                                    worker.deferred_items += 1;
                                }
                                worker.applied_items += report.applied_items;
                                worker.candidate_items += report.candidate_items;
                                if report.changed {
                                    worker.changed_items += 1;
                                }
                                worker.last_error = report.last_error.clone();
                            }
                        });
                        if !report.ran {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = app_state.with_metadata_worker(|worker| {
                            worker.failed_items += 1;
                            worker.last_error = Some(error);
                        });
                        break;
                    }
                }

                thread::sleep(Duration::from_millis(80));
            }
            let _ = app_state.with_metadata_worker(|worker| {
                worker.running = false;
            });
        });
    }

    metadata_worker_status(state)
}

#[tauri::command]
fn cancel_metadata_worker(state: State<'_, AppState>) -> Result<MetadataWorkerStatus, String> {
    state.with_metadata_worker(|worker| {
        worker.cancel_requested = true;
    })?;
    metadata_worker_status(state)
}

#[tauri::command]
fn metadata_worker_status(state: State<'_, AppState>) -> Result<MetadataWorkerStatus, String> {
    let (queued_items, running_items, _completed_items, failed_items, deferred_items) =
        state.with_connection(db::metadata_job_progress_counts)?;
    let snapshot = state.with_metadata_worker(|worker| worker.clone())?;
    let active_total =
        queued_items + running_items + failed_items + deferred_items + snapshot.completed_items;
    let total_items = snapshot.total_items.max(active_total);
    Ok(MetadataWorkerStatus {
        running: snapshot.running || running_items > 0,
        cancel_requested: snapshot.cancel_requested,
        total_items,
        completed_items: snapshot.completed_items,
        deferred_items,
        failed_items,
        applied_items: snapshot.applied_items,
        candidate_items: snapshot.candidate_items,
        changed_items: snapshot.changed_items,
        pending_items: queued_items + running_items,
        last_error: snapshot.last_error,
    })
}

#[tauri::command]
fn ignore_metadata_match(metadata_match_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    state.with_connection(|connection| db::ignore_metadata_match(connection, metadata_match_id))
}

fn cache_candidate_artwork(
    state: &AppState,
    cache_dir: &Path,
    metadata_match_id: i64,
    candidate: &metadata::MetadataCandidateDto,
    require_primary_poster: bool,
) -> Result<i64, String> {
    let mut cached_count = 0_i64;
    let mut errors = Vec::new();
    if let Some(url) = candidate.poster_url.as_deref() {
        match cache_automatic_artwork_kind(
            state,
            cache_dir,
            metadata_match_id,
            candidate,
            "poster",
            url,
            true,
        ) {
            Ok(()) => cached_count += 1,
            Err(error) => {
                if require_primary_poster {
                    return Err(error);
                }
                errors.push(error);
            }
        }
    }
    let mut backdrop_urls = Vec::new();
    if let Some(url) = candidate.backdrop_url.as_deref() {
        if candidate.provider == "tmdb" || !url.contains("image.tmdb.org") {
            backdrop_urls.push(url);
        }
    }
    for url in &candidate.extra_backdrop_urls {
        if backdrop_urls.len() >= AUTOMATIC_BACKDROP_CACHE_LIMIT {
            break;
        }
        if candidate.provider != "tmdb" && url.contains("image.tmdb.org") {
            continue;
        }
        if !backdrop_urls.iter().any(|existing| *existing == url) {
            backdrop_urls.push(url.as_str());
        }
    }
    for (index, url) in backdrop_urls.into_iter().enumerate() {
        match cache_automatic_artwork_kind(
            state,
            cache_dir,
            metadata_match_id,
            candidate,
            "backdrop",
            url,
            index == 0,
        ) {
            Ok(()) => cached_count += 1,
            Err(error) => errors.push(error),
        }
    }
    if cached_count == 0
        && (candidate.poster_url.is_some()
            || candidate.backdrop_url.is_some()
            || !candidate.extra_backdrop_urls.is_empty())
    {
        return Err(errors
            .into_iter()
            .next()
            .unwrap_or_else(|| "Artwork cache failed.".to_string()));
    }
    Ok(cached_count)
}

fn cache_automatic_artwork_kind(
    state: &AppState,
    cache_dir: &Path,
    metadata_match_id: i64,
    candidate: &metadata::MetadataCandidateDto,
    kind: &str,
    url: &str,
    selected: bool,
) -> Result<(), String> {
    let request = metadata::ArtworkCacheRequest {
        url: url.to_string(),
        provider: candidate.provider.clone(),
        external_id: candidate.external_id.clone(),
        kind: kind.to_string(),
    };
    let local_path = metadata::cache_remote_artwork(cache_dir, &request)?;
    if selected {
        state.with_connection(|connection| {
            db::update_metadata_match_cached_artwork(
                connection,
                metadata_match_id,
                kind,
                &local_path,
            )
        })?;
    } else if candidate.media_item_id > 0 {
        state.with_connection(|connection| {
            db::insert_artwork_asset(
                connection,
                candidate.media_item_id,
                kind,
                candidate.provider.as_str(),
                &local_path,
                false,
            )
        })?;
    }
    Ok(())
}

fn should_auto_apply_candidate(
    candidates: &[metadata::MetadataCandidateDto],
    min_confidence: f64,
) -> bool {
    let Some(best) = candidates.first() else {
        return false;
    };
    if best.confidence >= min_confidence {
        return true;
    }
    let second_confidence = candidates
        .get(1)
        .map(|candidate| candidate.confidence)
        .unwrap_or(0.0);
    best.confidence >= 0.78 && best.confidence - second_confidence >= 0.16
}

#[tauri::command]
fn apply_window_mode(mode: String, app_handle: AppHandle) -> Result<(), String> {
    let window = app_handle
        .get_webview_window("main")
        .ok_or_else(|| "Main window is not available.".to_string())?;
    match mode.as_str() {
        "fullscreen" => {
            window
                .set_decorations(true)
                .map_err(|error| error.to_string())?;
            window
                .set_fullscreen(true)
                .map_err(|error| error.to_string())?;
        }
        "windowed" => {
            window
                .set_fullscreen(false)
                .map_err(|error| error.to_string())?;
            window
                .set_decorations(true)
                .map_err(|error| error.to_string())?;
            let _ = window.unmaximize();
            let _ = window.set_size(Size::Logical(LogicalSize {
                width: 1280.0,
                height: 800.0,
            }));
            let _ = window.center();
        }
        "borderless" => {
            window
                .set_fullscreen(false)
                .map_err(|error| error.to_string())?;
            window
                .set_decorations(false)
                .map_err(|error| error.to_string())?;
            window.maximize().map_err(|error| error.to_string())?;
        }
        _ => return Err("Unknown window mode.".to_string()),
    }
    Ok(())
}

fn power_command_for_action(action: &str) -> Option<(&'static str, Vec<&'static str>)> {
    match action {
        "shutdown" => Some(("shutdown.exe", vec!["/s", "/t", "0"])),
        "sleep" => Some((
            "rundll32.exe",
            vec!["powrprof.dll,SetSuspendState", "0,1,0"],
        )),
        _ => None,
    }
}

#[tauri::command]
fn system_power_action(action: String, app_handle: AppHandle) -> Result<(), String> {
    if action == "exit" {
        app_handle.exit(0);
        return Ok(());
    }
    let (program, args) = power_command_for_action(action.as_str())
        .ok_or_else(|| "Unknown power action.".to_string())?;
    Command::new(program)
        .args(args)
        .spawn()
        .map_err(|error| format!("Failed to run power action: {error}"))?;
    Ok(())
}

#[tauri::command]
fn set_exit_behavior(behavior: String, state: State<'_, ExitBehaviorState>) -> Result<(), String> {
    let normalized = normalize_exit_behavior(&behavior);
    let mut current = state
        .behavior
        .lock()
        .map_err(|_| "Exit behavior state is unavailable".to_string())?;
    *current = normalized.to_string();
    Ok(())
}

#[tauri::command]
fn minimize_to_tray(app_handle: AppHandle) -> Result<(), String> {
    hide_main_window_to_tray(&app_handle)
}

#[tauri::command]
fn exit_application(app_handle: AppHandle) -> Result<(), String> {
    app_handle.exit(0);
    Ok(())
}

#[tauri::command]
fn cache_info(app: AppHandle) -> Result<CacheInfoDto, String> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&app_data_dir).map_err(|error| error.to_string())?;
    let database_path = app_data_dir.join("library.sqlite3");
    let artwork_cache_dir = metadata::default_artwork_cache_dir(app_data_dir.clone());
    let (artwork_bytes, artwork_files) = directory_size_and_file_count(&artwork_cache_dir)?;
    let database_bytes = fs::metadata(&database_path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    Ok(CacheInfoDto {
        app_data_dir: app_data_dir.to_string_lossy().to_string(),
        database_path: database_path.to_string_lossy().to_string(),
        database_bytes,
        artwork_cache_dir: artwork_cache_dir.to_string_lossy().to_string(),
        artwork_bytes,
        artwork_files,
    })
}

#[tauri::command]
fn open_cache_directory(app: AppHandle) -> Result<(), String> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&app_data_dir).map_err(|error| error.to_string())?;
    Command::new("explorer.exe")
        .arg(app_data_dir)
        .spawn()
        .map_err(|error| format!("Open cache directory failed: {error}"))?;
    Ok(())
}

#[tauri::command]
fn clear_artwork_cache(app: AppHandle, state: State<'_, AppState>) -> Result<CacheInfoDto, String> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&app_data_dir).map_err(|error| error.to_string())?;
    let artwork_cache_dir = metadata::default_artwork_cache_dir(app_data_dir.clone());
    let app_data_root = fs::canonicalize(&app_data_dir).map_err(|error| error.to_string())?;
    if artwork_cache_dir.exists() {
        let resolved_cache_dir =
            fs::canonicalize(&artwork_cache_dir).map_err(|error| error.to_string())?;
        if !resolved_cache_dir.starts_with(&app_data_root) {
            return Err("Artwork cache path is outside app data.".to_string());
        }
        fs::remove_dir_all(&resolved_cache_dir).map_err(|error| error.to_string())?;
    }
    fs::create_dir_all(&artwork_cache_dir).map_err(|error| error.to_string())?;
    let cache_prefix = artwork_cache_dir.to_string_lossy().to_string();
    let like_pattern = format!("{cache_prefix}%");
    state.with_connection(|connection| {
        connection
            .execute("DELETE FROM artwork WHERE path LIKE ?1", [&like_pattern])
            .map(|_| ())
            .map_err(|error| error.to_string())
    })?;
    cache_info(app)
}

fn directory_size_and_file_count(path: &Path) -> Result<(u64, u64), String> {
    if !path.exists() {
        return Ok((0, 0));
    }
    let mut bytes = 0_u64;
    let mut files = 0_u64;
    for entry in fs::read_dir(path).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let metadata = entry.metadata().map_err(|error| error.to_string())?;
        if metadata.is_dir() {
            let (child_bytes, child_files) = directory_size_and_file_count(&entry.path())?;
            bytes = bytes.saturating_add(child_bytes);
            files = files.saturating_add(child_files);
        } else {
            bytes = bytes.saturating_add(metadata.len());
            files = files.saturating_add(1);
        }
    }
    Ok((bytes, files))
}

fn current_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or_default()
}

#[tauri::command]
fn scan_videos(root: String, state: State<'_, AppState>) -> Result<Vec<MediaFile>, String> {
    let root_path = PathBuf::from(root);
    let results = scanner::scan_video_files(root_path.clone())?;

    state.with_connection(|connection| db::save_scan_results(connection, &root_path, &results))?;

    Ok(results)
}

#[tauri::command]
fn scan_media_roots(
    roots: Vec<String>,
    state: State<'_, AppState>,
) -> Result<Vec<MediaFile>, String> {
    let mut all_results = Vec::new();

    for root in roots {
        let root_path = PathBuf::from(root);
        let results = scanner::scan_video_files(root_path.clone())?;
        state.with_connection(|connection| {
            db::save_scan_results(connection, &root_path, &results)
        })?;
        all_results.extend(results);
    }

    all_results.sort_by(|a, b| {
        a.group_title
            .cmp(&b.group_title)
            .then(a.season.cmp(&b.season))
            .then(a.episode.cmp(&b.episode))
            .then(a.title.cmp(&b.title))
    });
    Ok(all_results)
}

#[tauri::command]
fn list_media_sources(state: State<'_, AppState>) -> Result<Vec<MediaSourceDto>, String> {
    state.with_connection(|connection| db::list_media_sources(connection))
}

#[tauri::command]
fn list_media_files(state: State<'_, AppState>) -> Result<Vec<MediaFile>, String> {
    state.with_connection(|connection| db::list_media_files(connection))
}

#[tauri::command]
fn list_media_files_for_item(
    media_item_id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<MediaFile>, String> {
    state.with_connection(|connection| db::list_media_files_for_item(connection, media_item_id))
}

#[tauri::command]
fn list_media_items(state: State<'_, AppState>) -> Result<Vec<MediaItemDto>, String> {
    state.with_connection(|connection| db::list_media_items(connection))
}

#[tauri::command]
fn get_media_item(media_item_id: i64, state: State<'_, AppState>) -> Result<MediaItemDto, String> {
    state.with_connection(|connection| db::get_media_item(connection, media_item_id))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn list_media_items_filtered(
    query: Option<String>,
    media_type: Option<String>,
    genre: Option<String>,
    country: Option<String>,
    year: Option<i64>,
    sort: Option<String>,
    only_favorites: Option<bool>,
    high_rated: Option<bool>,
    limit: Option<i64>,
    state: State<'_, AppState>,
) -> Result<Vec<MediaItemDto>, String> {
    state.with_connection(|connection| {
        db::list_media_items_filtered(
            connection,
            query,
            media_type,
            genre,
            country,
            year,
            sort,
            only_favorites,
            high_rated,
            limit,
        )
    })
}

#[tauri::command]
fn list_media_folders(state: State<'_, AppState>) -> Result<Vec<FolderEntryDto>, String> {
    state.with_connection(|connection| db::list_media_folders(connection))
}

#[tauri::command]
fn list_media_files_in_folder(
    folder_path: String,
    state: State<'_, AppState>,
) -> Result<Vec<MediaFile>, String> {
    state.with_connection(|connection| db::list_media_files_in_folder(connection, folder_path))
}

#[tauri::command]
fn search_metadata_candidates(
    media_item_id: i64,
    tmdb_api_key: Option<String>,
    bangumi_token: Option<String>,
    language: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<metadata::MetadataCandidateDto>, String> {
    let context = state
        .with_connection(|connection| db::get_metadata_search_context(connection, media_item_id))?;
    let options = metadata::MetadataSearchOptions {
        tmdb_api_key,
        bangumi_token,
        metadata_proxy_url: None,
        language: language.unwrap_or_else(|| "zh-CN".to_string()),
        max_search_queries: 6,
        max_detail_candidates: 6,
    };
    let mut candidates = metadata::search_all_candidates(&context, &options)?;
    enrich_candidate_backdrops_for_candidates(&mut candidates, &context, &options);
    state.with_connection(|connection| {
        db::replace_metadata_candidates(connection, media_item_id, &candidates)
    })?;
    let matches =
        state.with_connection(|connection| db::list_metadata_matches(connection, media_item_id))?;
    Ok(matches
        .into_iter()
        .filter(|candidate| candidate.status == "candidate")
        .take(6)
        .collect())
}

#[tauri::command]
fn list_metadata_matches(
    media_item_id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<metadata::MetadataCandidateDto>, String> {
    state.with_connection(|connection| db::list_metadata_matches(connection, media_item_id))
}

#[tauri::command]
fn list_artwork_assets_for_item(
    media_item_id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<db::ArtworkAssetDto>, String> {
    state.with_connection(|connection| db::list_artwork_assets_for_item(connection, media_item_id))
}

#[tauri::command]
fn list_related_season_items(
    media_item_id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<MediaItemDto>, String> {
    state.with_connection(|connection| db::list_related_season_items(connection, media_item_id))
}

#[tauri::command]
fn metadata_runtime_config() -> metadata::MetadataRuntimeConfigDto {
    metadata::runtime_config()
}

#[tauri::command]
fn cache_metadata_artwork(
    metadata_match_id: i64,
    url: String,
    provider: String,
    external_id: String,
    kind: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    if url.trim().is_empty() {
        return Err("Missing artwork URL to cache.".to_string());
    }
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    let cache_dir = metadata::default_artwork_cache_dir(app_data_dir);
    let local_path = metadata::cache_remote_artwork(
        &cache_dir,
        &metadata::ArtworkCacheRequest {
            url,
            provider,
            external_id,
            kind: kind.clone(),
        },
    )?;
    state.with_connection(|connection| {
        db::update_metadata_match_cached_artwork(connection, metadata_match_id, &kind, &local_path)
    })?;
    Ok(local_path)
}
#[tauri::command]
fn list_management_items(
    query: Option<String>,
    status: Option<String>,
    media_type: Option<String>,
    limit: Option<i64>,
    state: State<'_, AppState>,
) -> Result<Vec<ManagementItemDto>, String> {
    state.with_connection(|connection| {
        db::list_management_items(connection, query, status, media_type, limit)
    })
}

#[tauri::command]
fn apply_metadata_match(
    metadata_match_id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<MediaItemDto, String> {
    let candidate = state.with_connection(|connection| {
        db::get_metadata_candidate_by_id(connection, metadata_match_id)
    })?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    let cache_dir = metadata::default_artwork_cache_dir(app_data_dir);
    cache_candidate_artwork(&state, &cache_dir, metadata_match_id, &candidate, true)?;
    state.with_connection(|connection| db::apply_metadata_match(connection, metadata_match_id))
}

#[tauri::command]
fn apply_metadata_matches(
    metadata_match_ids: Vec<i64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<MediaItemDto>, String> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    let cache_dir = metadata::default_artwork_cache_dir(app_data_dir);
    let mut applied = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for metadata_match_id in metadata_match_ids {
        if metadata_match_id <= 0 || !seen.insert(metadata_match_id) {
            continue;
        }
        let candidate = state.with_connection(|connection| {
            db::get_metadata_candidate_by_id(connection, metadata_match_id)
        })?;
        cache_candidate_artwork(&state, &cache_dir, metadata_match_id, &candidate, true)?;
        let updated = state.with_connection(|connection| {
            db::apply_metadata_match(connection, metadata_match_id)
        })?;
        applied.push(updated);
    }
    Ok(applied)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn update_media_item_manual(
    media_item_id: i64,
    media_type: String,
    title: String,
    original_title: Option<String>,
    year: Option<i64>,
    overview: Option<String>,
    rating: Option<f64>,
    countries: Option<String>,
    genres: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    state: State<'_, AppState>,
) -> Result<MediaItemDto, String> {
    state.with_connection(|connection| {
        db::update_media_item_manual(
            connection,
            media_item_id,
            media_type,
            title,
            original_title,
            year,
            overview,
            rating,
            countries,
            genres,
            poster_path,
            backdrop_path,
        )
    })
}

#[tauri::command]
fn set_media_item_type(
    media_item_id: i64,
    media_type: String,
    state: State<'_, AppState>,
) -> Result<MediaItemDto, String> {
    state.with_connection(|connection| {
        db::set_media_item_type(connection, media_item_id, media_type)
    })
}

#[tauri::command]
fn set_metadata_match_status(
    metadata_match_id: i64,
    status: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.with_connection(|connection| {
        db::set_metadata_match_status(connection, metadata_match_id, status)
    })
}

#[tauri::command]
fn restore_automatic_artwork(
    media_item_id: i64,
    kind: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.with_connection(|connection| {
        db::restore_automatic_artwork(connection, media_item_id, kind)
    })
}

#[tauri::command]
fn merge_media_items(
    source_item_id: i64,
    target_item_id: i64,
    state: State<'_, AppState>,
) -> Result<MediaItemDto, String> {
    state.with_connection(|connection| {
        db::merge_media_items(connection, source_item_id, target_item_id)
    })
}

#[tauri::command]
fn split_media_file_to_new_item(
    media_file_path: String,
    state: State<'_, AppState>,
) -> Result<MediaItemDto, String> {
    state
        .with_connection(|connection| db::split_media_file_to_new_item(connection, media_file_path))
}

#[tauri::command]
fn ignore_media_file(media_file_path: String, state: State<'_, AppState>) -> Result<(), String> {
    state.with_connection(|connection| db::ignore_media_file(connection, media_file_path))
}
#[tauri::command]
fn list_personal_sections(state: State<'_, AppState>) -> Result<PersonalSectionsDto, String> {
    state.with_connection(|connection| db::list_personal_sections(connection))
}

#[tauri::command]
fn set_favorite(
    media_item_id: i64,
    favorite: bool,
    state: State<'_, AppState>,
) -> Result<MediaItemDto, String> {
    state.with_connection(|connection| db::set_favorite(connection, media_item_id, favorite))
}

#[tauri::command]
fn set_user_rating(
    media_item_id: i64,
    rating: Option<f64>,
    state: State<'_, AppState>,
) -> Result<MediaItemDto, String> {
    state.with_connection(|connection| db::set_user_rating(connection, media_item_id, rating))
}

#[tauri::command]
fn set_watch_state(
    media_item_id: i64,
    media_file_path: Option<String>,
    watch_state: String,
    state: State<'_, AppState>,
) -> Result<MediaItemDto, String> {
    state.with_connection(|connection| {
        db::set_watch_state(connection, media_item_id, media_file_path, watch_state)
    })
}

#[tauri::command]
fn list_file_watch_states_for_item(
    media_item_id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<FileWatchStateDto>, String> {
    state.with_connection(|connection| {
        db::list_file_watch_states_for_item(connection, media_item_id)
    })
}
#[tauri::command]
fn detect_players() -> Vec<PlayerCandidate> {
    let candidates = [
        (
            "potplayer",
            "PotPlayer",
            r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
        ),
        (
            "potplayer",
            "PotPlayer",
            r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini.exe",
        ),
        (
            "potplayer",
            "PotPlayer",
            r"C:\Program Files (x86)\DAUM\PotPlayer\PotPlayerMini.exe",
        ),
        ("vlc", "VLC", r"C:\Program Files\VideoLAN\VLC\vlc.exe"),
        ("mpv", "mpv", r"C:\Program Files\mpv\mpv.exe"),
    ];

    candidates
        .into_iter()
        .map(|(id, label, path)| PlayerCandidate {
            id: id.to_string(),
            label: label.to_string(),
            path: path.to_string(),
            exists: Path::new(path).exists(),
        })
        .collect()
}

fn contains_fullscreen_arg(args: &[String]) -> bool {
    args.iter().any(|arg| {
        let normalized = arg.trim().to_ascii_lowercase();
        matches!(
            normalized.as_str(),
            "--fullscreen" | "--fs" | "-fs" | "/fullscreen" | "/full" | "/fs"
        )
    })
}

fn default_fullscreen_args(player_path: &str) -> Vec<&'static str> {
    let lower = player_path.to_ascii_lowercase();
    if lower.contains("vlc") {
        vec!["--fullscreen"]
    } else if lower.contains("mpv") {
        vec!["--fs"]
    } else if lower.contains("potplayer") {
        vec!["/new", "/play", "/fullscreen"]
    } else {
        vec!["/fullscreen"]
    }
}

fn is_potplayer_path(player_path: &str) -> bool {
    player_path.to_ascii_lowercase().contains("potplayer")
}

fn potplayer_fullscreen_script() -> &'static str {
    r#"
$ErrorActionPreference = 'SilentlyContinue'
$pidValue = [int]$env:LOCAL_CINEMA_PLAYER_PID
Start-Sleep -Milliseconds 1100
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class NativeWindowApi {
  public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
  [DllImport("user32.dll")] public static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint dwFlags);
  [DllImport("user32.dll")] public static extern bool GetMonitorInfo(IntPtr hMonitor, ref MONITORINFO lpmi);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern int GetWindowTextLength(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int count);
  public const uint MONITOR_DEFAULTTONEAREST = 2;
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct MONITORINFO {
    public int cbSize;
    public RECT rcMonitor;
    public RECT rcWork;
    public uint dwFlags;
  }
}
"@
$target = [IntPtr]::Zero
[NativeWindowApi]::EnumWindows({
  param($hwnd, $lparam)
  if (-not [NativeWindowApi]::IsWindowVisible($hwnd)) { return $true }
  $windowPid = 0
  [void][NativeWindowApi]::GetWindowThreadProcessId($hwnd, [ref]$windowPid)
  if ($windowPid -ne $pidValue) { return $true }
  $rect = New-Object NativeWindowApi+RECT
  if (-not [NativeWindowApi]::GetWindowRect($hwnd, [ref]$rect)) { return $true }
  if (($rect.Right - $rect.Left) -lt 320 -or ($rect.Bottom - $rect.Top) -lt 180) { return $true }
  $script:target = $hwnd
  return $false
}, [IntPtr]::Zero) | Out-Null
if ($target -eq [IntPtr]::Zero) { return }
$rect = New-Object NativeWindowApi+RECT
[void][NativeWindowApi]::GetWindowRect($target, [ref]$rect)
$monitor = [NativeWindowApi]::MonitorFromWindow($target, [NativeWindowApi]::MONITOR_DEFAULTTONEAREST)
$info = New-Object NativeWindowApi+MONITORINFO
$info.cbSize = [Runtime.InteropServices.Marshal]::SizeOf($info)
[void][NativeWindowApi]::GetMonitorInfo($monitor, [ref]$info)
$isFullscreen = $rect.Left -le ($info.rcMonitor.Left + 2) -and
  $rect.Top -le ($info.rcMonitor.Top + 2) -and
  $rect.Right -ge ($info.rcMonitor.Right - 2) -and
  $rect.Bottom -ge ($info.rcMonitor.Bottom - 2)
if (-not $isFullscreen) {
  [void][NativeWindowApi]::SetForegroundWindow($target)
  Start-Sleep -Milliseconds 180
  [System.Windows.Forms.SendKeys]::SendWait('%{ENTER}')
  Start-Sleep -Milliseconds 450
  [void][NativeWindowApi]::GetWindowRect($target, [ref]$rect)
  $isFullscreen = $rect.Left -le ($info.rcMonitor.Left + 2) -and
    $rect.Top -le ($info.rcMonitor.Top + 2) -and
    $rect.Right -ge ($info.rcMonitor.Right - 2) -and
    $rect.Bottom -ge ($info.rcMonitor.Bottom - 2)
  if (-not $isFullscreen) {
    [void][NativeWindowApi]::SetForegroundWindow($target)
    Start-Sleep -Milliseconds 120
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  }
}
"#
}

fn nudge_potplayer_fullscreen(process_id: u32) {
    let _ = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            potplayer_fullscreen_script(),
        ])
        .env("LOCAL_CINEMA_PLAYER_PID", process_id.to_string())
        .output();
}

fn build_launch_args(
    player_path: &str,
    video_path: &str,
    extra_args: Option<Vec<String>>,
) -> Vec<String> {
    let mut args = extra_args
        .unwrap_or_default()
        .into_iter()
        .filter(|arg| !arg.trim().is_empty())
        .collect::<Vec<_>>();

    let has_file_placeholder = args.iter().any(|arg| arg.contains("{file}"));
    if has_file_placeholder {
        let mut expanded = args
            .into_iter()
            .map(|arg| arg.replace("{file}", video_path))
            .filter(|arg| !arg.trim().is_empty())
            .collect::<Vec<_>>();
        if !contains_fullscreen_arg(&expanded) {
            expanded.extend(
                default_fullscreen_args(player_path)
                    .into_iter()
                    .map(ToOwned::to_owned),
            );
        }
        return expanded;
    }

    if is_potplayer_path(player_path) {
        let mut launch_args = vec![video_path.to_string()];
        launch_args.append(&mut args);
        if !contains_fullscreen_arg(&launch_args) {
            launch_args.extend(
                default_fullscreen_args(player_path)
                    .into_iter()
                    .map(ToOwned::to_owned),
            );
        }
        return launch_args;
    }

    if !contains_fullscreen_arg(&args) {
        args.extend(
            default_fullscreen_args(player_path)
                .into_iter()
                .map(ToOwned::to_owned),
        );
    }
    args.push(video_path.to_string());
    args
}

#[cfg(test)]
mod tests {
    use super::{
        accepted_candidate_needing_artwork, build_launch_args, cache_candidate_artwork,
        contains_fullscreen_arg, db, default_fullscreen_args, enrich_candidate_backdrops,
        keep_running_metadata_worker, metadata, power_command_for_action,
        should_auto_apply_candidate,
    };
    use rusqlite::{params, Connection};
    use std::{env, fs};

    #[test]
    fn detects_existing_fullscreen_arguments() {
        assert!(contains_fullscreen_arg(&["--fullscreen".to_string()]));
        assert!(contains_fullscreen_arg(&["/fullscreen".to_string()]));
        assert!(contains_fullscreen_arg(&["--fs".to_string()]));
        assert!(!contains_fullscreen_arg(&["--volume=80".to_string()]));
    }

    #[test]
    fn chooses_fullscreen_argument_for_known_players() {
        assert_eq!(
            default_fullscreen_args(r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe"),
            vec!["/new", "/play", "/fullscreen"]
        );
        assert_eq!(
            default_fullscreen_args(r"C:\Program Files\VideoLAN\VLC\vlc.exe"),
            vec!["--fullscreen"]
        );
        assert_eq!(
            default_fullscreen_args(r"C:\Program Files\mpv\mpv.exe"),
            vec!["--fs"]
        );
    }

    #[test]
    fn places_video_before_potplayer_fullscreen_args() {
        let args = build_launch_args(
            r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
            r"D:\Movies\Movie.mkv",
            None,
        );

        assert_eq!(
            args,
            vec![
                r"D:\Movies\Movie.mkv".to_string(),
                "/new".to_string(),
                "/play".to_string(),
                "/fullscreen".to_string()
            ]
        );
    }

    #[test]
    fn expands_user_file_placeholder_without_reordering() {
        let args = build_launch_args(
            r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
            r"D:\Movies\Movie.mkv",
            Some(vec![
                "/new".to_string(),
                "{file}".to_string(),
                "/fullscreen".to_string(),
            ]),
        );

        assert_eq!(
            args,
            vec![
                "/new".to_string(),
                r"D:\Movies\Movie.mkv".to_string(),
                "/fullscreen".to_string()
            ]
        );
    }

    #[test]
    fn potplayer_fullscreen_fallback_targets_process_and_sends_fullscreen_keys() {
        let script = super::potplayer_fullscreen_script();
        assert!(script.contains("LOCAL_CINEMA_PLAYER_PID"));
        assert!(script.contains("SendWait('%{ENTER}')"));
        assert!(script.contains("SendWait('{ENTER}')"));
        assert!(script.contains("rcMonitor"));
    }

    #[test]
    fn maps_system_power_actions_to_windows_commands() {
        assert_eq!(
            power_command_for_action("shutdown"),
            Some(("shutdown.exe", vec!["/s", "/t", "0"]))
        );
        assert_eq!(
            power_command_for_action("sleep"),
            Some((
                "rundll32.exe",
                vec!["powrprof.dll,SetSuspendState", "0,1,0"]
            ))
        );
        assert_eq!(power_command_for_action("exit"), None);
    }

    #[test]
    fn starting_worker_clears_cancel_request_when_already_running() {
        let mut worker = db::MetadataWorkerState {
            running: true,
            cancel_requested: true,
            ..Default::default()
        };

        assert!(keep_running_metadata_worker(&mut worker));
        assert!(!worker.cancel_requested);

        worker.running = false;
        worker.cancel_requested = true;
        assert!(!keep_running_metadata_worker(&mut worker));
        assert!(worker.cancel_requested);
    }

    #[test]
    fn auto_apply_uses_best_candidate_without_manual_acceptance() {
        let tmdb = metadata::MetadataCandidateDto {
            id: Some(1),
            media_item_id: 1,
            provider: "tmdb".to_string(),
            external_id: "100".to_string(),
            media_type: "movie".to_string(),
            title: "七武士".to_string(),
            original_title: None,
            year: Some(1954),
            overview: Some("overview".to_string()),
            rating: Some(8.6),
            countries: Some("日本".to_string()),
            genres: Some("剧情".to_string()),
            duration_ms: Some(12_420_000),
            poster_url: Some("https://image.tmdb.org/t/p/w500/a.jpg".to_string()),
            backdrop_url: None,
            cached_poster_path: None,
            cached_backdrop_path: None,
            extra_backdrop_urls: Vec::new(),
            confidence: 0.9,
            status: "candidate".to_string(),
            failure_reason: None,
        };
        let mut second = tmdb.clone();
        second.external_id = "101".to_string();
        second.confidence = 0.84;
        assert!(should_auto_apply_candidate(
            &[tmdb.clone(), second.clone()],
            0.88
        ));

        let bangumi = metadata::MetadataCandidateDto {
            id: Some(2),
            media_item_id: 2,
            provider: "bangumi".to_string(),
            external_id: "200".to_string(),
            media_type: "series".to_string(),
            title: "误匹配".to_string(),
            original_title: None,
            year: None,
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
            confidence: 0.96,
            status: "candidate".to_string(),
            failure_reason: None,
        };
        assert!(should_auto_apply_candidate(&[bangumi], 0.88));
        assert!(!should_auto_apply_candidate(&[], 0.88));
        let mut low_confidence = second;
        low_confidence.confidence = 0.47;
        assert!(!should_auto_apply_candidate(&[low_confidence], 0.88));

        let mut strong_margin = tmdb.clone();
        strong_margin.confidence = 0.82;
        let mut weak_runner_up = tmdb;
        weak_runner_up.confidence = 0.61;
        assert!(should_auto_apply_candidate(
            &[strong_margin, weak_runner_up],
            0.88
        ));
    }

    #[test]
    fn bangumi_candidates_do_not_use_loose_tmdb_backdrop_search() {
        let context = metadata::MetadataSearchContext {
            media_item_id: 42,
            media_type: "anime".to_string(),
            title: "我心里危险的东西 第二季".to_string(),
            original_title: Some("僕の心のヤバイやつ 第2期".to_string()),
            year: Some(2024),
            season: Some(2),
            file_names: vec!["S2 01.mkv".to_string()],
            folder_names: vec!["番剧\\我心里危险的东西 S1+S2".to_string()],
        };
        let options = metadata::MetadataSearchOptions {
            tmdb_api_key: None,
            bangumi_token: None,
            metadata_proxy_url: None,
            language: "zh-CN".to_string(),
            max_search_queries: 6,
            max_detail_candidates: 6,
        };
        let mut candidate = metadata::MetadataCandidateDto {
            id: Some(1),
            media_item_id: 42,
            provider: "bangumi".to_string(),
            external_id: "441795".to_string(),
            media_type: "anime".to_string(),
            title: "我心里危险的东西 第二季".to_string(),
            original_title: Some("僕の心のヤバイやつ 第2期".to_string()),
            year: Some(2024),
            overview: None,
            rating: Some(8.3),
            countries: Some("日本".to_string()),
            genres: None,
            duration_ms: None,
            poster_url: Some("https://lain.bgm.tv/pic/cover/l/ba/7e/441795_q6Sc3.jpg".to_string()),
            backdrop_url: None,
            cached_poster_path: None,
            cached_backdrop_path: None,
            extra_backdrop_urls: Vec::new(),
            confidence: 1.0,
            status: "accepted".to_string(),
            failure_reason: None,
        };

        enrich_candidate_backdrops(&mut candidate, &context, &options);

        assert!(candidate.backdrop_url.is_none());
        assert!(candidate.extra_backdrop_urls.is_empty());
    }

    #[test]
    #[ignore]
    fn live_keeps_accepted_bangumi_candidate_without_loose_tmdb_backdrop() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        db::run_migrations(&connection).expect("run migrations");
        connection
            .execute(
                "INSERT INTO media_source (path, name, created_at_ms, updated_at_ms) VALUES ('D:\\Media', 'Media', 1, 1)",
                [],
            )
            .expect("insert source");
        connection
            .execute(
                "INSERT INTO media_item (type, identity_key, title, original_title, year, created_at_ms, updated_at_ms) VALUES ('anime', 'anime:bocchi:s01', '孤独摇滚！', 'ぼっち・ざ・ろっく！', 2022, 1, 1)",
                [],
            )
            .expect("insert media item");
        let item_id = connection.last_insert_rowid();
        connection
            .execute(
                r##"
                INSERT INTO media_file (
                    source_id, media_item_id, path, relative_path, file_name, title, group_title,
                    extension, size_bytes, modified_ms, quick_fingerprint, kind_guess, year,
                    season, episode, episode_sort_key, episode_label, scan_status, first_seen_ms, last_seen_ms
                )
                VALUES (1, ?1, 'D:\Media\Bocchi\S01E01.mkv', 'Bocchi\S01E01.mkv', 'S01E01.mkv', '孤独摇滚！', '孤独摇滚！',
                    'mkv', 1024, 1, 'bocchi-live', 'anime', 2022, 1, 1, 1000, NULL, 'present', 1, 1)
                "##,
                params![item_id],
            )
            .expect("insert media file");
        let candidate = metadata::MetadataCandidateDto {
            id: None,
            media_item_id: item_id,
            provider: "bangumi".to_string(),
            external_id: "328609".to_string(),
            media_type: "anime".to_string(),
            title: "孤独摇滚！".to_string(),
            original_title: Some("ぼっち・ざ・ろっく！".to_string()),
            year: Some(2022),
            overview: Some("live repair test".to_string()),
            rating: Some(8.4),
            countries: Some("日本".to_string()),
            genres: Some("音乐,日常".to_string()),
            duration_ms: None,
            poster_url: Some("https://lain.bgm.tv/pic/cover/l/e2/e7/328609_2EHLJ.jpg".to_string()),
            backdrop_url: None,
            cached_poster_path: None,
            cached_backdrop_path: None,
            extra_backdrop_urls: Vec::new(),
            confidence: 0.96,
            status: "candidate".to_string(),
            failure_reason: None,
        };
        db::replace_metadata_candidates(&mut connection, item_id, &[candidate])
            .expect("save candidate");
        let match_id: i64 = connection
            .query_row("SELECT id FROM metadata_match LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("match id");
        db::apply_metadata_match_automatic(&mut connection, match_id).expect("accept candidate");

        let state = db::AppState::new(connection);
        let context = state
            .with_connection(|connection| db::get_metadata_search_context(connection, item_id))
            .expect("search context");
        let options = metadata::MetadataSearchOptions {
            tmdb_api_key: env::var("LOCAL_CINEMA_TMDB_API_KEY").ok(),
            bangumi_token: None,
            metadata_proxy_url: None,
            language: "zh-CN".to_string(),
            max_search_queries: 6,
            max_detail_candidates: 6,
        };
        let mut accepted = accepted_candidate_needing_artwork(&state, item_id)
            .expect("accepted candidate lookup")
            .expect("accepted candidate should need artwork");
        enrich_candidate_backdrops(&mut accepted, &context, &options);
        assert!(accepted.backdrop_url.is_none());
        assert!(accepted.extra_backdrop_urls.is_empty());

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let cache_dir = env::temp_dir().join(format!("local-cinema-live-accepted-repair-{nonce}"));
        let cached_count = cache_candidate_artwork(&state, &cache_dir, match_id, &accepted, true)
            .expect("cache accepted candidate artwork");
        assert!(cached_count >= 2);
        let repaired = state
            .with_connection(|connection| db::apply_metadata_match_automatic(connection, match_id))
            .expect("apply repaired candidate");
        assert!(repaired.poster_path.is_some());
        assert!(repaired.backdrop_path.is_some());
        if let Some(path) = repaired.poster_path {
            assert!(fs::metadata(path).expect("poster file").len() > 1024);
        }
        if let Some(path) = repaired.backdrop_path {
            assert!(fs::metadata(path).expect("backdrop file").len() > 1024);
        }
        let _ = fs::remove_dir_all(cache_dir);
    }
}

#[tauri::command]
fn launch_video(
    player_path: String,
    video_path: String,
    extra_args: Option<Vec<String>>,
    app_handle: AppHandle,
) -> Result<(), String> {
    if player_path.trim().is_empty() {
        return Err("Please configure the player path first.".to_string());
    }

    if video_path.trim().is_empty() {
        return Err("Missing video path.".to_string());
    }

    let player = PathBuf::from(&player_path);
    if !player.exists() {
        return Err("Player path does not exist.".to_string());
    }

    let video = PathBuf::from(&video_path);
    if !video.exists() {
        return Err("Video file does not exist.".to_string());
    }

    let mut command = Command::new(player);
    command.args(build_launch_args(&player_path, &video_path, extra_args));

    let mut child = command
        .spawn()
        .map_err(|error| format!("Failed to launch player: {error}"))?;
    let child_process_id = child.id();
    if is_potplayer_path(&player_path) {
        thread::spawn(move || nudge_potplayer_fullscreen(child_process_id));
    }

    let playback_video_path = video_path.clone();
    let playback_player_path = player_path.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(180));
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }

        let state = app_handle.state::<AppState>();
        let _ = state.with_connection(|connection| {
            db::record_playback(connection, &playback_video_path, &playback_player_path)
        });
    });

    Ok(())
}

fn normalize_exit_behavior(value: &str) -> &'static str {
    match value.trim() {
        "tray" => "tray",
        "exit" => "exit",
        _ => "ask",
    }
}

fn hide_main_window_to_tray(app_handle: &AppHandle) -> Result<(), String> {
    let Some(window) = app_handle.get_webview_window("main") else {
        return Ok(());
    };
    window
        .hide()
        .map_err(|error| format!("Hide window failed: {error}"))?;
    let _ = app_handle.emit("app-tray-mode-changed", true);
    Ok(())
}

fn show_main_window_from_tray(app_handle: &AppHandle) -> Result<(), String> {
    let Some(window) = app_handle.get_webview_window("main") else {
        return Ok(());
    };
    window
        .show()
        .map_err(|error| format!("Show window failed: {error}"))?;
    let _ = window.set_focus();
    let _ = app_handle.emit("app-tray-mode-changed", false);
    Ok(())
}

fn setup_tray(app: &mut tauri::App) -> tauri::Result<()> {
    let menu = MenuBuilder::new(app)
        .text("open", "打开影阁")
        .text("exit", "退出")
        .build()?;
    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("影阁 FilmLoft")
        .on_menu_event(|app_handle, event| {
            let id = event.id().as_ref();
            if id == "open" {
                let _ = show_main_window_from_tray(app_handle);
            } else if id == "exit" {
                app_handle.exit(0);
            }
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
            | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } => {
                let _ = show_main_window_from_tray(tray.app_handle());
            }
            _ => {}
        });
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}

fn handle_close_requested(
    window: &tauri::Window,
    api: &tauri::CloseRequestApi,
    exit_state: State<'_, ExitBehaviorState>,
) {
    api.prevent_close();
    let behavior = exit_state
        .behavior
        .lock()
        .map(|value| value.clone())
        .unwrap_or_else(|_| "ask".to_string());
    match normalize_exit_behavior(&behavior) {
        "tray" => {
            let _ = hide_main_window_to_tray(window.app_handle());
        }
        "exit" => {
            window.app_handle().exit(0);
        }
        _ => {
            let _ = window.emit("app-close-requested", ());
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let exit_state = window.state::<ExitBehaviorState>();
                handle_close_requested(window, api, exit_state);
            }
        })
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            fs::create_dir_all(&app_data_dir)?;
            fs::create_dir_all(app_data_dir.join("artwork-cache"))?;
            let database_path = app_data_dir.join("library.sqlite3");
            let mut connection = db::open_database(&database_path)?;
            let _ = db::repair_movie_context_misclassified_files(&mut connection);
            let _ = db::repair_duplicate_accepted_metadata_items(&mut connection, None);
            app.manage(AppState::new(connection));
            app.manage(ExitBehaviorState {
                behavior: Mutex::new("ask".to_string()),
            });
            setup_tray(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            scan_videos,
            scan_media_roots,
            list_media_sources,
            list_media_files,
            list_media_files_for_item,
            list_media_items,
            get_media_item,
            list_media_items_filtered,
            list_media_folders,
            list_media_files_in_folder,
            search_metadata_candidates,
            list_metadata_matches,
            list_artwork_assets_for_item,
            list_related_season_items,
            cache_metadata_artwork,
            metadata_runtime_config,
            list_management_items,
            apply_metadata_match,
            apply_metadata_matches,
            ignore_metadata_match,
            update_media_item_manual,
            set_media_item_type,
            set_metadata_match_status,
            restore_automatic_artwork,
            merge_media_items,
            split_media_file_to_new_item,
            ignore_media_file,
            list_personal_sections,
            set_favorite,
            set_user_rating,
            set_watch_state,
            list_file_watch_states_for_item,
            detect_players,
            maintain_media_library,
            auto_match_media_library,
            enqueue_metadata_jobs,
            run_next_metadata_job,
            start_metadata_worker,
            cancel_metadata_worker,
            metadata_worker_status,
            launch_video,
            apply_window_mode,
            system_power_action,
            set_exit_behavior,
            minimize_to_tray,
            exit_application,
            cache_info,
            open_cache_directory,
            clear_artwork_cache
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
