use askama::Template;

use crate::{
    config::{Branding, FeatureFlags, RoutePaths, Theme},
    model::{BatchEntry, DirectoryListing, DownloadLauncherEntry, FileEntry, SearchResults},
    preview::PreviewDocument,
};

#[derive(Template)]
#[template(path = "index.html")]
pub struct IndexTemplate<'a> {
    pub branding: &'a Branding,
    pub theme: &'a Theme,
    pub routes: &'a RoutePaths,
}

#[derive(Template)]
#[template(path = "panel.html")]
pub struct PanelTemplate<'a> {
    pub eyebrow: &'a str,
    pub title: &'a str,
    pub message: &'a str,
}

#[derive(Template)]
#[template(path = "browse.html")]
pub struct BrowseTemplate<'a> {
    pub listing: &'a DirectoryListing,
    pub entries: &'a [FileEntry],
    pub batch_entries: &'a [BatchEntry],
    pub batch_serialized: &'a str,
    pub current_path: &'a str,
    pub current_query: &'a str,
    pub selected_relative_path: &'a str,
    pub action_notice: Option<&'a str>,
    pub preview_html: Option<&'a str>,
    pub routes: &'a RoutePaths,
    pub features: &'a FeatureFlags,
}

#[derive(Template)]
#[template(path = "search.html")]
pub struct SearchTemplate<'a> {
    pub results: &'a SearchResults,
    pub entries: &'a [FileEntry],
    pub batch_entries: &'a [BatchEntry],
    pub batch_serialized: &'a str,
    pub current_query: &'a str,
    pub current_path: &'a str,
    pub selected_relative_path: &'a str,
    pub action_notice: Option<&'a str>,
    pub preview_html: Option<&'a str>,
    pub routes: &'a RoutePaths,
    pub features: &'a FeatureFlags,
}

#[derive(Template)]
#[template(path = "preview.html")]
pub struct PreviewTemplate<'a> {
    pub preview: &'a PreviewDocument,
    pub close_url: &'a str,
}

#[derive(Template)]
#[template(path = "download_progress.html")]
pub struct DownloadProgressTemplate<'a> {
    pub branding: &'a Branding,
    pub routes: &'a RoutePaths,
    pub entries: &'a [DownloadLauncherEntry],
    pub batch_serialized: &'a str,
    pub mode_label: &'a str,
    pub total_files: usize,
    pub delete_after_download: bool,
    pub archive_job_status_url: Option<&'a str>,
    pub archive_job_file_url: Option<&'a str>,
}

#[derive(Template)]
#[template(path = "styles.css", escape = "none")]
pub struct StylesCss<'a> {
    pub theme: &'a Theme,
}

#[derive(Template)]
#[template(path = "htmx.min.js", escape = "none")]
pub struct HtmxJs;
