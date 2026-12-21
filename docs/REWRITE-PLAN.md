# Architecture notes

AgentMutex 1.0 supports Windows. The Rust workspace contains a shared core and a CLI; the Tauri 2 application uses that core with a Svelte 5 frontend. The PowerShell helper remains a supported independent protocol client.

The clients share the lock and queue formats documented in [protocol.md](protocol.md). The lock is held by an OS handle, and queue tickets use handle ownership for liveness. The default lock is beside the helper or executable; the queue is in the current user's local application data. Clients must use the same paths to coordinate. Conformance and interoperability tests exercise the shared contract in isolated directories.

The CLI holds a Windows job while its child runs. The UI provides status, manual reservation, and tray controls. Linux support and multiple resources are future work; see the [roadmap](../ROADMAP.md).
