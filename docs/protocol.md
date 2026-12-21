# AgentMutex protocol v1

AgentMutex is a cooperative FIFO lock. Ownership and queue liveness are tied to open OS handles, not process IDs. Clients must use the same lock path and queue directory. Labels are diagnostic and must not contain secrets.

## Files and Windows mapping

The legacy lock file is `gpu-focus.lock` beside the PowerShell helper. The legacy queue directory is `%LOCALAPPDATA%/AgentMutex/queue`. The lock is opened read/write, open-or-create, sharing reads only. A successful open is the lease; readers may open with read/write sharing to read its content. A live lease contains compact UTF-8 JSON with `owner`, `pid`, and `startedUtc` (UTC ISO-8601). A clean release truncates it; a crash may leave a stale label. The file is not deleted to release it.

The queue directory contains `gate` and `{seq:012}-{id}.wait`. Open the gate read/write, open-or-create, with no sharing. A sharing violation (Win32 error 32) means retry after about 15 ms; other errors propagate. Hold the gate only during queue scanning, registration and admission. A ticket is created exclusively, opened read/write with read sharing and kept open while waiting. It contains compact UTF-8 JSON with `id`, `seq`, `owner`, `pid`, `queuedUtc`; timestamps are UTC ISO-8601. The ID is a 32-digit hexadecimal GUID. Sequence is one greater than the last live ticket, or one if the queue is empty.

Under the gate, scan ticket paths in lexical order. Try to open each read/write with no sharing: success means the ticket is stale and should be closed and deleted; error 32 means it is live and its label is read. Other errors propagate. A live waiter may attempt the lease only when it is first; a newcomer may attempt it only if the queue is empty. A zero-wait request never registers. A positive-wait request registers if not admitted, then retries about every 250 ms. Expiry is checked before admission for a registered timed waiter. Timeout closes its ticket and reports the holder; cancellation via PowerShell `OnWait` closes its ticket without running the block. The next scan deletes a closed ticket. `OnWait` disables the timed expiry and controls its own polling; returning false cancels.

`-Status` and `-Queue` take the gate and prune stale tickets, but do not register. Status attempts a lease when the queue is empty: success produces `FREE` and immediately closes the lease without changing the label. Otherwise it reads the lock label and returns `BUSY {json}`; if the read is empty and a ticket exists, it uses an object with `owner` set to `Next: <owner>`, the ticket's `pid`, and `queued: true`. If neither label is available it uses `BUSY owner unavailable`. A stale nonempty lock label can therefore appear even when the queue, rather than a holder, prevents admission. Queue returns live ticket objects in order.

Reads can observe empty or partial label writes: writers truncate then write, and readers do not hold the writer's handle. Clients must treat such data as diagnostic, not as evidence of ownership. The helper passes an empty lock label through its fallback and returns a nonempty partial lock label verbatim. It parses live ticket JSON and can fail on malformed partial ticket JSON; it does not silently prune an unreadable live ticket.

## Linux mapping (future)

Use advisory exclusive `flock` for the lease, gate and ticket liveness. A live ticket fails a nonblocking exclusive lock; a successful lock identifies a stale ticket. Readers read labels independently. All clients must cooperate; no Linux backend is implemented yet.

## CLI exit codes

`agentmutex run` returns the child exit code, 75 on acquisition timeout, and 2 for invalid usage. Other operational errors return 1. Its job object terminates descendants before the lease is released after normal child exit. `status --json` returns an object with `status` and, when busy, `holder`; `queue --json` returns an array. Text queue output contains one compact ticket JSON object per line.

The legacy lock default resolves beside the executable; place the executable beside the helper when using the default. Cargo-launched processes set `AGENTMUTEX_TEST_ROOT` and reject defaults. Both explicit paths must resolve beneath the fixture root, including through existing symbolic links. Development runs through Cargo must supply paths beneath this root; standalone builds can use the legacy defaults.

Console control events request job termination and a bounded drain before releasing the lease. A console-close deadline is imposed by Windows. A hard host kill (`TerminateProcess`) immediately releases the lease, so it cannot guarantee that descendants have already exited; `KILL_ON_JOB_CLOSE` still requests their termination.
A process started by an external broker (for example WMI) is outside the job and can outlive it.

Packaged shortcuts must point to the canonical AgentMutex installation. The v1 helper locates its lock beside the script, so a copied helper in another directory creates a different lock and cannot coordinate with the canonical installation.
