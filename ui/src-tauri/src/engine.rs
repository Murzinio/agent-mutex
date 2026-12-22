use agentmutex_core::{Acquire, Lease, Settings, Status, TicketLabel};
use serde::Serialize;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const OWNER: &str = "Manual / PC in use";
#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode
{
    Idle,
    Waiting,
    Held,
}
struct Shared
{
    mode: Mode,
    error: Option<String>,
    label: Option<serde_json::Value>,
}
struct ResetMode(Arc<Mutex<Shared>>);
impl Drop for ResetMode
{
    fn drop(&mut self)
    {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.mode = Mode::Idle;
        state.label = None;
        if thread::panicking()
        {
            state.error = Some("Reservation worker panicked".into());
        }
    }
}
struct HeldLease
{
    lease: Option<Lease>,
    shared: Arc<Mutex<Shared>>,
}
impl Drop for HeldLease
{
    fn drop(&mut self)
    {
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lease) = self.lease.take()
            && let Err(e) = lease.release()
        {
            state.error = Some(e.to_string());
        }
        state.mode = Mode::Idle;
        state.label = None;
    }
}
pub struct Engine
{
    settings: Settings,
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
    worker: Mutex<Option<JoinHandle<()>>>,
    on_grant: Arc<dyn Fn() + Send + Sync>,
}
/// Stop the reservation without allowing a stalled worker to block process exit.
pub fn shutdown_bounded(engine: Arc<Engine>, timeout: Duration) -> bool
{
    let (send, receive) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = send.send(engine.stop());
    });
    matches!(receive.recv_timeout(timeout), Ok(Ok(())))
}
/// Shared tray exit path; invoke the exit callback even if cleanup exceeds its deadline.
pub fn request_exit(engine: Arc<Engine>, timeout: Duration, exit: impl FnOnce() + Send + 'static)
{
    thread::spawn(move || {
        shutdown_bounded(engine, timeout);
        exit();
    });
}
#[derive(Serialize, Clone)]
pub struct Snapshot
{
    pub status: &'static str,
    pub holder: Option<serde_json::Value>,
    pub queue: Vec<TicketLabel>,
    pub mode: Mode,
    pub pid: u32,
    pub error: Option<String>,
    pub topmost: bool,
    pub notify: bool,
}
impl Engine
{
    pub fn new(settings: Settings) -> Self
    {
        Self::with_grant_callback(settings, || {})
    }
    pub fn with_grant_callback(
        settings: Settings,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> Self
    {
        Self {
            on_grant: Arc::new(callback),
            settings,
            shared: Arc::new(Mutex::new(Shared {
                mode: Mode::Idle,
                error: None,
                label: None,
            })),
            cancel: Arc::new(AtomicBool::new(false)),
            worker: Mutex::new(None),
        }
    }
    pub fn reserve(&self) -> Result<(), String>
    {
        let mut worker = self.worker.lock().map_err(|e| e.to_string())?;
        if self.shared.lock().map_err(|e| e.to_string())?.mode != Mode::Idle
        {
            return Err("A request is already active".into());
        }
        if let Some(old) = worker.take()
        {
            old.join().map_err(|_| "Worker failed")?;
        }
        self.cancel.store(false, Ordering::SeqCst);
        {
            let mut s = self.shared.lock().map_err(|e| e.to_string())?;
            s.mode = Mode::Waiting;
            s.error = None;
        }
        let settings = self.settings.clone();
        let shared = self.shared.clone();
        let cancel = self.cancel.clone();
        let on_grant = self.on_grant.clone();
        *worker = Some(thread::spawn(move || {
            let _reset = ResetMode(shared.clone());
            let mut waited = false;
            let result =
                agentmutex_core::acquire_with_cancel_flag(&settings, OWNER, &cancel, &mut || {
                    waited = true;
                    thread::sleep(Duration::from_millis(100));
                    !cancel.load(Ordering::SeqCst)
                });
            match result
            {
                Ok(Acquire::Acquired(lease)) =>
                {
                    let label = lease.label().and_then(|l| serde_json::to_value(l).ok());
                    let _held = HeldLease {
                        lease: Some(lease),
                        shared: shared.clone(),
                    };
                    if !cancel.load(Ordering::SeqCst)
                    {
                        {
                            let mut state = shared.lock().unwrap();
                            state.mode = Mode::Held;
                            state.label = label;
                        }
                        if waited
                        {
                            on_grant();
                        }
                    }
                    while !cancel.load(Ordering::SeqCst)
                    {
                        thread::sleep(Duration::from_millis(50));
                    }
                }
                Ok(Acquire::Cancelled) => (),
                Ok(Acquire::Busy(_)) => unreachable!(),
                Err(e) => shared.lock().unwrap().error = Some(e.to_string()),
            }
        }));
        Ok(())
    }
    pub fn stop(&self) -> Result<(), String>
    {
        let mut slot = self.worker.lock().map_err(|e| e.to_string())?;
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(worker) = slot.take()
        {
            worker.join().map_err(|_| "Worker failed")?;
            // Closing the ticket makes it stale; scanning removes the file before returning.
            if let Err(e) =
                agentmutex_core::queue_with_timeout(&self.settings, Duration::from_millis(250))
                && e.kind() != std::io::ErrorKind::Interrupted
            {
                return Err(e.to_string());
            }
        }
        Ok(())
    }
    pub fn snapshot(&self, topmost: bool, notify: bool) -> Result<Snapshot, String>
    {
        let shared = self.shared.lock().map_err(|e| e.to_string())?;
        let observation =
            agentmutex_core::observe_with_timeout(&self.settings, Duration::from_millis(250))
                .map_err(|e| e.to_string())?;
        let (status, mut holder) = match observation.status
        {
            Status::Free => ("free", None),
            Status::Busy(label) => ("busy", serde_json::from_str(&label).ok()),
        };
        if shared.mode == Mode::Held
        {
            holder = shared.label.clone();
        }
        Ok(Snapshot {
            status,
            holder,
            queue: observation.queue,
            mode: shared.mode,
            pid: std::process::id(),
            error: shared.error.clone().or_else(|| {
                observation
                    .malformed
                    .then(|| "A live queue ticket could not be read.".into())
            }),
            topmost,
            notify,
        })
    }
}
impl Drop for Engine
{
    fn drop(&mut self)
    {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use std::time::Instant;
    fn wait_for(mut predicate: impl FnMut() -> bool)
    {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !predicate()
        {
            assert!(Instant::now() < deadline, "timed out");
            thread::sleep(Duration::from_millis(20));
        }
    }
    #[test]
    fn reserve_wait_cancel_release_and_exit()
    {
        let root = tempfile::tempdir().unwrap();
        // The core enforces confinement when this variable is present; this test is the only UI test touching it.
        unsafe {
            std::env::set_var("AGENTMUTEX_TEST_ROOT", root.path());
        }
        let settings = Settings::new(root.path().join("lock"), root.path().join("queue"));
        let initial = match agentmutex_core::acquire(&settings, "other", Duration::ZERO).unwrap()
        {
            Acquire::Acquired(l) => l,
            _ => panic!(),
        };
        let engine = Engine::new(settings.clone());
        engine.reserve().unwrap();
        wait_for(|| !agentmutex_core::queue(&settings).unwrap().is_empty());
        engine.stop().unwrap();
        assert!(agentmutex_core::queue(&settings).unwrap().is_empty());
        engine.reserve().unwrap();
        wait_for(|| !agentmutex_core::queue(&settings).unwrap().is_empty());
        initial.release().unwrap();
        wait_for(|| engine.snapshot(false, true).unwrap().mode == Mode::Held);
        engine.stop().unwrap();
        assert!(matches!(
            agentmutex_core::status(&settings).unwrap(),
            Status::Free
        ));
        assert_eq!(std::fs::read(&settings.lock_path).unwrap(), b"");
        engine.reserve().unwrap();
        wait_for(|| engine.snapshot(false, true).unwrap().mode == Mode::Held);
        drop(engine);
        assert!(matches!(
            agentmutex_core::status(&settings).unwrap(),
            Status::Free
        ));
        assert!(agentmutex_core::queue(&settings).unwrap().is_empty());
        assert_eq!(std::fs::read(&settings.lock_path).unwrap(), b"");
        // A stop blocked on the worker mutex must not publish cancellation early.
        let concurrent = Arc::new(Engine::new(settings.clone()));
        let slot = concurrent.worker.lock().unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let stopped = concurrent.clone();
        let stop_thread = thread::spawn(move || {
            started_tx.send(()).unwrap();
            stopped.stop()
        });
        started_rx.recv().unwrap();
        thread::sleep(Duration::from_millis(50));
        assert!(!concurrent.cancel.load(Ordering::SeqCst));
        let reserving = concurrent.clone();
        let reserve_thread = thread::spawn(move || reserving.reserve());
        drop(slot);
        stop_thread.join().unwrap().unwrap();
        let _ = reserve_thread.join().unwrap();
        concurrent.stop().unwrap();

        // A panic after admission must drop the lease and restore Idle.
        let holder = match agentmutex_core::acquire(&settings, "other", Duration::ZERO).unwrap()
        {
            Acquire::Acquired(lease) => lease,
            _ => panic!(),
        };
        let panicking = Engine::with_grant_callback(settings.clone(), || panic!("fixture panic"));
        panicking.reserve().unwrap();
        wait_for(|| !agentmutex_core::queue(&settings).unwrap().is_empty());
        holder.release().unwrap();
        wait_for(|| panicking.shared.lock().unwrap().error.is_some());
        assert!(panicking.shared.lock().unwrap().mode == Mode::Idle);
        assert!(matches!(
            agentmutex_core::status(&settings).unwrap(),
            Status::Free
        ));
        assert!(panicking.stop().is_err());
        unsafe {
            std::env::remove_var("AGENTMUTEX_TEST_ROOT");
        }
    }
}
