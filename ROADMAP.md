# AgentMutex roadmap

Ideas and design notes for where the tool goes next. Nothing here is committed work. Move an item to an issue when someone starts it.

## Guiding constraints

- **Cooperative and crash-safe.** Ownership stays tied to an OS handle that Windows releases when the process dies. No heartbeats, no stale-lock cleanup.
- **Backward compatible.** A caller that asks for "the PC" with no resource list must keep today's behavior (one exclusive lock, one FIFO queue).
- **Language-neutral protocol.** Any client, in any language, should be able to take part by following the same file layout. Write the protocol down before adding a second implementation.
- **No secrets in labels.** Owner labels are visible to everyone who can read the status.

The decided direction (Rust core and CLI, Tauri UI, Linux later) and architecture notes are in [docs/REWRITE-PLAN.md](docs/REWRITE-PLAN.md). The sections below keep the original ideas and trade-offs.

## 1. Nicer UI

- Redesign the window for touch and glanceable use: large status banner, holder card (owner, elapsed time, PID), queue as a list of cards with a cancel button on your own entries.
- Use the AgentMutex icon for the tray and window (`assets/icon.svg`, plus a multi-size `.ico`). Keep the colour-coded state (free, in use, waiting, locked for you) and add a high-contrast mode.
- Light and dark themes that follow Windows.
- Optional toast or sound when "Lock when free" is granted, and when a long hold passes a configurable limit.
- Per-resource view once resources exist (see section 4).
- Keep the touch rules that exist today: no hover-only controls, cancel a tap by lifting outside the control, remembered position, off-screen recovery.

## 2. More configurability

A single config file (JSON or TOML) with sane defaults and per-user overrides:

- Lock and queue directory (default `%LOCALAPPDATA%\AgentMutex`), so one machine can run several independent pools.
- Default wait time, maximum hold time (advisory warning, never a forced release), label length limit.
- Queue policy: strict FIFO (today), or FIFO with priority for manual reservations.
- UI: theme, start hidden, always on top, window size, notifications.
- Resource definitions (section 4).
- Machine-readable status (`-Status -AsJson`) and an exit-code contract for scripts.
- Environment variable overrides (for example `AGENTMUTEX_DIR`) so CI and agents need no flags.

## 3. Native clients

The Rust CLI and Tauri UI ship alongside the PowerShell helper. Future work includes Linux support and maintaining protocol interoperability across clients.

## 4. More resources

**Done:** two exclusive resources, `gpu` and `focus`, in the protocol, the helper, the CLI and the core library, with per-resource queueing and holders (see [docs/protocol.md](docs/protocol.md)). Showing them in the UI is next. The rest of this section is still open: more resource names, counted and shared resources, configuration and discovery.

Today there is one implicit resource: "desktop and GPU". Goal: let a caller name what it needs, and show it clearly.

### Resource model

- **Named resources**, for example `gpu:0`, `gpu:1`, `display` (foreground focus and input), `disk:D`, `cpu`, `audio`, `network`.
- **Two kinds**:
  - *Exclusive* resources (GPU, display, a drive under benchmark): one holder at a time, as now.
  - *Counted* resources (CPU cores, memory budget): a capacity N, and a request takes k units.
- **Sets**: a request lists several resources, for example `-Resource gpu:0,display` or `-Resource cpu=8`. The default with no list is the legacy `desktop` resource, so existing callers do not change.
- **Modes**: exclusive (default) and shared, for example several read-only captures sharing a GPU while a benchmark is excluded.

### Admission and fairness

- One short admission gate (as today) decides every request, so there is no deadlock from lock ordering.
- A request is admitted when every resource in its set is available **and** no earlier waiting request conflicts with it. Non-conflicting later requests may pass earlier ones, but never past a conflicting one. This avoids starvation of big requests.
- Each queue ticket records its resource set, so the UI can show who waits for what.
- Ownership stays a held OS handle per resource (one lease file per exclusive resource, N slot files or a count file for counted ones).

### Discovery and config

- A resource inventory in the config file. Optional auto-discovery of GPUs (DXGI adapters) and fixed drives to propose defaults.
- Aliases, so teams can say `gpu` and mean `gpu:0`.

### UI representation

- A card or lane per resource: current holder, elapsed time, queue chips.
- A request view that shows which resources it waits on and which holder blocks it.
- A compact matrix (requests by resources) for the queue, and a filter by resource.
- Manual reservation lets you pick resources (preset: "whole PC").

### Open questions

- How to model "shared" holders in the status output.
- Whether CPU and memory budgets belong in this tool or in a job scheduler. Keep them advisory.
- Per-resource maximum hold times.

## 5. Project hygiene

- Windows CI that runs the isolated queue test and lints the scripts.
- A protocol document (`docs/protocol.md`) and a short agent prompt snippet that other agent tools can copy.
- Scan the repository and history for personal data before every public push.
- Generalise the owner label convention (`project / test`) and document it.

## 6. Queue and lock logging

- Record timestamped queue and lock events, including when a request joins the queue, acquires or releases the lock, times out, or is canceled. Use the event history to investigate contention and measure wait and hold times.
