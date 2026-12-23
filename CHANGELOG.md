# Changelog

## 1.1.0

- A request can reserve only the GPU or only window focus: `-Resource` in the helper, `--resource` in `agentmutex run` and `status`. No list still means the whole PC.
- `status --json` also reports each resource.
- Protocol v1.1, compatible with v1 clients.
- The window and tray show who holds the GPU and window focus.
- The window shows the version and a link to GitHub.

## 1.0.0

First public release.

- Rust lock core and command-line client (`status`, `queue`, `run`), with a Tauri tray and reservation window.
- Conformance and PowerShell interoperability suites.
- Compatible with the existing PowerShell helper and its scriptblock API: same lock file, label format and queue.
- Windows ZIP release with SHA-256 checksums.
