use std::path::PathBuf;

use axum::Router;
use lib::{
    Branding, FileServer, FileServerConfig, PreviewDocument, PreviewHandler, PreviewRequest, Theme,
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
    FileServer::new(
        FileServerConfig::new(root_dir.into())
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
    let app = build_app(".");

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
    use tempfile::tempdir;
    use tokio::time::{Duration, sleep};
    use tower::ServiceExt;
    use zip::ZipArchive;

    use super::build_app;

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
    async fn browse_page_exposes_merged_batch_action_controls() {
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

        assert!(body.contains("Download files individually"));
        assert!(body.contains("Download structured zip"));
        assert!(body.contains("Download flatten zip"));
        assert!(body.contains("Delete after successful download"));
        assert!(body.contains("Run batch action"));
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
}
