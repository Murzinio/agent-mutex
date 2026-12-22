# Contributing to AgentMutex

Thanks for helping. Bug reports, fixes, tests and documentation are all welcome. For anything larger than a small fix, open an issue first so we can agree on the approach.

## Build and test

You need stable Rust (MSVC toolchain, with the Visual Studio C++ build tools), Node 22 or newer, PowerShell 7.4 or newer, and `cargo-tauri` 2.13 (`cargo install tauri-cli --version 2.13.1 --locked`). WebView2 ships with Windows 11. See [Build from source](README.md#build-from-source) for the build commands.

Run the same checks as CI before you open a pull request:

```powershell
cd ui
npm ci
npm run check
npm test
npm run build
cd ..
pwsh -NoProfile -File scripts/Format.ps1 -Check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
pwsh -NoProfile -File tests/conformance/Test-Conformance.ps1
cargo build --locked -p agentmutex
pwsh -NoProfile -File tests/interop/Test-Interop.ps1
pwsh -NoProfile -File scripts/Test-PersonalData.ps1
```

Cargo tests run against an isolated lock and queue under `target/agentmutex-test-root` (see `.cargo/config.toml`), so they do not touch a real installation. Do not point tests at the real lock.

## Formatting

Install the formatting-only toolchain with `rustup toolchain install nightly-2026-12-01 --profile minimal --component rustfmt` and PowerShell module with `Install-Module PSScriptAnalyzer -RequiredVersion 1.24.0 -Scope CurrentUser`. Run `npm ci` in `ui`, then run `pwsh -NoProfile -File scripts/Format.ps1` from the repository root. Add `-Check` to report unformatted files without changing them. Builds and tests continue to use stable Rust.

## Project layout

| Path | Contents |
| --- | --- |
| `crates/core/` | Lock, queue and FIFO logic (`agentmutex-core`). |
| `crates/cli/` | The `agentmutex` command-line client and Windows job handling. |
| `ui/` | The Svelte frontend; `ui/src-tauri/` is the Tauri backend (`agentmutex-ui`). |
| `Invoke-AgentMutex.ps1` and other root `*.ps1` | The PowerShell helper and tray, the default entry point for agents. |
| `tests/conformance/`, `tests/interop/` | Scenarios shared by the PowerShell and Rust clients, and the cross-client interoperability test. |
| `docs/protocol.md` | The lock and queue file format. |

## Rules that matter

- **The file formats are a compatibility contract.** The lock path, the label JSON, the queue directory and the ticket format are shared by the PowerShell helper and the Rust clients. Do not change them without updating [docs/protocol.md](docs/protocol.md) and the shared conformance scenarios, and expect extra review.
- **Keep behaviour identical across clients.** A change to queue or lock behaviour needs a conformance scenario that both the PowerShell and the Rust runner pass.
- **The lock is cooperative.** Do not add anything that deletes, renames or edits a live lock file, or that bypasses a busy lock.
- **No personal data.** Do not commit real paths, usernames, email addresses, host names, tokens or screenshots showing them. `scripts/Test-PersonalData.ps1` scans tracked files for emails and user-profile paths; set `AGENTMUTEX_OWNER_HANDLE` to also check for a handle.
- **Do not commit build output.** `target/`, `ui/dist/`, `ui/node_modules/`, `dist-release/` and installed executables stay out of the repository. If `cargo tauri build` rewrites files in `ui/src-tauri/gen/schemas/` only by line endings, revert them.
- **Keep `Cargo.lock` and `ui/package-lock.json` in sync** with your manifests; CI builds with `--locked`.

## Pull requests

- Branch from `main`, keep each pull request focused, and describe what changed and why.
- Add or update tests for behaviour changes. Frontend changes should keep `npm run check` clean.
- Use short, imperative commit subjects ("Fix stale ticket cleanup").
- By contributing you agree to license your work under the [MIT license](LICENSE).
- AI-assisted contributions are fine. You are responsible for the result: read, run and understand what you submit, and name the tool or model in a `Co-Authored-By` commit trailer.
- Linux support is planned but not started; see [docs/REWRITE-PLAN.md](docs/REWRITE-PLAN.md) before working on it.
