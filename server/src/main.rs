use std::path::PathBuf;

use actix_web::{App, HttpServer};
use slash_files::{
    ActixFileServer, Branding, FileMount, FileServerConfig, PreviewDocument, PreviewHandler,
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

fn demo_branding() -> Branding {
    Branding::default()
        .with_title("Slash Files Demo")
        .with_tagline("Actix-web demo using the independent framework adapter.")
}

fn build_file_server(root_dir: impl Into<PathBuf>) -> ActixFileServer {
    build_file_server_with_config(
        FileServerConfig::new(root_dir.into())
            .with_mount_path("/files")
            .with_branding(demo_branding())
            .with_theme(Theme::default()),
    )
}

fn build_file_server_with_config(config: FileServerConfig) -> ActixFileServer {
    ActixFileServer::new(
        config
            .with_mount_path("/files")
            .with_branding(demo_branding())
            .with_theme(Theme::default()),
    )
    .with_preview_handler(RustPreviewHandler)
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    let file_server = build_file_server_with_config(FileServerConfig::new(".").with_mounts(vec![
        FileMount::new("data", "Data", "."),
        FileMount::new("archive", "Archive", "./server"),
        FileMount::new("bad", "Bad", "./server/nonexistent"),
    ]));

    HttpServer::new(move || App::new().service(file_server.clone().scope()))
        .bind(("0.0.0.0", 3000))?
        .run()
        .await
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Cursor, time::Duration};

    use actix_web::{App, http::StatusCode, test};
    use tempfile::tempdir;
    use zip::ZipArchive;

    use super::{FileMount, FileServerConfig, build_file_server, build_file_server_with_config};

    #[actix_web::test]
    async fn custom_rust_preview_handler_is_used() {
        let temp_dir = tempdir().unwrap();
        fs::write(temp_dir.path().join("demo.rs"), "fn main() {}\n").unwrap();

        let app =
            test::init_service(App::new().service(build_file_server(temp_dir.path()).scope()))
                .await;

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/files/preview?path=demo.rs")
                .to_request(),
        )
        .await;

        assert_eq!(response.status(), StatusCode::OK);
        let body = String::from_utf8(test::read_body(response).await.to_vec()).unwrap();
        assert!(body.contains("Custom preview"));
        assert!(body.contains("override the library defaults"));
    }

    #[actix_web::test]
    async fn raw_route_serves_source_file() {
        let temp_dir = tempdir().unwrap();
        fs::create_dir_all(temp_dir.path().join("nested")).unwrap();
        fs::write(temp_dir.path().join("nested/demo.rs"), "fn main() {}\n").unwrap();

        let app =
            test::init_service(App::new().service(build_file_server(temp_dir.path()).scope()))
                .await;

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/files/raw/nested/demo.rs")
                .to_request(),
        )
        .await;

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

    #[actix_web::test]
    async fn api_mounts_reports_availability() {
        let data_dir = tempdir().unwrap();
        let missing_root = data_dir.path().join("offline");

        let app = test::init_service(
            App::new().service(
                build_file_server_with_config(FileServerConfig::new(data_dir.path()).with_mounts(
                    vec![
                        FileMount::new("data", "Data", data_dir.path()),
                        FileMount::new("offline", "Offline", &missing_root),
                    ],
                ))
                .scope(),
            ),
        )
        .await;

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/files/api/mounts")
                .to_request(),
        )
        .await;

        assert_eq!(response.status(), StatusCode::OK);
        let body = String::from_utf8(test::read_body(response).await.to_vec()).unwrap();
        assert!(body.contains("\"id\":\"data\""));
        assert!(body.contains("\"available\":true"));
        assert!(body.contains("\"id\":\"offline\""));
        assert!(body.contains("\"available\":false"));
    }

    #[actix_web::test]
    async fn archive_download_preserves_relative_structure() {
        let temp_dir = tempdir().unwrap();
        fs::create_dir_all(temp_dir.path().join("nested/deeper")).unwrap();
        fs::write(temp_dir.path().join("nested/demo.txt"), "demo").unwrap();
        fs::write(temp_dir.path().join("nested/deeper/hero.png"), "png").unwrap();

        let app =
            test::init_service(App::new().service(build_file_server(temp_dir.path()).scope()))
                .await;

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/files/download-selected?mode=archive&structure=preserve&batch=nested")
                .to_request(),
        )
        .await;

        assert_eq!(response.status(), StatusCode::OK);
        let body = String::from_utf8(test::read_body(response).await.to_vec()).unwrap();
        let status_url = extract_attr(&body, "data-archive-status-url=\"");
        let file_url = extract_attr(&body, "data-archive-file-url=\"");

        let mut ready = false;
        for _ in 0..20 {
            let response =
                test::call_service(&app, test::TestRequest::get().uri(&status_url).to_request())
                    .await;
            assert_eq!(response.status(), StatusCode::OK);
            let body = String::from_utf8(test::read_body(response).await.to_vec()).unwrap();
            if body.contains("\"phase\":\"ready\"") {
                ready = true;
                break;
            }
            actix_web::rt::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(ready);

        let response =
            test::call_service(&app, test::TestRequest::get().uri(&file_url).to_request()).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get("content-disposition").unwrap(),
            "attachment; filename=\"slash-files-batch.zip\""
        );

        let body = test::read_body(response).await;
        let mut archive = ZipArchive::new(Cursor::new(body.to_vec())).unwrap();
        let mut names = (0..archive.len())
            .map(|index| archive.by_index(index).unwrap().name().to_string())
            .collect::<Vec<_>>();
        names.sort();
        assert_eq!(names, vec!["nested/deeper/hero.png", "nested/demo.txt"]);
    }

    #[actix_web::test]
    async fn move_selected_transfers_batch_to_other_mount_with_same_relative_path() {
        let data_dir = tempdir().unwrap();
        let archive_dir = tempdir().unwrap();
        fs::create_dir_all(data_dir.path().join("lib/src")).unwrap();
        fs::write(data_dir.path().join("lib/src/main.rs"), "fn main() {}\n").unwrap();

        let app = test::init_service(
            App::new().service(
                build_file_server_with_config(FileServerConfig::new(data_dir.path()).with_mounts(
                    vec![
                        FileMount::new("data", "Data", data_dir.path()),
                        FileMount::new("archive", "Archive", archive_dir.path()),
                    ],
                ))
                .scope(),
            ),
        )
        .await;

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/files/move-selected?mount=data&target_mount=archive&batch=lib%2Fsrc%2Fmain.rs")
                .to_request(),
        )
        .await;

        assert_eq!(response.status(), StatusCode::OK);
        let body = String::from_utf8(test::read_body(response).await.to_vec()).unwrap();
        let status_url = extract_attr(&body, "data-move-status-url=\"");

        let mut ready = false;
        for _ in 0..20 {
            let response =
                test::call_service(&app, test::TestRequest::get().uri(&status_url).to_request())
                    .await;
            assert_eq!(response.status(), StatusCode::OK);
            let body = String::from_utf8(test::read_body(response).await.to_vec()).unwrap();
            if body.contains("\"phase\":\"ready\"") {
                ready = true;
                break;
            }
            actix_web::rt::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(ready);

        assert!(!data_dir.path().join("lib/src/main.rs").exists());
        assert_eq!(
            fs::read_to_string(archive_dir.path().join("lib/src/main.rs")).unwrap(),
            "fn main() {}\n"
        );
    }

    fn extract_attr(body: &str, marker: &str) -> String {
        let start = body.find(marker).unwrap() + marker.len();
        let rest = &body[start..];
        let end = rest.find('"').unwrap();
        rest[..end].to_string()
    }
}
