pub mod config;
pub mod fs;
pub mod model;
pub mod preview;
pub mod templates;
pub mod web;

pub use config::{Branding, FeatureFlags, FileServerConfig, RoutePaths, Theme};
pub use fs::{DeleteSummary, FileAsset, FileService, FileServiceError};
pub use model::{
    BatchEntry, Breadcrumb, DirectoryListing, DownloadLauncherEntry, FileEntry, FileKind,
    SearchResults,
};
pub use preview::{PreviewDocument, PreviewHandler, PreviewRegistry, PreviewRequest};
#[cfg(feature = "axum")]
pub use web::axum::FileServer;
