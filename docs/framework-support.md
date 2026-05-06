# Framework support

`slash-files-rs` supports multiple Rust web frameworks through feature-gated adapters.

## Supported adapters

### Axum

Feature:

```toml
slash-files-rs = { version = "0.1.0", features = ["axum"] }
```

Public entry points:

- `slash_files::FileServer`
- `slash_files::AxumFileServer`

Example:

```rust
use axum::Router;
use slash_files::{AxumFileServer, FileServerConfig};

let file_server = AxumFileServer::new(
    FileServerConfig::new("./data").with_mount_path("/files"),
);

let app = Router::new().merge(file_server.router());
```

### Poem

Feature:

```toml
slash-files-rs = { version = "0.1.0", features = ["poem"] }
```

Public entry point:

- `slash_files::PoemFileServer`

Example:

```rust
use slash_files::{FileServerConfig, PoemFileServer};

let file_server = PoemFileServer::new(
    FileServerConfig::new("./data").with_mount_path("/files"),
);

let app = file_server.route();
```

### Actix-web

Feature:

```toml
slash-files-rs = { version = "0.1.0", features = ["actix-web"] }
```

Public entry point:

- `slash_files::ActixFileServer`

Example:

```rust
use actix_web::{App, HttpServer};
use slash_files::{ActixFileServer, FileServerConfig};

let file_server = ActixFileServer::new(
    FileServerConfig::new("./data").with_mount_path("/files"),
);

HttpServer::new(move || {
    App::new().service(file_server.clone().scope())
});
```

## Shared behavior

All adapters expose the same mounted behavior:

- HTML shell and HTMX partial routes
- raw file downloads
- preview routes
- batch delete/download/transfer flows
- archive and transfer job status endpoints
- JSON API under `/api`
- static assets under the configured mount path

## Notes on the current implementation

- The public configuration surface is shared across adapters.
- Route layout stays driven by `RoutePaths`, so URLs remain consistent.
- The Axum, Actix-web, and Poem adapters compile independently behind their own feature flags.
- The demo server is wired up with Actix-web and exercises the same mounted UI, API, download, and job flows.

## Support policy

- **Axum**, **Actix-web**, and **Poem** are the current first-class adapters.
- Additional frameworks should be added based on concrete demand, not just theoretical coverage.
- Any new adapter should keep:
  - independent feature gating
  - route/path parity with existing adapters
  - focused parity tests for HTML, raw downloads, JSON API, and job flows

## Feature selection guidance

- Choose **`axum`** if your host app is already on Axum.
- Choose **`actix-web`** if your host app is on Actix-web.
- Choose **`poem`** if your host app is already on Poem.
- Enable only the adapter feature(s) you need.
