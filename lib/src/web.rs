#[cfg(feature = "axum")]
#[path = "web/axum.rs"]
mod axum_adapter;

#[cfg(feature = "axum")]
pub use axum_adapter::axum;

#[cfg(feature = "actix-web")]
#[path = "web/actix_web.rs"]
pub mod actix_web;

#[cfg(feature = "poem")]
#[path = "web/poem.rs"]
pub mod poem;
