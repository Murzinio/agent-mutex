use agentmutex_core::{Acquire, Settings, Status, acquire, queue, status};
use agentmutex_ui::engine::{Engine, Mode, request_exit};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
fn wait_for(mut condition: impl FnMut() -> bool)
{
    let deadline = Instant::now() + Duration::from_secs(8);
    while !condition()
    {
        assert!(Instant::now() < deadline, "timed out");
        thread::sleep(Duration::from_millis(10));
    }
}
#[test]
fn lifecycle_and_short_wait_notification()
{
    let root = tempfile::tempdir().unwrap();
    // This integration binary runs one test and uses one isolated root for every operation.
    unsafe {
        std::env::set_var("AGENTMUTEX_TEST_ROOT", root.path());
    }
    let settings = Settings::new(root.path().join("lock"), root.path().join("queue"));
    let grants = Arc::new(AtomicUsize::new(0));
    let count = grants.clone();
    let engine = Engine::with_grant_callback(settings.clone(), move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    engine.reserve().unwrap();
    wait_for(|| engine.snapshot(false, true).unwrap().mode == Mode::Held);
    assert_eq!(grants.load(Ordering::SeqCst), 0);
    engine.stop().unwrap();
    assert!(matches!(status(&settings).unwrap(), Status::Free));
    assert_eq!(std::fs::read(&settings.lock_path).unwrap(), b"");
    let holder = match acquire(&settings, "other", Duration::ZERO).unwrap()
    {
        Acquire::Acquired(lease) => lease,
        _ => panic!(),
    };
    engine.reserve().unwrap();
    wait_for(|| !queue(&settings).unwrap().is_empty());
    engine.stop().unwrap();
    assert!(
        std::fs::read_dir(&settings.queue_dir).unwrap().all(|e| e
            .unwrap()
            .path()
            .extension()
            .is_none_or(|x| x != "wait"))
    );
    assert!(queue(&settings).unwrap().is_empty());
    engine.reserve().unwrap();
    wait_for(|| !queue(&settings).unwrap().is_empty());
    holder.release().unwrap();
    wait_for(|| engine.snapshot(false, true).unwrap().mode == Mode::Held);
    wait_for(|| grants.load(Ordering::SeqCst) == 1);
    engine.stop().unwrap();
    assert_eq!(std::fs::read(&settings.lock_path).unwrap(), b"");
    engine.reserve().unwrap();
    wait_for(|| engine.snapshot(false, true).unwrap().mode == Mode::Held);
    drop(engine);
    assert!(
        std::fs::read_dir(&settings.queue_dir).unwrap().all(|e| e
            .unwrap()
            .path()
            .extension()
            .is_none_or(|x| x != "wait"))
    );
    assert!(queue(&settings).unwrap().is_empty());
    assert!(matches!(status(&settings).unwrap(), Status::Free));
    assert_eq!(std::fs::read(&settings.lock_path).unwrap(), b"");
    let holder = match acquire(&settings, "other", Duration::ZERO).unwrap()
    {
        Acquire::Acquired(lease) => lease,
        _ => panic!(),
    };
    let waiting = Engine::new(settings.clone());
    waiting.reserve().unwrap();
    wait_for(|| !queue(&settings).unwrap().is_empty());
    drop(waiting);
    assert!(
        std::fs::read_dir(&settings.queue_dir).unwrap().all(|e| e
            .unwrap()
            .path()
            .extension()
            .is_none_or(|x| x != "wait"))
    );
    assert!(queue(&settings).unwrap().is_empty());
    assert!(matches!(status(&settings).unwrap(), Status::Busy(_)));
    holder.release().unwrap();
    assert_eq!(std::fs::read(&settings.lock_path).unwrap(), b"");
    // A suspended gate owner must not prevent cancel or release from completing.
    use std::os::windows::fs::OpenOptionsExt;
    let gate = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(settings.queue_dir.join("gate"))
        .unwrap();
    let stalled = Engine::new(settings.clone());
    stalled.reserve().unwrap();
    let started = Instant::now();
    stalled.stop().unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    drop(gate);
    stalled.reserve().unwrap();
    wait_for(|| stalled.snapshot(false, true).unwrap().mode == Mode::Held);
    let gate = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(settings.queue_dir.join("gate"))
        .unwrap();
    let started = Instant::now();
    stalled.stop().unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    drop(stalled);
    let exiting = Arc::new(Engine::new(settings.clone()));
    exiting.reserve().unwrap();
    let started = Instant::now();
    let (exit_tx, exit_rx) = std::sync::mpsc::channel();
    request_exit(exiting, Duration::from_secs(1), move || {
        exit_tx.send(()).unwrap();
    });
    exit_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    drop(gate);
    // Exercise the same bounded shutdown used by the tray and preserve FIFO.
    let manual = Arc::new(Engine::new(settings.clone()));
    manual.reserve().unwrap();
    wait_for(|| manual.snapshot(false, true).unwrap().mode == Mode::Held);
    let (admitted_tx, admitted_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let first_settings = settings.clone();
    let first_tx = admitted_tx.clone();
    let first = thread::spawn(move || {
        let lease = match acquire(&first_settings, "first", Duration::from_secs(8)).unwrap()
        {
            Acquire::Acquired(l) => l,
            _ => panic!(),
        };
        first_tx.send("first").unwrap();
        release_rx.recv().unwrap();
        lease.release().unwrap();
    });
    wait_for(|| queue(&settings).unwrap().iter().any(|e| e.owner == "first"));
    let second_settings = settings.clone();
    let second = thread::spawn(move || {
        let lease = match acquire(&second_settings, "second", Duration::from_secs(8)).unwrap()
        {
            Acquire::Acquired(l) => l,
            _ => panic!(),
        };
        admitted_tx.send("second").unwrap();
        lease.release().unwrap();
    });
    wait_for(|| {
        queue(&settings)
            .unwrap()
            .iter()
            .any(|e| e.owner == "second")
    });
    let (exit_tx, exit_rx) = std::sync::mpsc::channel();
    request_exit(manual, Duration::from_secs(2), move || {
        exit_tx.send(()).unwrap();
    });
    exit_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(
        admitted_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
        "first"
    );
    assert!(
        admitted_rx
            .recv_timeout(Duration::from_millis(150))
            .is_err()
    );
    release_tx.send(()).unwrap();
    assert_eq!(
        admitted_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
        "second"
    );
    first.join().unwrap();
    second.join().unwrap();
    unsafe {
        std::env::remove_var("AGENTMUTEX_TEST_ROOT");
    }
}
