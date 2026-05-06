# JSON API

`slash-files-rs` can expose a JSON API alongside the HTMX UI under the same mount path.

If the library is mounted at `/files`, the JSON API lives under `/files/api/...`.

## Overview

The API supports:

- mount discovery and availability
- directory listing
- flattened filename search
- storage usage
- batch delete
- download launch
- cross-mount transfer launch

For actual file bytes, the API reuses the raw file route:

- `GET /files/raw/{path}?mount={mount_id}`

For archive and transfer progress, the API reuses the existing job endpoints:

- `GET /files/download-selected/jobs/{job_id}/status`
- `GET /files/download-selected/jobs/{job_id}/file`
- `GET /files/move-selected/jobs/{job_id}/status`

## Error format

Errors return JSON in this shape:

```json
{
  "error": "Path '/demo.txt' was not found."
}
```

Typical status codes:

- `400` invalid request, invalid path, unavailable move target, destination conflict
- `404` file or path not found
- `503` mount unavailable
- `500` unexpected I/O error

## Endpoints

### `GET /files/api/mounts`

Returns all configured mounts and their availability.

Example response:

```json
{
  "mounts": [
    {
      "id": "data",
      "name": "Data",
      "available": true,
      "error_message": null,
      "browse_url": "/files?mount=data&path=&batch=",
      "raw_url": "/files/raw"
    },
    {
      "id": "archive",
      "name": "Archive",
      "available": false,
      "error_message": "Configured root '/mnt/archive' does not exist or is not a directory.",
      "browse_url": "/files?mount=archive&path=&batch=",
      "raw_url": "/files/raw"
    }
  ]
}
```

### `GET /files/api/entries?mount={mount_id}&path={relative_path}`

Lists a directory.

Optional query params:

- `mount`
- `path`
- `sort=name|size|modified`
- `desc=1`

Example response:

```json
{
  "mount_id": "data",
  "mount_name": "Data",
  "current_path": "nested",
  "current_path_display": "/nested",
  "breadcrumbs": [
    { "name": "Root", "path": "" },
    { "name": "nested", "path": "nested" }
  ],
  "total_entries": 1,
  "entries": [
    {
      "name": "demo.txt",
      "relative_path": "nested/demo.txt",
      "parent_relative_path": "nested",
      "kind": "file",
      "is_directory": false,
      "size_bytes": 5,
      "modified_unix_seconds": 1746560000,
      "size_label": "5 B",
      "modified_label": "2026-05-07 00:00",
      "permissions_label": "644",
      "download_url": "/files/raw/nested/demo.txt?mount=data"
    }
  ],
  "storage_usage": {
    "used_bytes": 123,
    "available_bytes": 456,
    "total_bytes": 579,
    "used_percent": 21,
    "used_label": "123 B",
    "available_label": "456 B",
    "total_label": "579 B"
  }
}
```

### `GET /files/api/search?mount={mount_id}&q={query}`

Searches by filename across the whole mount.

Optional query params:

- `mount`
- `q`
- `sort=name|size|modified`
- `desc=1`

Response shape is similar to directory listing:

```json
{
  "mount_id": "data",
  "mount_name": "Data",
  "query": "png",
  "total_matches": 24,
  "is_truncated": false,
  "entries": [],
  "storage_usage": {
    "used_bytes": 0,
    "available_bytes": 0,
    "total_bytes": 0,
    "used_percent": 0,
    "used_label": "0 B",
    "available_label": "0 B",
    "total_label": "0 B"
  }
}
```

### `GET /files/api/storage?mount={mount_id}`

Returns storage information for one mount.

Example response:

```json
{
  "used_bytes": 123,
  "available_bytes": 456,
  "total_bytes": 579,
  "used_percent": 21,
  "used_label": "123 B",
  "available_label": "456 B",
  "total_label": "579 B"
}
```

### `POST /files/api/delete-selected`

Deletes files or folders.

Request body:

```json
{
  "mount": "data",
  "paths": ["nested/demo.txt", "images"]
}
```

Response:

```json
{
  "deleted_count": 2
}
```

### `POST /files/api/download-selected`

Builds a download plan.

Request body:

```json
{
  "mount": "data",
  "paths": ["nested", "root.txt"],
  "mode": "individual"
}
```

For individual downloads:

```json
{
  "mode": "individual",
  "total_files": 2,
  "files": [
    {
      "relative_path": "nested/demo.txt",
      "download_url": "/files/raw/nested/demo.txt?mount=data"
    }
  ],
  "job_id": null,
  "status_url": null,
  "file_url": null
}
```

For archive downloads, use:

- `"mode": "archive", "structure": "preserve"`
- `"mode": "archive", "structure": "flat"`

Archive response:

```json
{
  "mode": "archive-preserve",
  "total_files": 12,
  "files": [],
  "job_id": "job-1",
  "status_url": "/files/download-selected/jobs/job-1/status",
  "file_url": "/files/download-selected/jobs/job-1/file"
}
```

Then poll `status_url` until `phase` becomes `ready`, and download the archive from `file_url`.

Archive job status shape:

```json
{
  "phase": "archiving",
  "total_files": 12,
  "completed_files": 4,
  "current_label": "Archiving file: /nested/demo.txt",
  "current_percent": 33,
  "status_line": "Archiving file: /nested/demo.txt 4/12",
  "error": null
}
```

### `POST /files/api/move-selected`

Starts a cross-mount transfer.

Request body:

```json
{
  "mount": "data",
  "target_mount": "archive",
  "paths": ["lib/src/main.rs", "images"]
}
```

Response:

```json
{
  "job_id": "move-1",
  "total_items": 7,
  "status_url": "/files/move-selected/jobs/move-1/status",
  "source_mount_id": "data",
  "target_mount_id": "archive"
}
```

Transfer keeps the same relative paths on the target mount. For example:

- `lib/src/main.rs` -> `lib/src/main.rs`

Move job status shape:

```json
{
  "phase": "moving",
  "total_items": 7,
  "completed_items": 3,
  "current_label": "Moving item: /lib/src/main.rs",
  "current_percent": 42,
  "status_line": "Moving item: /lib/src/main.rs 3/7",
  "error": null
}
```

## Downloading a file directly

Use the raw route returned by listing/search/download responses:

```bash
curl -L -O "http://localhost:3000/files/raw/lib/src/main.rs?mount=data"
```

## Example workflow

### Discover mounts

```bash
curl http://localhost:3000/files/api/mounts
```

### List a directory

```bash
curl "http://localhost:3000/files/api/entries?mount=data&path=lib/src"
```

### Search for PNG files

```bash
curl "http://localhost:3000/files/api/search?mount=data&q=png"
```

### Start a structured archive download

```bash
curl -X POST http://localhost:3000/files/api/download-selected \
  -H "content-type: application/json" \
  -d '{
    "mount": "data",
    "paths": ["images", "notes/readme.txt"],
    "mode": "archive",
    "structure": "preserve"
  }'
```

### Start a transfer to another mount

```bash
curl -X POST http://localhost:3000/files/api/move-selected \
  -H "content-type: application/json" \
  -d '{
    "mount": "data",
    "target_mount": "archive",
    "paths": ["lib/src/main.rs"]
  }'
```

Then poll the returned `status_url`.
