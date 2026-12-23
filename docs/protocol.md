# AgentMutex protocol v1.1

AgentMutex is a cooperative FIFO lock. Ownership and queue liveness are tied to open OS handles, not process IDs. Clients must use the same lock path and queue directory. Labels are diagnostic and must not contain secrets.

## Resources

There are two resources, `gpu` and `focus`, and that order is canonical. A request names a non-empty set of them; duplicates collapse, and clients reject unknown names and empty lists. A request with no list asks for both. Asking for both explicitly is the same request: the whole PC, which behaves and is stored exactly as in v1. A request for one resource is *partial*. Two requests conflict when their sets intersect.

## Files and Windows mapping

The lock file (`L` below) is `gpu-focus.lock` beside the PowerShell helper. Resource files are `L.gpu` and `L.focus` (`gpu-focus.lock.gpu`, `gpu-focus.lock.focus`). The queue directory is `%LOCALAPPDATA%/AgentMutex/queue`. None of the lock or resource files is ever deleted.

The queue directory contains `gate` and `{seq:012}-{id}.wait`. Open the gate read/write, open-or-create, with no sharing. A sharing violation (Win32 error 32) means retry after about 15 ms; other errors propagate. Hold the gate only during queue scanning, registration, admission and status probes.

## Leases

A lease is a set of open handles, acquired under the gate. A sharing violation on any step means busy: close whatever was opened and leave no handle behind. Other errors propagate.

**Whole PC.** Open `L` read/write, open-or-create, sharing reads only. A successful open is the lease. Write the label to `L`, with no `resources` field.

**Partial**, for resource `R`:

1. Open `L.R` read/write, open-or-create, sharing reads only.
2. Try to open `L` read/write, open-or-create, sharing reads only. If that works, nobody holds `L`, so any label in it was left by a crash: truncate it and close. A sharing violation here is not an error. Readers of the label (read access, share read/write) do not block this open.
3. Open `L` with read access only, open-or-create, sharing reads only.

Keep the handles from steps 1 and 3 for the life of the lease, and write the label, with `"resources":["R"]`, to `L.R`. Never write a partial label to `L`. Some runtimes refuse open-or-create without write access; step 2 has already created the file when it was missing.

Handles that only read `L` and share reads coexist, so GPU and focus holders do not block each other. They block a read/write open of `L`, and a read/write holder blocks them, so `L` is an OS-enforced shared/exclusive lock.

A label is compact UTF-8 JSON with `owner`, `pid`, `startedUtc` (UTC ISO-8601) and, for partial leases, `resources`. A clean release truncates the labelled file and closes the handles. After a crash Windows closes the handles and the label stays behind, so a label alone is never evidence of ownership.

## Queue

A ticket is created exclusively, opened read/write with read sharing and kept open while waiting. It contains compact UTF-8 JSON with `id`, `seq`, `owner`, `pid`, `queuedUtc` and, for partial requests only, `resources`. Timestamps are UTC ISO-8601. The ID is a 32-digit hexadecimal GUID. Sequence is one greater than the last live ticket, or one if the queue is empty.

A missing `resources` field means both. If the field in a live ticket is anything other than a non-empty array of known names (an unknown name, another type, `null`, an empty array), treat the ticket as asking for both. Do not fail on it and do not ignore it.

Under the gate, scan ticket paths in lexical order. Try to open each read/write with no sharing: success means the ticket is stale and should be closed and deleted; error 32 means it is live and its label is read. Other errors propagate.

## Admission

A request may attempt its lease only if no earlier live ticket conflicts with it. For a newcomer every live ticket is earlier. So a focus request may pass a waiting GPU request, but nothing passes an earlier whole-PC waiter, which therefore cannot starve.

A zero-wait request never registers. A positive-wait request registers if not admitted, then retries about every 250 ms. Expiry is checked before admission for a registered timed waiter. Timeout closes its ticket and reports the holder; cancellation via PowerShell `OnWait` closes its ticket without running the block. The next scan deletes a closed ticket. `OnWait` disables the timed expiry and controls its own polling; returning false cancels.

## Status and queue

Both take the gate and prune stale tickets, but do not register. Status never writes to or truncates a label.

**Live holders** are found by handle conflicts. To test whether a file is held for writing, open the existing file with read access, sharing reads only, and close it at once: error 32 means held, and a missing file means free. If `L` is held for writing, there is a whole-PC holder, which holds both resources, and its label is in `L`. Otherwise each held `L.R` is a partial holder of `R`, with its label in `L.R`.

Status for a set (both, when no resource is given) is `FREE` only if no live ticket conflicts with the set, no live holder holds a resource in it and, for both, `L` can be opened as a whole-PC lease (close it again without writing). So unfiltered status is `FREE` only when nothing is held and nothing is queued. Otherwise it is `BUSY` followed by one of:

- the label of the blocking holder. If two separate partial holders block, this is the `gpu` label with one added member, `"holders":[<gpu label>,<focus label>]`;
- with no readable holder label, an object for the first conflicting waiter: `owner` set to `Next: <owner>`, the ticket's `pid`, and `queued: true`;
- `owner unavailable`.

Queue returns live ticket objects in order.

Releases do not take the gate and readers do not hold the writer's handle, so reads can observe empty or partial labels. Treat them as diagnostic. The helper returns a nonempty partial label verbatim. It parses live ticket JSON and can fail on malformed partial ticket JSON; it does not silently prune an unreadable live ticket.

## Compatibility with v1 clients

A v1 client knows only the whole PC: it opens `L` read/write and treats every ticket as ahead of or behind its own, in strict FIFO order.

- A v1 holder and any partial holder exclude each other through `L`, in both directions.
- v1 tickets have no `resources` field, so v1.1 clients treat them as whole-PC waiters. v1 clients ignore the extra field in partial tickets.
- A v1 waiter waits until it is first, even behind a ticket it would not conflict with. This is conservative.
- While only partial holders exist, `L` is empty, so v1 status reports `owner unavailable` or the next waiter.

## Linux mapping (future)

Use advisory exclusive `flock` for the lease, gate and ticket liveness. A live ticket fails a nonblocking exclusive lock; a successful lock identifies a stale ticket. Readers read labels independently. All clients must cooperate; no Linux backend is implemented yet.

## CLI exit codes

`agentmutex run` returns the child exit code, 75 on acquisition timeout, and 2 for invalid usage. Other operational errors return 1. Its job object terminates descendants before the lease is released after normal child exit. `run` and `status` accept `--resource gpu|focus`, repeated or comma-separated; an invalid value is invalid usage. `status --json` returns an object with `status` and, when busy, `holder`, both for the requested set, plus `resources`, an object with `gpu` and `focus` members of the same shape; `queue --json` returns an array. Text queue output contains one compact ticket JSON object per line.

The legacy lock default resolves beside the executable; place the executable beside the helper when using the default. Cargo-launched processes set `AGENTMUTEX_TEST_ROOT` and reject defaults. Both explicit paths, and the resource files, must resolve beneath the fixture root, including through existing symbolic links. Development runs through Cargo must supply paths beneath this root; standalone builds can use the legacy defaults.

Console control events request job termination and a bounded drain before releasing the lease. A console-close deadline is imposed by Windows. A hard host kill (`TerminateProcess`) immediately releases the lease, so it cannot guarantee that descendants have already exited; `KILL_ON_JOB_CLOSE` still requests their termination.
A process started by an external broker (for example WMI) is outside the job and can outlive it.

Packaged shortcuts must point to the canonical AgentMutex installation. The helper locates its lock beside the script, so a copied helper in another directory creates a different lock and cannot coordinate with the canonical installation.
