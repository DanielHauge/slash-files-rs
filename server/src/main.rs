use std::path::PathBuf;

use axum::Router;
use lib::{
    Branding, FileMount, FileServer, FileServerConfig, PreviewDocument, PreviewHandler,
    PreviewRequest, Theme,
};

struct RustPreviewHandler;

impl PreviewHandler for RustPreviewHandler {
    fn render(&self, request: &PreviewRequest) -> Option<PreviewDocument> {
        if request.extension.as_deref() != Some("rs") {
            return None;
        }

        let excerpt = request
            .text_excerpt
            .as_deref()
            .map(html_escape)
            .unwrap_or_else(|| "No source excerpt available.".to_string());

        Some(PreviewDocument {
            eyebrow: "Custom preview".to_string(),
            title: request.file_name.clone(),
            subtitle: "Served by the host application through a registered preview handler."
                .to_string(),
            body_html: format!(
                "<div class=\"preview-actions\"><a class=\"preview-link\" href=\"{}\" target=\"_blank\" rel=\"noreferrer\">Open raw source</a></div><div class=\"preview-empty\"><p>This custom renderer is specific to Rust files and demonstrates how an application can override the library defaults.</p></div><pre class=\"preview-code\">{}</pre>",
                request.raw_url, excerpt
            ),
        })
    }
}

fn build_file_server(root_dir: impl Into<PathBuf>) -> FileServer {
    build_file_server_with_config(
        FileServerConfig::new(root_dir.into())
            .with_mount_path("/files")
            .with_branding(
                Branding::default()
                    .with_title("Slash Files Demo")
                    .with_tagline("Axum-first today, portable core for more adapters later."),
            )
            .with_theme(Theme::default()),
    )
}

fn build_file_server_with_config(config: FileServerConfig) -> FileServer {
    FileServer::new(
        config
            .with_mount_path("/files")
            .with_branding(
                Branding::default()
                    .with_title("Slash Files Demo")
                    .with_tagline("Axum-first today, portable core for more adapters later."),
            )
            .with_theme(Theme::default()),
    )
    .with_preview_handler(RustPreviewHandler)
}

fn build_app(root_dir: impl Into<PathBuf>) -> Router {
    Router::new().merge(build_file_server(root_dir).router())
}

fn build_multi_mount_app(mounts: Vec<FileMount>) -> Router {
    Router::new().merge(
        build_file_server_with_config(
            FileServerConfig::new(mounts[0].root_dir.clone()).with_mounts(mounts),
        )
        .router(),
    )
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[tokio::main]
async fn main() {
    let app = build_multi_mount_app(vec![
        FileMount::new("data", "Data", "."),
        FileMount::new("archive", "Archive", "./server"),
        FileMount::new("bad", "Bad", "./server/nonexistent"),
    ]);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
    axum::serve(listener, app).await.unwrap();
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Cursor};

    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use std::time::Duration as StdDuration;
    use tempfile::tempdir;
    use tokio::time::{Duration, sleep};
    use tower::ServiceExt;
    use zip::ZipArchive;

    use super::{FileMount, build_app, build_multi_mount_app};

    #[tokio::test]
    async fn custom_rust_preview_handler_is_used() {
        let temp_dir = tempdir().unwrap();
        fs::write(temp_dir.path().join("demo.rs"), "fn main() {}\n").unwrap();

        let response = build_app(temp_dir.path())
            .oneshot(
                Request::builder()
                    .uri("/files/preview?path=demo.rs")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("Custom preview"));
        assert!(body.contains("override the library defaults"));
    }

    #[tokio::test]
    async fn raw_route_serves_source_file() {
        let temp_dir = tempdir().unwrap();
        fs::create_dir_all(temp_dir.path().join("nested")).unwrap();
        fs::write(temp_dir.path().join("nested/demo.rs"), "fn main() {}\n").unwrap();

        let response = build_app(temp_dir.path())
            .oneshot(
                Request::builder()
                    .uri("/files/raw/nested/demo.rs")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "text/x-rust"
        );
        assert_eq!(
            response.headers().get("content-disposition").unwrap(),
            "attachment; filename=\"demo.rs\""
        );
    }

    #[tokio::test]
    async fn delete_selected_removes_checked_entries() {
        let temp_dir = tempdir().unwrap();
        fs::write(temp_dir.path().join("delete-me.txt"), "bye").unwrap();

        let response = build_app(temp_dir.path())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/files/delete-selected")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from("path=&q=&batch=delete-me.txt"))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert!(!temp_dir.path().join("delete-me.txt").exists());

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("Deleted 1 item."));
    }

    #[tokio::test]
    async fn browse_page_exposes_tabbed_batch_action_controls() {
        let temp_dir = tempdir().unwrap();
        fs::write(temp_dir.path().join("demo.txt"), "hello").unwrap();

        let response = build_app(temp_dir.path())
            .oneshot(
                Request::builder()
                    .uri("/files/browse?batch=demo.txt")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("Download"));
        assert!(body.contains("Delete"));
        assert!(body.contains("Individual"));
        assert!(body.contains("Zip flat"));
        assert!(body.contains("Zip structured"));
        assert!(body.contains("Delete after successful download"));
        assert!(body.contains("Download batch"));
    }

    #[tokio::test]
    async fn browse_batch_header_can_add_all_visible_entries() {
        let temp_dir = tempdir().unwrap();
        fs::create_dir(temp_dir.path().join("folder")).unwrap();
        fs::write(temp_dir.path().join("demo.txt"), "hello").unwrap();

        let response = build_app(temp_dir.path())
            .oneshot(
                Request::builder()
                    .uri("/files/browse?batch_add_many=folder%0Ademo.txt")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("2 queued"));
        assert!(body.contains("/folder/*"));
        assert!(body.contains("/demo.txt"));
    }

    #[tokio::test]
    async fn browse_can_sort_by_size_from_header() {
        let temp_dir = tempdir().unwrap();
        fs::write(temp_dir.path().join("small.txt"), "a").unwrap();
        fs::write(temp_dir.path().join("big.txt"), "abcdef").unwrap();

        let response = build_app(temp_dir.path())
            .oneshot(
                Request::builder()
                    .uri("/files/browse?sort=size&desc=1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.find("big.txt").unwrap() < body.find("small.txt").unwrap());
    }

    #[tokio::test]
    async fn browse_renders_storage_meter() {
        let temp_dir = tempdir().unwrap();
        fs::write(temp_dir.path().join("demo.txt"), "hello").unwrap();

        let response = build_app(temp_dir.path())
            .oneshot(
                Request::builder()
                    .uri("/files/browse")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("storage-meter"));
        assert!(body.contains("Used"));
        assert!(body.contains("Available"));
        assert!(body.contains("Files and folders"));
    }

    #[tokio::test]
    async fn browse_can_switch_between_named_mounts() {
        let data_dir = tempdir().unwrap();
        let archive_dir = tempdir().unwrap();
        fs::write(data_dir.path().join("data.txt"), "data").unwrap();
        fs::write(archive_dir.path().join("archive.txt"), "archive").unwrap();

        let response = build_multi_mount_app(vec![
            FileMount::new("data", "Data", data_dir.path()),
            FileMount::new("archive", "Archive", archive_dir.path()),
        ])
        .oneshot(
            Request::builder()
                .uri("/files/browse?mount=archive")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("mount-switcher"));
        assert!(body.contains("Data"));
        assert!(body.contains("Archive"));
        assert!(body.contains("archive.txt"));
        assert!(!body.contains("data.txt"));
        assert!(body.contains("mount=archive"));
    }

    #[tokio::test]
    async fn unavailable_mount_renders_recovery_panel() {
        let data_dir = tempdir().unwrap();
        let missing_root = data_dir.path().join("offline");

        let response = build_multi_mount_app(vec![
            FileMount::new("data", "Data", data_dir.path()),
            FileMount::new("offline", "Offline", &missing_root),
        ])
        .oneshot(
            Request::builder()
                .uri("/files/browse?mount=offline")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("Mount unavailable"));
        assert!(body.contains("Refresh mount"));
        assert!(body.contains("Go back"));
        assert!(body.contains("mount-switch-button-unavailable"));
        assert!(body.contains("Unavailable"));
    }

    #[tokio::test]
    async fn api_mounts_reports_availability() {
        let data_dir = tempdir().unwrap();
        let missing_root = data_dir.path().join("offline");

        let response = build_multi_mount_app(vec![
            FileMount::new("data", "Data", data_dir.path()),
            FileMount::new("offline", "Offline", &missing_root),
        ])
        .oneshot(
            Request::builder()
                .uri("/files/api/mounts")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("\"id\":\"data\""));
        assert!(body.contains("\"available\":true"));
        assert!(body.contains("\"id\":\"offline\""));
        assert!(body.contains("\"available\":false"));
    }

    #[tokio::test]
    async fn api_entries_returns_listing_and_download_urls() {
        let temp_dir = tempdir().unwrap();
        fs::create_dir_all(temp_dir.path().join("nested")).unwrap();
        fs::write(temp_dir.path().join("nested/demo.txt"), "hello").unwrap();

        let response = build_multi_mount_app(vec![FileMount::new("data", "Data", temp_dir.path())])
            .oneshot(
                Request::builder()
                    .uri("/files/api/entries?mount=data&path=nested")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("\"mount_id\":\"data\""));
        assert!(body.contains("\"current_path\":\"nested\""));
        assert!(body.contains("\"relative_path\":\"nested/demo.txt\""));
        assert!(body.contains("/files/raw/nested/demo.txt?mount=data"));
    }

    #[tokio::test]
    async fn multi_mount_batch_ui_offers_move_target_selector() {
        let data_dir = tempdir().unwrap();
        let archive_dir = tempdir().unwrap();
        let missing_root = data_dir.path().join("offline");
        fs::write(data_dir.path().join("demo.txt"), "data").unwrap();

        let response = build_multi_mount_app(vec![
            FileMount::new("data", "Data", data_dir.path()),
            FileMount::new("archive", "Archive", archive_dir.path()),
            FileMount::new("offline", "Offline", &missing_root),
        ])
        .oneshot(
            Request::builder()
                .uri("/files/browse?mount=data&batch=demo.txt")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("Transfer"));
        assert!(body.contains("data-move-url=\"/files/move-selected\""));
        assert!(body.contains("name=\"target_mount\""));
        assert!(body.contains("<option value=\"archive\">Archive</option>"));
        assert!(!body.contains("<option value=\"offline\">Offline</option>"));
        assert!(body.contains("Start transfer"));
    }

    #[tokio::test]
    async fn search_can_sort_by_modified_from_header() {
        let temp_dir = tempdir().unwrap();
        fs::write(temp_dir.path().join("older.txt"), "one").unwrap();
        std::thread::sleep(StdDuration::from_secs(1));
        fs::write(temp_dir.path().join("newer.txt"), "two").unwrap();

        let response = build_app(temp_dir.path())
            .oneshot(
                Request::builder()
                    .uri("/files/search?q=txt&sort=modified&desc=1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.find("newer.txt").unwrap() < body.find("older.txt").unwrap());
    }

    #[tokio::test]
    async fn download_selected_renders_individual_progress_page() {
        let temp_dir = tempdir().unwrap();
        fs::create_dir_all(temp_dir.path().join("nested")).unwrap();
        fs::write(temp_dir.path().join("nested/demo.txt"), "hello").unwrap();
        fs::write(temp_dir.path().join("root.txt"), "root").unwrap();

        let response = build_app(temp_dir.path())
            .oneshot(
                Request::builder()
                    .uri("/files/download-selected?mode=individual&batch=nested%0Aroot.txt")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("Downloading files individually"));
        assert!(body.contains("/files/raw/nested/demo.txt"));
        assert!(body.contains("/files/raw/root.txt"));
        assert!(body.contains("data-delete-after=\"false\""));
    }

    #[tokio::test]
    async fn archive_download_preserves_relative_structure() {
        let temp_dir = tempdir().unwrap();
        fs::create_dir_all(temp_dir.path().join("nested/deeper")).unwrap();
        fs::write(temp_dir.path().join("nested/demo.txt"), "demo").unwrap();
        fs::write(temp_dir.path().join("nested/deeper/hero.png"), "png").unwrap();

        let app = build_app(temp_dir.path());

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/files/download-selected?mode=archive&structure=preserve&batch=nested")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        let status_url = extract_attr(&body, "data-archive-status-url=\"");
        let file_url = extract_attr(&body, "data-archive-file-url=\"");

        wait_for_archive_ready(app.clone(), &status_url).await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri(&file_url)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/zip"
        );
        assert_eq!(
            response.headers().get("content-disposition").unwrap(),
            "attachment; filename=\"slash-files-batch.zip\""
        );

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let mut archive = ZipArchive::new(Cursor::new(body.to_vec())).unwrap();

        let mut names = (0..archive.len())
            .map(|index| archive.by_index(index).unwrap().name().to_string())
            .collect::<Vec<_>>();
        names.sort();

        assert_eq!(names, vec!["nested/deeper/hero.png", "nested/demo.txt"]);
    }

    #[tokio::test]
    async fn archive_download_can_flatten_duplicate_file_names() {
        let temp_dir = tempdir().unwrap();
        fs::create_dir_all(temp_dir.path().join("a")).unwrap();
        fs::create_dir_all(temp_dir.path().join("b")).unwrap();
        fs::write(temp_dir.path().join("a/demo.txt"), "one").unwrap();
        fs::write(temp_dir.path().join("b/demo.txt"), "two").unwrap();

        let app = build_app(temp_dir.path());

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/files/download-selected?mode=archive&structure=flat&delete_after=1&batch=a%0Ab")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("data-delete-after=\"true\""));

        let status_url = extract_attr(&body, "data-archive-status-url=\"");
        let file_url = extract_attr(&body, "data-archive-file-url=\"");

        wait_for_archive_ready(app.clone(), &status_url).await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri(&file_url)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get("content-disposition").unwrap(),
            "attachment; filename=\"slash-files-batch-flat.zip\""
        );

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let mut archive = ZipArchive::new(Cursor::new(body.to_vec())).unwrap();

        let mut names = (0..archive.len())
            .map(|index| archive.by_index(index).unwrap().name().to_string())
            .collect::<Vec<_>>();
        names.sort();

        assert_eq!(names, vec!["demo (2).txt", "demo.txt"]);
    }

    #[tokio::test]
    async fn move_selected_transfers_batch_to_other_mount_with_same_relative_path() {
        let data_dir = tempdir().unwrap();
        let archive_dir = tempdir().unwrap();
        fs::create_dir_all(data_dir.path().join("lib/src")).unwrap();
        fs::write(data_dir.path().join("lib/src/main.rs"), "fn main() {}\n").unwrap();

        let app = build_multi_mount_app(vec![
            FileMount::new("data", "Data", data_dir.path()),
            FileMount::new("archive", "Archive", archive_dir.path()),
        ]);

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/files/move-selected?mount=data&target_mount=archive&batch=lib%2Fsrc%2Fmain.rs")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        let status_url = extract_attr(&body, "data-move-status-url=\"");

        wait_for_move_ready(app, &status_url).await;

        assert!(!data_dir.path().join("lib/src/main.rs").exists());
        assert_eq!(
            fs::read_to_string(archive_dir.path().join("lib/src/main.rs")).unwrap(),
            "fn main() {}\n"
        );
    }

    #[tokio::test]
    async fn api_download_can_launch_archive_job() {
        let temp_dir = tempdir().unwrap();
        fs::create_dir_all(temp_dir.path().join("nested")).unwrap();
        fs::write(temp_dir.path().join("nested/demo.txt"), "hello").unwrap();

        let response = build_multi_mount_app(vec![FileMount::new("data", "Data", temp_dir.path())])
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/files/api/download-selected")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"mount":"data","paths":["nested"],"mode":"archive","structure":"preserve"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("\"mode\":\"archive-preserve\""));
        assert!(body.contains("\"job_id\":\"job-"));
        assert!(body.contains("/files/download-selected/jobs/job-"));
    }

    #[tokio::test]
    async fn api_move_returns_job_status_url() {
        let data_dir = tempdir().unwrap();
        let archive_dir = tempdir().unwrap();
        fs::create_dir_all(data_dir.path().join("nested")).unwrap();
        fs::write(data_dir.path().join("nested/demo.txt"), "hello").unwrap();

        let response = build_multi_mount_app(vec![
            FileMount::new("data", "Data", data_dir.path()),
            FileMount::new("archive", "Archive", archive_dir.path()),
        ])
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/files/api/move-selected")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"mount":"data","target_mount":"archive","paths":["nested/demo.txt"]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("\"job_id\":\"move-"));
        assert!(body.contains("\"status_url\":\"/files/move-selected/jobs/move-"));
        assert!(body.contains("\"source_mount_id\":\"data\""));
        assert!(body.contains("\"target_mount_id\":\"archive\""));
    }

    #[tokio::test]
    async fn move_progress_links_back_to_styled_shell_at_destination_path() {
        let data_dir = tempdir().unwrap();
        let archive_dir = tempdir().unwrap();
        fs::create_dir_all(data_dir.path().join("lib/src")).unwrap();
        fs::write(data_dir.path().join("lib/src/main.rs"), "fn main() {}\n").unwrap();

        let response = build_multi_mount_app(vec![
            FileMount::new("data", "Data", data_dir.path()),
            FileMount::new("archive", "Archive", archive_dir.path()),
        ])
        .oneshot(
            Request::builder()
                .uri("/files/move-selected?mount=data&target_mount=archive&batch=lib%2Fsrc%2Fmain.rs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();

        assert!(body.contains("href=\"/files?"));
        assert!(body.contains("mount=archive"));
        assert!(body.contains("path=lib%2Fsrc"));
        assert!(!body.contains("href=\"/files/browse?"));
    }

    fn extract_attr(body: &str, marker: &str) -> String {
        let start = body.find(marker).unwrap() + marker.len();
        let rest = &body[start..];
        let end = rest.find('"').unwrap();
        rest[..end].to_string()
    }

    async fn wait_for_archive_ready(app: axum::Router, status_url: &str) {
        for _ in 0..20 {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(status_url)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();

            assert_eq!(response.status(), StatusCode::OK);

            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let body = String::from_utf8(body.to_vec()).unwrap();

            if body.contains("\"phase\":\"ready\"") {
                return;
            }

            sleep(Duration::from_millis(25)).await;
        }

        panic!("archive job did not become ready in time");
    }

    async fn wait_for_move_ready(app: axum::Router, status_url: &str) {
        for _ in 0..20 {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(status_url)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();

            assert_eq!(response.status(), StatusCode::OK);

            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let body = String::from_utf8(body.to_vec()).unwrap();

            if body.contains("\"phase\":\"ready\"") {
                return;
            }

            sleep(Duration::from_millis(25)).await;
        }

        panic!("move job did not become ready in time");
    }
}
