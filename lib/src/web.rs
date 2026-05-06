#[cfg(feature = "axum")]
pub mod axum {
    use std::{
        collections::{BTreeSet, HashMap},
        io::{Cursor, Write},
        path::Path,
        sync::{
            Arc, Mutex,
            atomic::{AtomicU64, Ordering},
        },
    };

    use ::axum::{
        Json, Router,
        body::Body,
        extract::{Form, Path as AxumPath, Query, State},
        http::{HeaderValue, StatusCode, header},
        response::{Html, IntoResponse, Response},
        routing::{get, post},
    };
    use serde::{Deserialize, Serialize};

    use crate::{
        FileServerConfig, FileService, FileServiceError, PreviewHandler, PreviewRegistry,
        PreviewRequest,
        templates::{
            BrowseTemplate, DownloadProgressTemplate, HtmxJs, IndexTemplate, PanelTemplate,
            PreviewTemplate, SearchTemplate, StylesCss,
        },
    };
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    #[derive(Clone)]
    struct AppState {
        config: Arc<FileServerConfig>,
        preview_registry: Arc<PreviewRegistry>,
        archive_jobs: Arc<Mutex<HashMap<String, ArchiveJobState>>>,
        next_archive_job_id: Arc<AtomicU64>,
    }

    #[derive(Clone)]
    pub struct FileServer {
        state: AppState,
    }

    impl FileServer {
        pub fn new(config: FileServerConfig) -> Self {
            Self {
                state: AppState {
                    config: Arc::new(config),
                    preview_registry: Arc::new(PreviewRegistry::new()),
                    archive_jobs: Arc::new(Mutex::new(HashMap::new())),
                    next_archive_job_id: Arc::new(AtomicU64::new(1)),
                },
            }
        }

        pub fn with_preview_handler(mut self, handler: impl PreviewHandler + 'static) -> Self {
            self.state.preview_registry = Arc::new(
                self.state
                    .preview_registry
                    .as_ref()
                    .clone()
                    .with_handler(handler),
            );
            self
        }

        pub fn config(&self) -> &FileServerConfig {
            self.state.config.as_ref()
        }

        pub fn router(&self) -> Router {
            let routes = self.state.config.route_paths();

            Router::new()
                .route(&routes.mount_path, get(index))
                .route(&routes.browse, get(browse))
                .route(&routes.delete_selected, post(delete_selected))
                .route(&routes.download_selected, get(download_selected))
                .route(
                    &format!("{}/{{job_id}}/status", routes.download_jobs),
                    get(download_job_status),
                )
                .route(
                    &format!("{}/{{job_id}}/file", routes.download_jobs),
                    get(download_job_file),
                )
                .route(&routes.search, get(search))
                .route(&routes.preview, get(preview))
                .route(&format!("{}/{{*path}}", routes.raw), get(raw_file))
                .route(&routes.static_htmx_js, get(htmx_js))
                .route(&routes.static_styles_css, get(styles_css))
                .with_state(self.state.clone())
        }
    }

    async fn index(State(state): State<AppState>) -> Html<String> {
        let routes = state.config.route_paths();

        Html(
            IndexTemplate {
                branding: state.config.branding(),
                theme: state.config.theme(),
                routes: &routes,
            }
            .to_string(),
        )
    }

    #[derive(Debug, Default, Deserialize)]
    struct BrowseParams {
        path: Option<String>,
        selected: Option<String>,
        batch: Option<String>,
        batch_add: Option<String>,
        batch_remove: Option<String>,
    }

    #[derive(Debug, Default, Deserialize)]
    struct SearchParams {
        q: Option<String>,
        path: Option<String>,
        selected: Option<String>,
        batch: Option<String>,
        batch_add: Option<String>,
        batch_remove: Option<String>,
    }

    #[derive(Debug, Default)]
    struct DeleteSelectedForm {
        path: Option<String>,
        q: Option<String>,
        batch: Option<String>,
    }

    #[derive(Debug, Default, Deserialize)]
    struct FilePathParams {
        path: Option<String>,
    }

    #[derive(Debug, Default, Deserialize)]
    struct DownloadSelectedParams {
        batch: Option<String>,
        mode: Option<String>,
        structure: Option<String>,
        delete_after: Option<String>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum DownloadMode {
        Individual,
        ArchivePreserve,
        ArchiveFlat,
    }

    #[derive(Clone, Debug)]
    struct ArchiveJobState {
        phase: ArchiveJobPhase,
        total_files: usize,
        completed_files: usize,
        current_file: Option<String>,
        archive_file_name: String,
        archive_bytes: Option<Vec<u8>>,
        error: Option<String>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ArchiveJobPhase {
        Queued,
        Archiving,
        Ready,
        Failed,
    }

    #[derive(Debug, Serialize)]
    struct ArchiveJobStatusPayload {
        phase: &'static str,
        total_files: usize,
        completed_files: usize,
        current_label: String,
        current_percent: u8,
        status_line: String,
        error: Option<String>,
    }

    async fn browse(State(state): State<AppState>, Query(params): Query<BrowseParams>) -> Response {
        let routes = state.config.route_paths();

        match file_service_response(state.config.as_ref()).and_then(|service| {
            let batch_paths = apply_batch_mutation(
                params.batch.as_deref(),
                params.batch_add.as_deref(),
                params.batch_remove.as_deref(),
            )?;

            render_browse_view(
                &service,
                &routes,
                state.preview_registry.as_ref(),
                state.config.features(),
                params.path.as_deref().unwrap_or_default(),
                "",
                params.selected.as_deref().unwrap_or_default(),
                &batch_paths,
                None,
            )
        }) {
            Ok(response) => response,
            Err(error) => error_response("Browse", "Unable to load directory", &error),
        }
    }

    async fn search(State(state): State<AppState>, Query(params): Query<SearchParams>) -> Response {
        let routes = state.config.route_paths();
        let current_path = params.path.as_deref().unwrap_or_default();

        match file_service_response(state.config.as_ref()).and_then(|service| {
            let query = params.q.as_deref().unwrap_or_default();
            let batch_paths = apply_batch_mutation(
                params.batch.as_deref(),
                params.batch_add.as_deref(),
                params.batch_remove.as_deref(),
            )?;

            if query.trim().is_empty() {
                return render_browse_view(
                    &service,
                    &routes,
                    state.preview_registry.as_ref(),
                    state.config.features(),
                    current_path,
                    "",
                    params.selected.as_deref().unwrap_or_default(),
                    &batch_paths,
                    None,
                );
            }

            render_search_view(
                &service,
                &routes,
                state.preview_registry.as_ref(),
                state.config.features(),
                current_path,
                query,
                params.selected.as_deref().unwrap_or_default(),
                &batch_paths,
                None,
            )
        }) {
            Ok(response) => response,
            Err(error) => error_response("Search", "Unable to search files", &error),
        }
    }

    async fn delete_selected(
        State(state): State<AppState>,
        Form(fields): Form<Vec<(String, String)>>,
    ) -> Response {
        let form = parse_delete_selected_form(fields);
        let routes = state.config.route_paths();
        let current_path = form.path.as_deref().unwrap_or_default();

        match file_service_response(state.config.as_ref()).and_then(|service| {
            let batch_paths = parse_batch_paths(form.batch.as_deref())?;
            let summary = service.delete_entries(&batch_paths)?;
            let notice = if summary.deleted_count == 0 {
                "No items selected for deletion.".to_string()
            } else if summary.deleted_count == 1 {
                "Deleted 1 item.".to_string()
            } else {
                format!("Deleted {} items.", summary.deleted_count)
            };

            let query = form.q.as_deref().unwrap_or_default();

            if query.trim().is_empty() {
                return render_browse_view(
                    &service,
                    &routes,
                    state.preview_registry.as_ref(),
                    state.config.features(),
                    current_path,
                    "",
                    "",
                    &[],
                    Some(notice.as_str()),
                );
            }

            render_search_view(
                &service,
                &routes,
                state.preview_registry.as_ref(),
                state.config.features(),
                current_path,
                query,
                "",
                &[],
                Some(notice.as_str()),
            )
        }) {
            Ok(response) => response,
            Err(error) => error_response("Delete", "Unable to delete selection", &error),
        }
    }

    async fn preview(
        State(state): State<AppState>,
        Query(params): Query<FilePathParams>,
    ) -> Response {
        let routes = state.config.route_paths();

        match file_service_response(state.config.as_ref()).and_then(|service| {
            let requested_path = params.path.as_deref().unwrap_or_default();
            let asset = service.file_asset(requested_path)?;
            let request = PreviewRequest {
                relative_path: asset.relative_path.clone(),
                file_name: asset.file_name.clone(),
                extension: asset.extension.clone(),
                mime_type: asset.mime_type.clone(),
                raw_url: routes.raw_file_url(&asset.relative_path),
                text_excerpt: if is_textish(&asset.mime_type, asset.extension.as_deref()) {
                    Some(service.read_text_excerpt(&asset, 64 * 1024)?)
                } else {
                    None
                },
            };
            let document = state.preview_registry.render(&request);
            let html = PreviewTemplate {
                preview: &document,
                close_url: &routes.mount_path,
            }
            .to_string();

            Ok(Html(html).into_response())
        }) {
            Ok(response) => response,
            Err(error) => error_response("Preview", "Unable to render preview", &error),
        }
    }

    async fn download_selected(
        State(state): State<AppState>,
        Query(params): Query<DownloadSelectedParams>,
    ) -> Response {
        let routes = state.config.route_paths();

        match file_service_response(state.config.as_ref()).and_then(|service| {
            let batch_paths = parse_batch_paths(params.batch.as_deref())?;
            let assets = service.collect_download_assets(&batch_paths)?;
            let batch_serialized = serialize_batch_paths(&batch_paths);
            let delete_after_download = parse_bool_flag(params.delete_after.as_deref());

            let download_mode =
                parse_download_mode(params.mode.as_deref(), params.structure.as_deref())?;

            match download_mode {
                DownloadMode::Individual => {
                    let entries = assets
                        .iter()
                        .map(|asset| crate::DownloadLauncherEntry {
                            relative_path: format!("/{}", asset.relative_path),
                            download_url: routes.raw_file_url(&asset.relative_path),
                        })
                        .collect::<Vec<_>>();

                    let html = DownloadProgressTemplate {
                        branding: state.config.branding(),
                        routes: &routes,
                        entries: &entries,
                        batch_serialized: &batch_serialized,
                        mode_label: "Downloading files individually",
                        total_files: entries.len(),
                        delete_after_download,
                        archive_job_status_url: None,
                        archive_job_file_url: None,
                    }
                    .to_string();

                    Ok(Html(html).into_response())
                }
                DownloadMode::ArchivePreserve | DownloadMode::ArchiveFlat => {
                    let layout = match download_mode {
                        DownloadMode::ArchivePreserve => ArchiveLayout::PreservePaths,
                        DownloadMode::ArchiveFlat => ArchiveLayout::Flatten,
                        DownloadMode::Individual => unreachable!(),
                    };
                    let job_id = start_archive_job(&state, assets, layout);
                    let status_url = routes.download_job_status_url(&job_id);
                    let file_url = routes.download_job_file_url(&job_id);

                    let html = DownloadProgressTemplate {
                        branding: state.config.branding(),
                        routes: &routes,
                        entries: &[],
                        batch_serialized: &batch_serialized,
                        mode_label: match layout {
                            ArchiveLayout::PreservePaths => "Preparing structured archive",
                            ArchiveLayout::Flatten => "Preparing flat archive",
                        },
                        total_files: archive_job_total_files(&state, &job_id),
                        delete_after_download,
                        archive_job_status_url: Some(&status_url),
                        archive_job_file_url: Some(&file_url),
                    }
                    .to_string();

                    Ok(Html(html).into_response())
                }
            }
        }) {
            Ok(response) => response,
            Err(error) => error_response("Download", "Unable to prepare batch download", &error),
        }
    }

    async fn download_job_status(
        State(state): State<AppState>,
        AxumPath(job_id): AxumPath<String>,
    ) -> Response {
        let Some(payload) = archive_job_payload(&state, &job_id) else {
            return StatusCode::NOT_FOUND.into_response();
        };

        Json(payload).into_response()
    }

    async fn download_job_file(
        State(state): State<AppState>,
        AxumPath(job_id): AxumPath<String>,
    ) -> Response {
        let Some((file_name, bytes)) = archive_job_file(&state, &job_id) else {
            return StatusCode::NOT_FOUND.into_response();
        };

        let mut response = Response::new(Body::from(bytes));
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/zip"),
        );
        response.headers_mut().insert(
            header::CONTENT_DISPOSITION,
            content_disposition_header(&file_name),
        );
        response.headers_mut().insert(
            header::CONTENT_LENGTH,
            HeaderValue::from_str(&archive_job_size(&state, &job_id).to_string())
                .unwrap_or_else(|_| HeaderValue::from_static("0")),
        );
        response
    }

    async fn raw_file(State(state): State<AppState>, AxumPath(path): AxumPath<String>) -> Response {
        match file_service_response(state.config.as_ref()).and_then(|service| {
            let asset = service.file_asset(&path)?;
            let bytes = std::fs::read(&asset.absolute_path)?;
            let content_length = bytes.len();

            let mut response = Response::new(Body::from(bytes));
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_str(&asset.mime_type)
                    .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
            );
            response.headers_mut().insert(
                header::CONTENT_DISPOSITION,
                content_disposition_header(&asset.file_name),
            );
            response.headers_mut().insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&content_length.to_string())
                    .unwrap_or_else(|_| HeaderValue::from_static("0")),
            );
            Ok(response)
        }) {
            Ok(response) => response,
            Err(error) => error_response("Preview", "Unable to load file", &error),
        }
    }

    async fn htmx_js() -> impl IntoResponse {
        (
            [(::axum::http::header::CONTENT_TYPE, "application/javascript")],
            HtmxJs.to_string(),
        )
    }

    async fn styles_css(State(state): State<AppState>) -> impl IntoResponse {
        (
            [(
                ::axum::http::header::CONTENT_TYPE,
                "text/css; charset=utf-8",
            )],
            StylesCss {
                theme: state.config.theme(),
            }
            .to_string(),
        )
    }

    fn file_service_response(config: &FileServerConfig) -> Result<FileService, FileServiceError> {
        FileService::new(config.root_dir().to_path_buf())
    }

    fn error_response(eyebrow: &str, title: &str, error: &FileServiceError) -> Response {
        let status = match error {
            FileServiceError::InvalidRoot(_) | FileServiceError::Io(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            FileServiceError::InvalidPath(_)
            | FileServiceError::NotADirectory(_)
            | FileServiceError::NotAFile(_)
            | FileServiceError::OutsideRoot(_) => StatusCode::BAD_REQUEST,
            FileServiceError::NotFound(_) => StatusCode::NOT_FOUND,
        };

        (
            status,
            Html(
                PanelTemplate {
                    eyebrow,
                    title,
                    message: &error.to_string(),
                }
                .to_string(),
            ),
        )
            .into_response()
    }

    fn render_browse_view(
        service: &FileService,
        routes: &crate::RoutePaths,
        preview_registry: &PreviewRegistry,
        features: &crate::FeatureFlags,
        current_path: &str,
        current_query: &str,
        selected_relative_path: &str,
        batch_paths: &[String],
        action_notice: Option<&str>,
    ) -> Result<Response, FileServiceError> {
        let mut listing = service.list_dir(current_path)?;
        mark_batch_membership(&mut listing.entries, batch_paths);
        let batch_serialized = serialize_batch_paths(batch_paths);
        let batch_entries = build_batch_entries(service, batch_paths);
        let preview_html = render_selected_preview(
            service,
            preview_registry,
            routes,
            &listing.entries,
            selected_relative_path,
            &close_preview_url(routes, &listing.current_path, current_query, batch_paths),
        )?;
        let html = BrowseTemplate {
            listing: &listing,
            entries: &listing.entries,
            batch_entries: &batch_entries,
            batch_serialized: &batch_serialized,
            current_path: &listing.current_path,
            current_query,
            selected_relative_path,
            action_notice,
            preview_html: preview_html.as_deref(),
            routes,
            features,
        }
        .to_string();

        Ok(Html(html).into_response())
    }

    fn render_search_view(
        service: &FileService,
        routes: &crate::RoutePaths,
        preview_registry: &PreviewRegistry,
        features: &crate::FeatureFlags,
        current_path: &str,
        current_query: &str,
        selected_relative_path: &str,
        batch_paths: &[String],
        action_notice: Option<&str>,
    ) -> Result<Response, FileServiceError> {
        let mut results = service.search(current_query)?;
        mark_batch_membership(&mut results.entries, batch_paths);
        let batch_serialized = serialize_batch_paths(batch_paths);
        let batch_entries = build_batch_entries(service, batch_paths);
        let preview_html = render_selected_preview(
            service,
            preview_registry,
            routes,
            &results.entries,
            selected_relative_path,
            &close_preview_url(routes, current_path, current_query, batch_paths),
        )?;
        let html = SearchTemplate {
            results: &results,
            entries: &results.entries,
            batch_entries: &batch_entries,
            batch_serialized: &batch_serialized,
            current_query,
            current_path,
            selected_relative_path,
            action_notice,
            preview_html: preview_html.as_deref(),
            routes,
            features,
        }
        .to_string();

        Ok(Html(html).into_response())
    }

    fn render_selected_preview(
        service: &FileService,
        preview_registry: &PreviewRegistry,
        routes: &crate::RoutePaths,
        entries: &[crate::FileEntry],
        selected_relative_path: &str,
        close_url: &str,
    ) -> Result<Option<String>, FileServiceError> {
        if selected_relative_path.is_empty() {
            return Ok(None);
        }

        let Some(selected_entry) = entries
            .iter()
            .find(|entry| entry.relative_path == selected_relative_path && !entry.is_directory)
        else {
            return Ok(None);
        };

        let asset = service.file_asset(&selected_entry.relative_path)?;
        let request = PreviewRequest {
            relative_path: asset.relative_path.clone(),
            file_name: asset.file_name.clone(),
            extension: asset.extension.clone(),
            mime_type: asset.mime_type.clone(),
            raw_url: routes.raw_file_url(&asset.relative_path),
            text_excerpt: if is_textish(&asset.mime_type, asset.extension.as_deref()) {
                Some(service.read_text_excerpt(&asset, 64 * 1024)?)
            } else {
                None
            },
        };
        let document = preview_registry.render(&request);

        Ok(Some(
            PreviewTemplate {
                preview: &document,
                close_url,
            }
            .to_string(),
        ))
    }

    fn content_disposition_header(file_name: &str) -> HeaderValue {
        let escaped = file_name.replace('\\', "\\\\").replace('"', "\\\"");
        HeaderValue::from_str(&format!("attachment; filename=\"{escaped}\""))
            .unwrap_or_else(|_| HeaderValue::from_static("attachment"))
    }

    fn parse_bool_flag(value: Option<&str>) -> bool {
        matches!(value.map(str::trim), Some("1" | "true" | "on" | "yes"))
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ArchiveLayout {
        PreservePaths,
        Flatten,
    }

    fn parse_download_mode(
        mode: Option<&str>,
        structure: Option<&str>,
    ) -> Result<DownloadMode, FileServiceError> {
        match mode.unwrap_or("individual").trim() {
            "" | "individual" => Ok(DownloadMode::Individual),
            "archive" => match structure.unwrap_or("preserve").trim() {
                "" | "preserve" => Ok(DownloadMode::ArchivePreserve),
                "flat" => Ok(DownloadMode::ArchiveFlat),
                invalid => Err(FileServiceError::invalid_path(format!(
                    "Unsupported archive structure '{invalid}'."
                ))),
            },
            invalid => Err(FileServiceError::invalid_path(format!(
                "Unsupported download mode '{invalid}'."
            ))),
        }
    }

    fn build_archive_bytes(
        assets: &[crate::FileAsset],
        layout: ArchiveLayout,
        mut on_file_archived: impl FnMut(usize, &crate::FileAsset),
    ) -> Result<Vec<u8>, FileServiceError> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o644);
        let mut used_flat_names = BTreeSet::new();

        for (index, asset) in assets.iter().enumerate() {
            let archive_path = match layout {
                ArchiveLayout::PreservePaths => asset.relative_path.clone(),
                ArchiveLayout::Flatten => {
                    unique_flat_file_name(&asset.file_name, &mut used_flat_names)
                }
            };

            zip.start_file(archive_path, options)
                .map_err(zip_error_to_file_service)?;
            zip.write_all(&std::fs::read(&asset.absolute_path)?)?;
            on_file_archived(index + 1, asset);
        }

        let cursor = zip.finish().map_err(zip_error_to_file_service)?;
        Ok(cursor.into_inner())
    }

    fn unique_flat_file_name(file_name: &str, used_names: &mut BTreeSet<String>) -> String {
        if used_names.insert(file_name.to_string()) {
            return file_name.to_string();
        }

        let path = Path::new(file_name);
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .filter(|value| !value.is_empty())
            .unwrap_or(file_name);
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| format!(".{value}"))
            .unwrap_or_default();

        let mut index = 2;
        loop {
            let candidate = format!("{stem} ({index}){extension}");
            if used_names.insert(candidate.clone()) {
                return candidate;
            }
            index += 1;
        }
    }

    fn zip_error_to_file_service(error: zip::result::ZipError) -> FileServiceError {
        FileServiceError::Io(std::io::Error::other(error))
    }

    fn start_archive_job(
        state: &AppState,
        assets: Vec<crate::FileAsset>,
        layout: ArchiveLayout,
    ) -> String {
        let job_id = format!(
            "job-{}",
            state.next_archive_job_id.fetch_add(1, Ordering::Relaxed)
        );
        let archive_file_name = match layout {
            ArchiveLayout::PreservePaths => "slash-files-batch.zip".to_string(),
            ArchiveLayout::Flatten => "slash-files-batch-flat.zip".to_string(),
        };
        let total_files = assets.len();

        {
            let mut jobs = state.archive_jobs.lock().expect("archive jobs poisoned");
            jobs.insert(
                job_id.clone(),
                ArchiveJobState {
                    phase: ArchiveJobPhase::Queued,
                    total_files,
                    completed_files: 0,
                    current_file: None,
                    archive_file_name,
                    archive_bytes: None,
                    error: None,
                },
            );
        }

        let jobs = Arc::clone(&state.archive_jobs);
        let task_job_id = job_id.clone();
        tokio::spawn(async move {
            update_archive_job(&jobs, &task_job_id, |job| {
                job.phase = ArchiveJobPhase::Archiving;
                job.current_file = None;
            });

            let result = build_archive_bytes(&assets, layout, |completed_files, asset| {
                update_archive_job(&jobs, &task_job_id, |job| {
                    job.phase = ArchiveJobPhase::Archiving;
                    job.completed_files = completed_files;
                    job.current_file = Some(asset.relative_path.clone());
                });
            });

            match result {
                Ok(bytes) => update_archive_job(&jobs, &task_job_id, |job| {
                    job.phase = ArchiveJobPhase::Ready;
                    job.completed_files = job.total_files;
                    job.current_file = None;
                    job.archive_bytes = Some(bytes);
                    job.error = None;
                }),
                Err(error) => update_archive_job(&jobs, &task_job_id, |job| {
                    job.phase = ArchiveJobPhase::Failed;
                    job.current_file = None;
                    job.error = Some(error.to_string());
                }),
            }
        });

        job_id
    }

    fn update_archive_job(
        jobs: &Arc<Mutex<HashMap<String, ArchiveJobState>>>,
        job_id: &str,
        update: impl FnOnce(&mut ArchiveJobState),
    ) {
        if let Some(job) = jobs.lock().expect("archive jobs poisoned").get_mut(job_id) {
            update(job);
        }
    }

    fn archive_job_total_files(state: &AppState, job_id: &str) -> usize {
        state
            .archive_jobs
            .lock()
            .expect("archive jobs poisoned")
            .get(job_id)
            .map(|job| job.total_files)
            .unwrap_or(0)
    }

    fn archive_job_payload(state: &AppState, job_id: &str) -> Option<ArchiveJobStatusPayload> {
        let jobs = state.archive_jobs.lock().expect("archive jobs poisoned");
        let job = jobs.get(job_id)?;
        let total_files = job.total_files;
        let completed_files = job.completed_files.min(total_files);
        let progress_percent = if total_files == 0 {
            100
        } else {
            ((completed_files * 100) / total_files) as u8
        };

        let (phase, current_label, status_line, current_percent) = match job.phase {
            ArchiveJobPhase::Queued => (
                "queued",
                "Queued for archive build".to_string(),
                "Waiting for archive worker…".to_string(),
                0,
            ),
            ArchiveJobPhase::Archiving => {
                let current = job
                    .current_file
                    .as_deref()
                    .map(|path| format!("Archiving file: /{path}"))
                    .unwrap_or_else(|| "Archiving selected files".to_string());
                (
                    "archiving",
                    current.clone(),
                    format!("{current} {completed_files}/{total_files}"),
                    progress_percent,
                )
            }
            ArchiveJobPhase::Ready => (
                "ready",
                "Archive ready".to_string(),
                "Archive is ready and will start downloading now.".to_string(),
                100,
            ),
            ArchiveJobPhase::Failed => (
                "failed",
                "Archive failed".to_string(),
                job.error
                    .clone()
                    .unwrap_or_else(|| "Archive build failed.".to_string()),
                progress_percent,
            ),
        };

        Some(ArchiveJobStatusPayload {
            phase,
            total_files,
            completed_files,
            current_label,
            current_percent,
            status_line,
            error: job.error.clone(),
        })
    }

    fn archive_job_file(state: &AppState, job_id: &str) -> Option<(String, Vec<u8>)> {
        let jobs = state.archive_jobs.lock().expect("archive jobs poisoned");
        let job = jobs.get(job_id)?;
        if job.phase != ArchiveJobPhase::Ready {
            return None;
        }

        Some((
            job.archive_file_name.clone(),
            job.archive_bytes.clone().unwrap_or_default(),
        ))
    }

    fn archive_job_size(state: &AppState, job_id: &str) -> usize {
        state
            .archive_jobs
            .lock()
            .expect("archive jobs poisoned")
            .get(job_id)
            .and_then(|job| job.archive_bytes.as_ref().map(Vec::len))
            .unwrap_or(0)
    }

    fn parse_delete_selected_form(fields: Vec<(String, String)>) -> DeleteSelectedForm {
        let mut form = DeleteSelectedForm::default();

        for (key, value) in fields {
            match key.as_str() {
                "path" if !value.is_empty() => form.path = Some(value),
                "q" if !value.is_empty() => form.q = Some(value),
                "batch" if !value.is_empty() => form.batch = Some(value),
                _ => {}
            }
        }

        form
    }

    fn parse_batch_paths(batch: Option<&str>) -> Result<Vec<String>, FileServiceError> {
        let mut batch_paths = Vec::new();

        if let Some(batch) = batch {
            for line in batch.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }

                let normalized = normalize_relative_path(trimmed)?;
                if !batch_paths.contains(&normalized) {
                    batch_paths.push(normalized);
                }
            }
        }

        Ok(normalize_batch_paths(batch_paths))
    }

    fn apply_batch_mutation(
        batch: Option<&str>,
        batch_add: Option<&str>,
        batch_remove: Option<&str>,
    ) -> Result<Vec<String>, FileServiceError> {
        let mut batch_paths = parse_batch_paths(batch)?;

        if let Some(batch_add) = batch_add.filter(|value| !value.is_empty()) {
            let normalized = normalize_relative_path(batch_add)?;
            batch_paths.push(normalized);
        }

        if let Some(batch_remove) = batch_remove.filter(|value| !value.is_empty()) {
            let normalized = normalize_relative_path(batch_remove)?;
            batch_paths.retain(|path| path != &normalized);
        }

        Ok(normalize_batch_paths(batch_paths))
    }

    fn normalize_relative_path(path: &str) -> Result<String, FileServiceError> {
        let trimmed = path.trim().trim_matches('/');

        if trimmed.is_empty() {
            return Err(FileServiceError::invalid_path(path));
        }

        let mut parts = Vec::new();
        for component in std::path::Path::new(trimmed).components() {
            match component {
                std::path::Component::CurDir => {}
                std::path::Component::Normal(part) => {
                    parts.push(part.to_string_lossy().to_string())
                }
                std::path::Component::ParentDir
                | std::path::Component::RootDir
                | std::path::Component::Prefix(_) => {
                    return Err(FileServiceError::invalid_path(path));
                }
            }
        }

        Ok(parts.join("/"))
    }

    fn normalize_batch_paths(mut batch_paths: Vec<String>) -> Vec<String> {
        batch_paths.sort();
        batch_paths.dedup();

        let mut normalized = Vec::new();
        for path in batch_paths {
            let covered = normalized.iter().any(|existing: &String| {
                path == *existing
                    || path
                        .strip_prefix(existing)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            });

            if !covered {
                normalized.push(path);
            }
        }

        normalized
    }

    fn serialize_batch_paths(batch_paths: &[String]) -> String {
        batch_paths.join("\n")
    }

    fn mark_batch_membership(entries: &mut [crate::FileEntry], batch_paths: &[String]) {
        for entry in entries {
            entry.in_batch = batch_paths.iter().any(|path| path == &entry.relative_path);
        }
    }

    fn build_batch_entries(
        service: &FileService,
        batch_paths: &[String],
    ) -> Vec<crate::BatchEntry> {
        batch_paths
            .iter()
            .map(|path| {
                let display_path = match service.entry_kind(path) {
                    Ok(crate::FileKind::Directory) => format!("/{path}/*"),
                    _ => format!("/{path}"),
                };

                crate::BatchEntry {
                    relative_path: path.clone(),
                    display_path,
                }
            })
            .collect()
    }

    fn close_preview_url(
        routes: &crate::RoutePaths,
        current_path: &str,
        current_query: &str,
        batch_paths: &[String],
    ) -> String {
        let batch = serialize_batch_paths(batch_paths);

        if current_query.is_empty() {
            format!(
                "{}?path={}&batch={}",
                routes.browse,
                urlencoding::encode(current_path),
                urlencoding::encode(&batch)
            )
        } else {
            format!(
                "{}?path={}&q={}&batch={}",
                routes.search,
                urlencoding::encode(current_path),
                urlencoding::encode(current_query),
                urlencoding::encode(&batch)
            )
        }
    }

    fn is_textish(mime_type: &str, extension: Option<&str>) -> bool {
        mime_type.starts_with("text/")
            || matches!(
                mime_type,
                "application/json"
                    | "application/javascript"
                    | "application/toml"
                    | "application/xml"
                    | "application/x-yaml"
            )
            || matches!(
                extension,
                Some(
                    "rs" | "toml"
                        | "json"
                        | "md"
                        | "txt"
                        | "yml"
                        | "yaml"
                        | "csv"
                        | "xml"
                        | "css"
                        | "html"
                        | "js"
                        | "ts"
                        | "tsx"
                        | "sql"
                        | "log"
                )
            )
    }
}
