<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <img alt="AgentMutex" src="assets/logo-light.svg" width="480">
  </picture>
</p>

<p align="center"><b>One PC, one test at a time.</b></p>

AgentMutex coordinates cooperating Windows tasks that need exclusive access to the desktop and GPU. It cannot stop applications that ignore the lock. Linux support is planned; see [the rewrite plan](docs/REWRITE-PLAN.md).

<p align="center">
  <img alt="AgentMutex window while one task holds the GPU, another holds window focus, and two requests wait" src="docs/images/window-in-use.png" width="260">
  &nbsp;
  <img alt="AgentMutex window while your own request waits in the queue behind them" src="docs/images/window-waiting.png" width="260">
</p>

## Use cases

Some work needs the whole machine, not just a CPU core: the GPU, the screen, and the foreground window. Two such jobs running at once corrupt each other's results. AgentMutex makes them take turns.

- **Several AI agents testing a game.** Each agent launches the game, runs its in-game tests, captures frames or drives the window. Two games on one GPU skew frame timings, and two tasks fighting for focus send keystrokes to the wrong window. Every agent wraps its test in the lock, so the tests run one after another in arrival order.
- **Using the PC while agents work.** Press **Lock** in the window and the PC is reserved for you. The running test finishes, queued agents wait, and nothing grabs focus or the GPU until you release it. Release it and the agents continue in order.
- **GPU captures, benchmarks and replays.** Profilers, frame captures and performance runs are only meaningful with the GPU to themselves.
- **UI and window-focus automation.** Anything that sends input to the foreground window needs the foreground to stay put.
- **Visibility.** The window and tray show who holds the PC, the GPU or window focus, what they are doing and who is waiting, so nobody has to guess why a test is slow to start.

Builds, CPU-only checks and analysis do not need the lock and should run outside it.

## Set up your AI agents

Every agent that runs game, GPU or foreground-window tests must use the same canonical helper (`C:\tools\agent-mutex\Invoke-AgentMutex.ps1` in the examples; adjust the path). Paste one of these prompts into the agent. Agents that start helpers or workers must pass the rule on.

**Install and configure (first time).** Give this to one agent on the machine:

```text
Install AgentMutex, the shared lock for game, GPU and window-focus tests on this machine.
1. Download the latest Windows ZIP and SHA256SUMS.txt from https://github.com/Murzinio/agent-mutex/releases (repository: https://github.com/Murzinio/agent-mutex).
2. Verify the ZIP's SHA-256 against SHA256SUMS.txt. Stop and report if it does not match.
3. Extract it so Invoke-AgentMutex.ps1 is at C:\tools\agent-mutex\Invoke-AgentMutex.ps1 (follow the Install section of the README at https://github.com/Murzinio/agent-mutex#install). Do not copy the helper anywhere else; a second copy creates a second, separate lock.
4. Run `& 'C:\tools\agent-mutex\Invoke-AgentMutex.ps1' -Status` in PowerShell 7 and confirm it prints FREE.
5. Add the rule below to my global agent instructions file for every agent I use (for example CLAUDE.md, AGENTS.md or GEMINI.md), then show me what you changed.
Do not take the lock while installing and do not edit or delete gpu-focus.lock.
```

**Rule for agent instructions (existing agents and workers).** Add this to your global instructions or paste it into a running session:

```text
Use the shared PowerShell 7 mutex at C:\tools\agent-mutex\Invoke-AgentMutex.ps1 for every game launch, GPU test (including WARP), GPU capture or replay, and foreground-window or input test. Assign the helper path to $mutex, then run:
  & $mutex -Owner 'project / test' -WaitSeconds 600 -Run { ... }
Inside the block: check for existing test processes, run the test synchronously, wait for every child process, and finish cleanup before the block returns. Keep the whole operation in one PowerShell invocation and never acquire the lock recursively.
The default takes the whole PC; keep it for benchmarks, timing-sensitive and in-game tests, and when unsure. Add -Resource gpu only for offscreen work (training, compute, headless rendering), or -Resource focus only for UI automation that barely uses the GPU.
Keep builds, CPU-only checks, log analysis and reporting outside the lock, and release immediately after the test and cleanup, including between separate runs. Never hold it across idle sessions or waits for approval, readiness or retries.
If acquisition times out, keep the test pending, do independent work, and retry with bounded waits until the lock is available. Never bypass the lock, never delete, rename or edit gpu-focus.lock, and never record a failure just because the lock was busy.
Keep owner labels short and free of secrets. Give your workers and subagents this same rule.
```

For Claude Code, Codex, Gemini CLI and similar tools, the instructions file is the one the tool reads on every start (for example `~/.claude/CLAUDE.md` or `AGENTS.md`).

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/workflow-dark.svg">
  <img alt="Clients join a FIFO queue for one exclusive lock, run a test, and release it for the next waiter" src="docs/images/workflow-light.svg" width="800">
</picture>

- Agents and people share one FIFO queue; a timed-out or cancelled waiter leaves it. The queue lives in the current Windows user account’s `%LOCALAPPDATA%`, so participants in different accounts are not queued together.
- A request takes the whole PC by default, so one holder has it; see [Choosing resources](#choosing-resources). Release admits the next ticket.
- The lease ends when the block returns or Windows closes the handle after a crash.
- Keep game, GPU, capture and window-focus tests inside; builds, CPU-only work and analysis stay outside.
- The lock is cooperative: every participant must use it.

## Install

Download the Windows ZIP and `SHA256SUMS.txt` from the release. In PowerShell, compare the ZIP's hash to its entry in that file:

```powershell
Get-FileHash -Algorithm SHA256 .\AgentMutex-v1.1.0-windows-x64.zip
```

From the folder containing the verified ZIP, run these PowerShell commands for a fresh installation. They put `Invoke-AgentMutex.ps1` directly in `C:\tools\agent-mutex`.

```powershell
$parent = 'C:\tools'
$archiveName = 'AgentMutex-v1.1.0-windows-x64'
$expanded = Join-Path $parent $archiveName
$install = Join-Path $parent 'agent-mutex'
if ((Test-Path -LiteralPath $expanded) -or (Test-Path -LiteralPath $install)) {
    throw 'The extraction or installation folder already exists.'
}
Expand-Archive -LiteralPath ".\$archiveName.zip" -DestinationPath $parent -ErrorAction Stop
Rename-Item -LiteralPath $expanded -NewName 'agent-mutex' -ErrorAction Stop
```

The executables are unsigned, so Windows SmartScreen may show a warning. PowerShell 7.4 or newer is required for the helper.

Use one canonical installation for all participants: the lock file is located beside `Invoke-AgentMutex.ps1`. Copying the helper elsewhere creates a separate lock. Launch `agentmutex-ui.exe` from that folder for the tray and reservation window.

## Agent use

The PowerShell helper remains the default for agents. Hold the lock until the test processes exit and cleanup completes; keep builds and offline analysis outside it.

```powershell
$mutex = 'C:\tools\agent-mutex\Invoke-AgentMutex.ps1'
& $mutex -Owner 'project / test' -WaitSeconds 600 -Run {
    # Run the test synchronously and wait for cleanup here.
}
& $mutex -Status
& $mutex -Queue
```

If the wait times out, keep the test pending and retry. Never bypass the lock. Windows releases the handle if the holder exits; do not delete the lock file.

## Choosing resources

A request takes the whole PC unless it names `gpu`, `focus` or both. One task can hold the GPU while another holds window focus.

| Work | Take |
| --- | --- |
| Benchmarks, timing-sensitive and in-game tests | both (default) |
| Offscreen work: training, compute, headless rendering | `gpu` |
| UI automation that barely uses the GPU | `focus` |
| Unsure | both |

```powershell
& $mutex -Owner 'project / train' -Resource gpu -WaitSeconds 600 -Run { ... }
& $mutex -Status -Resource focus
.\agentmutex.exe run --owner 'project / ui test' --resource focus --wait 600 -- pwsh -NoProfile -File ui-test.ps1
.\agentmutex.exe status --resource gpu
```

The window shows one card per holder, tagged GPU, Focus or Whole PC, and tags queued GPU or focus requests. Its own lock button always takes the whole PC.

Waiters still go in arrival order: a later request passes an earlier one only if they share no resource. Clients older than this feature always take the whole PC and stay mutually exclusive with everything.

## Build from source

You do not need to build anything to use AgentMutex. The release ZIP contains the executables, and the PowerShell helper (`Invoke-AgentMutex.ps1`) is a plain script. Build only to change the code or run an unreleased version.

Requirements: Windows with PowerShell 7.4 or newer, stable Rust with the MSVC toolchain (and the Visual Studio C++ build tools), Node 22 or newer, and the Tauri CLI (`cargo install tauri-cli --version 2.13.1 --locked`). WebView2 ships with Windows 11.

```powershell
# CLI: target\release\agentmutex.exe
cargo build --release --locked -p agentmutex

# Desktop UI: target\release\agentmutex-ui.exe
cd ui
npm ci
cargo tauri build --no-bundle -- --locked

# Run the UI in development mode
cargo tauri dev

# Build the release ZIP and SHA256SUMS.txt in dist-release\
cd ..
pwsh -NoProfile -File scripts/Build-Release.ps1 -Tag v1.1.0
```

Copy a built executable into the installation folder next to `Invoke-AgentMutex.ps1`; the CLI and UI find the shared lock from there.

## Contributing

Bug reports, fixes and tests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks to run, the project layout and the rules (the lock and queue file formats are a compatibility contract). See [SECURITY.md](SECURITY.md) for private vulnerability reporting.

## Toolstack

| Layer | Technology | Used for |
| --- | --- | --- |
| Lock helper | PowerShell 7 (`Invoke-AgentMutex.ps1`) | The default agent entry point. It wraps a command in the lock, and its file formats are the compatibility contract. |
| Core library (`agentmutex-core`) | Rust 2024 | Lock, queue and FIFO logic shared by the CLI and the UI. |
| | `serde`, `serde_json` | Reading and writing the lock label and queue ticket JSON. |
| | `uuid` | Unique ticket ids. |
| CLI (`agentmutex`) | Rust, `clap` | `status`, `queue` and `run` commands, argument parsing and exit codes. |
| | `windows-sys` | Win32 file sharing for the lease, Job Objects that kill a command's whole process tree on release, and console signal handling. |
| Desktop UI (`agentmutex-ui`) | Tauri 2 (Rust backend, WebView2) | A small native window and tray app. |
| | `tauri-plugin-single-instance` | Reopens the existing window instead of starting a second copy. |
| | `tauri-plugin-window-state` | Remembers the window position. |
| | `tauri-plugin-notification` | Desktop notifications when the lock is granted to you. |
| | `tempfile` | Atomic writes of the preferences file (and test fixtures). |
| UI frontend | Svelte 5, TypeScript, Vite | The status, queue and reservation screens, bundled by Vite. |
| | Vitest, `svelte-check` | Frontend unit tests and type checking. |
| Build and release | GitHub Actions, `tauri-cli`, PowerShell scripts | CI on every push, and a tag-triggered build that produces the zip and `SHA256SUMS.txt`. `scripts/Test-PersonalData.ps1` scans for personal data. |

The Rust core and CLI use only the standard library plus the crates above. The Linux backend is planned: the core needs a `flock`-based implementation, and the CLI needs process-group handling in place of Job Objects.

## CLI

Run the executable from the installation folder:

```powershell
.\agentmutex.exe status
.\agentmutex.exe queue --json
.\agentmutex.exe run --owner 'project / test' --wait 600 -- pwsh -NoProfile -Command 'Get-Date'
```

`status` also accepts `--json`. `run` returns 75 if the lock is busy after waiting, 2 for usage errors, or the child process exit code. The CLI and UI use the same lock as the helper when installed together.

## AI-assisted development

AgentMutex was built with AI coding assistants, directed and accepted by the maintainer. Commits carry `Co-Authored-By` trailers naming the model that wrote them.

| Model | Role |
| --- | --- |
| Claude Opus 5.5 (Anthropic) | Early PowerShell helper work and repository setup. |
| Claude Sonnet 5.5 (Anthropic) | Coordination, the original PowerShell helper and tray, the rewrite plan, merges, documentation, logo, release process and verification. |
| GPT-6.1 Terra (OpenAI) | Rust core and CLI, the Tauri and Svelte UI, UI design (tokens, mockups, tray icons), the workflow diagram, tests and conformance fixtures. |
| GPT-6.2 Sol (OpenAI) | Windows job-object process creation and drain handling, release hardening fixes. |
| Gemini 4 Neon (Google) | Independent review of the code and the release, with no commits. |

Models can be wrong. The Rust and PowerShell implementations are checked against each other by shared conformance tests and an interoperability test, but treat the lock as cooperative tooling, not a security boundary.

Licensed under the [MIT license](LICENSE).
