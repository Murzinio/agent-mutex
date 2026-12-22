//! Windows implementation of the AgentMutex v1 file protocol.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(not(windows))]
compile_error!("AgentMutex currently supports Windows only");

#[cfg(windows)]
mod platform
{
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    pub trait Sharing
    {
        fn open(path: &Path, create: bool, exclusive_create: bool, share: u32) -> io::Result<File>;
    }
    pub struct Windows;
    impl Sharing for Windows
    {
        fn open(path: &Path, create: bool, exclusive_create: bool, share: u32) -> io::Result<File>
        {
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(create)
                .create_new(exclusive_create)
                .share_mode(share)
                .open(path)
        }
    }
}
use platform::{Sharing, Windows};

#[derive(Debug, Clone)]
pub struct Settings
{
    pub lock_path: PathBuf,
    pub queue_dir: PathBuf,
}
impl Settings
{
    pub fn new(lock_path: PathBuf, queue_dir: PathBuf) -> Self
    {
        Self {
            lock_path,
            queue_dir,
        }
    }
    /// Resolve legacy defaults only for explicitly non-test application use.
    pub fn legacy() -> io::Result<Self>
    {
        #[cfg(test)]
        panic!("tests must provide isolated lock and queue paths");
        #[cfg(not(test))]
        {
            if std::env::var_os("AGENTMUTEX_TEST_ROOT").is_some()
            {
                return Err(io::Error::other(
                    "tests must provide isolated lock and queue paths",
                ));
            }
            let dir = match std::env::var_os("AGENTMUTEX_INSTALL_DIR")
            {
                Some(dir) => PathBuf::from(dir),
                None => std::env::current_exe()?
                    .parent()
                    .ok_or_else(|| io::Error::other("executable has no parent"))?
                    .to_path_buf(),
            };
            if !dir.join("Invoke-AgentMutex.ps1").is_file()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "helper not found in installation directory; set AGENTMUTEX_INSTALL_DIR",
                ));
            }
            let local = std::env::var_os("LOCALAPPDATA")
                .ok_or_else(|| io::Error::other("LOCALAPPDATA is not set"))?;
            Ok(Self::new(
                dir.join("gpu-focus.lock"),
                PathBuf::from(local).join("AgentMutex").join("queue"),
            ))
        }
    }
    fn prepare(&self) -> io::Result<()>
    {
        if let Some(root) = std::env::var_os("AGENTMUTEX_TEST_ROOT")
        {
            let root = fs::canonicalize(root)
                .map_err(|e| io::Error::other(format!("invalid test root: {e}")))?;
            for path in [&self.lock_path, &self.queue_dir]
            {
                if path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(io::Error::other(
                        "test paths may not contain parent components",
                    ));
                }
                let mut ancestor = path.as_path();
                while !ancestor.exists()
                {
                    ancestor = ancestor
                        .parent()
                        .ok_or_else(|| io::Error::other("invalid test path"))?;
                }
                let resolved = fs::canonicalize(ancestor)?;
                if !resolved.starts_with(&root)
                {
                    return Err(io::Error::other(
                        "test path is outside AGENTMUTEX_TEST_ROOT",
                    ));
                }
            }
        }
        fs::create_dir_all(&self.queue_dir)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Label
{
    pub owner: String,
    pub pid: u32,
    pub started_utc: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketLabel
{
    pub id: String,
    pub seq: u64,
    pub owner: String,
    pub pid: u32,
    pub queued_utc: String,
}
#[derive(Debug)]
pub enum Status
{
    Free,
    Busy(String),
}
#[derive(Debug)]
pub enum Acquire
{
    Acquired(Lease),
    Busy(String),
    Cancelled,
}
#[derive(Debug)]
pub struct Lease
{
    file: File,
    label: Option<Label>,
}
impl Lease
{
    /// Label published when this lease was acquired.
    pub fn label(&self) -> Option<&Label>
    {
        self.label.as_ref()
    }
    /// Truncate the diagnostic label before closing the lease, returning any error.
    pub fn release(self) -> io::Result<()>
    {
        self.file.set_len(0)
    }
}
impl Drop for Lease
{
    fn drop(&mut self)
    {
        let _ = self.file.set_len(0);
    }
}
struct Ticket
{
    _file: File,
    id: String,
}
struct Gate
{
    _file: File,
}
fn sharing_error(e: &io::Error) -> bool
{
    e.raw_os_error() == Some(32)
}
fn gate(s: &Settings) -> io::Result<Gate>
{
    gate_until(s, || false)
}
fn gate_until(s: &Settings, mut cancelled: impl FnMut() -> bool) -> io::Result<Gate>
{
    loop
    {
        if cancelled()
        {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "gate wait interrupted",
            ));
        }
        match Windows::open(&s.queue_dir.join("gate"), true, false, 0)
        {
            Ok(file) => return Ok(Gate { _file: file }),
            Err(e) if sharing_error(&e) => thread::sleep(Duration::from_millis(15)),
            Err(e) => return Err(e),
        }
    }
}
fn read_label(path: &Path) -> io::Result<String>
{
    use std::os::windows::fs::OpenOptionsExt;
    let mut f = OpenOptions::new().read(true).share_mode(3).open(path)?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)?;
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(bytes).into_owned())
}
fn ticket_paths(entries: impl Iterator<Item = io::Result<PathBuf>>) -> io::Result<Vec<PathBuf>>
{
    let mut paths = Vec::new();
    for entry in entries
    {
        let path = entry?;
        if path.extension().is_some_and(|x| x == "wait")
        {
            paths.push(path);
        }
    }
    Ok(paths)
}
fn next_seq(line: &[TicketLabel]) -> io::Result<u64>
{
    match line.last()
    {
        None => Ok(1),
        Some(ticket) => ticket
            .seq
            .checked_add(1)
            .ok_or_else(|| io::Error::other("ticket sequence exhausted")),
    }
}
fn scan(s: &Settings) -> io::Result<Vec<TicketLabel>>
{
    let mut paths = ticket_paths(fs::read_dir(&s.queue_dir)?.map(|e| e.map(|e| e.path())))?;
    paths.sort();
    let mut live = Vec::new();
    for path in paths
    {
        match Windows::open(&path, false, false, 0)
        {
            Ok(file) =>
            {
                drop(file);
                fs::remove_file(path)?;
            }
            Err(e) if sharing_error(&e) =>
            {
                let text = read_label(&path)?;
                let label: TicketLabel = serde_json::from_str(&text).map_err(io::Error::other)?;
                let filename = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| io::Error::other("invalid ticket filename"))?;
                let seq = filename
                    .split_once('-')
                    .and_then(|(seq, _)| seq.parse::<u64>().ok())
                    .ok_or_else(|| io::Error::other("invalid ticket filename sequence"))?;
                if seq != label.seq
                {
                    return Err(io::Error::other(
                        "ticket filename and label sequence disagree",
                    ));
                }
                live.push(label);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(live)
}
pub fn queue(s: &Settings) -> io::Result<Vec<TicketLabel>>
{
    s.prepare()?;
    let _gate = gate(s)?;
    scan(s)
}
/// Observe the queue with a bounded wait for the admission gate.
pub fn queue_with_timeout(s: &Settings, timeout: Duration) -> io::Result<Vec<TicketLabel>>
{
    s.prepare()?;
    let start = Instant::now();
    let _gate = gate_until(s, || start.elapsed() >= timeout)?;
    scan(s)
}
/// A single gated view; malformed live tickets are flagged and never treated as absent.
pub struct Observation
{
    pub status: Status,
    pub queue: Vec<TicketLabel>,
    pub malformed: bool,
}
pub fn observe_with_timeout(s: &Settings, timeout: Duration) -> io::Result<Observation>
{
    s.prepare()?;
    let start = Instant::now();
    let _gate = gate_until(s, || start.elapsed() >= timeout)?;
    let mut paths = ticket_paths(fs::read_dir(&s.queue_dir)?.map(|e| e.map(|e| e.path())))?;
    paths.sort();
    let mut line = Vec::new();
    let mut malformed = false;
    for path in paths
    {
        match Windows::open(&path, false, false, 0)
        {
            Ok(file) =>
            {
                drop(file);
                fs::remove_file(path)?;
            }
            Err(e) if sharing_error(&e) =>
            {
                let entry = read_label(&path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<TicketLabel>(&text).ok());
                let seq = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.split_once('-'))
                    .and_then(|(n, _)| n.parse::<u64>().ok());
                match entry
                {
                    Some(label) if Some(label.seq) == seq => line.push(label),
                    _ => malformed = true,
                }
            }
            Err(e) => return Err(e),
        }
    }
    let status = if line.is_empty() && !malformed
    {
        match Windows::open(&s.lock_path, true, false, 1)
        {
            Ok(_) => Status::Free,
            Err(e) if sharing_error(&e) => Status::Busy(holder(s, &line)),
            Err(e) => return Err(e),
        }
    }
    else
    {
        Status::Busy(holder(s, &line))
    };
    Ok(Observation {
        status,
        queue: line,
        malformed,
    })
}
fn holder(s: &Settings, line: &[TicketLabel]) -> String
{
    let text = read_label(&s.lock_path).unwrap_or_default();
    if !text.is_empty()
    {
        return text;
    }
    if let Some(first) = line.first()
    {
        return serde_json::json!({"owner": format!("Next: {}", first.owner), "pid": first.pid, "queued": true}).to_string();
    }
    "owner unavailable".into()
}
pub fn status(s: &Settings) -> io::Result<Status>
{
    s.prepare()?;
    let _gate = gate(s)?;
    let line = scan(s)?;
    if line.is_empty()
    {
        match Windows::open(&s.lock_path, true, false, 1)
        {
            Ok(_) => return Ok(Status::Free),
            Err(e) if sharing_error(&e) =>
            {}
            Err(e) => return Err(e),
        }
    }
    Ok(Status::Busy(holder(s, &line)))
}
/// Observe status with a bounded wait for the admission gate.
pub fn status_with_timeout(s: &Settings, timeout: Duration) -> io::Result<Status>
{
    s.prepare()?;
    let start = Instant::now();
    let _gate = gate_until(s, || start.elapsed() >= timeout)?;
    let line = scan(s)?;
    if line.is_empty()
    {
        match Windows::open(&s.lock_path, true, false, 1)
        {
            Ok(_) => return Ok(Status::Free),
            Err(e) if sharing_error(&e) =>
            {}
            Err(e) => return Err(e),
        }
    }
    Ok(Status::Busy(holder(s, &line)))
}
fn id() -> String
{
    uuid::Uuid::new_v4().simple().to_string()
}
// Gregorian conversion from Unix days, with seven fractional decimal places like .NET's round-trip format.
fn timestamp() -> String
{
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let days = (t.as_secs() / 86400) as i64;
    let secs = t.as_secs() % 86400;
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    y += i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:07}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60,
        t.subsec_nanos() / 100
    )
}
pub fn acquire(s: &Settings, owner: &str, wait: Duration) -> io::Result<Acquire>
{
    acquire_inner(s, owner, wait, None, None)
}

/// The callback is called outside the gate; false cancels without losing a live place early.
pub fn acquire_with_cancel(
    s: &Settings,
    owner: &str,
    on_wait: &mut dyn FnMut() -> bool,
) -> io::Result<Acquire>
{
    acquire_inner(s, owner, Duration::ZERO, Some(on_wait), None)
}
/// Like `acquire_with_cancel`, but cancellation also interrupts waiting for the gate.
pub fn acquire_with_cancel_flag(
    s: &Settings,
    owner: &str,
    cancel: &AtomicBool,
    on_wait: &mut dyn FnMut() -> bool,
) -> io::Result<Acquire>
{
    acquire_inner(s, owner, Duration::ZERO, Some(on_wait), Some(cancel))
}

fn acquire_inner(
    s: &Settings,
    owner: &str,
    wait: Duration,
    mut on_wait: Option<&mut dyn FnMut() -> bool>,
    cancel: Option<&AtomicBool>,
) -> io::Result<Acquire>
{
    s.prepare()?;
    let start = Instant::now();
    let mut ticket: Option<Ticket> = None;
    loop
    {
        {
            let _gate = match gate_until(s, || cancel.is_some_and(|c| c.load(Ordering::SeqCst)))
            {
                Ok(gate) => gate,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => return Ok(Acquire::Cancelled),
                Err(e) => return Err(e),
            };
            if cancel.is_some_and(|c| c.load(Ordering::SeqCst))
            {
                return Ok(Acquire::Cancelled);
            }
            let line = scan(s)?;
            let first = line.is_empty()
                || ticket
                    .as_ref()
                    .is_some_and(|t| line.first().is_some_and(|e| e.id == t.id));
            let expired = on_wait.is_none() && ticket.is_some() && start.elapsed() >= wait;
            if first && !expired
            {
                match Windows::open(&s.lock_path, true, false, 1)
                {
                    Ok(mut file) =>
                    {
                        let label = Label {
                            owner: owner.into(),
                            pid: std::process::id(),
                            started_utc: timestamp(),
                        };
                        file.set_len(0)?;
                        serde_json::to_writer(&mut file, &label).map_err(io::Error::other)?;
                        file.flush()?;
                        return Ok(Acquire::Acquired(Lease {
                            file,
                            label: Some(label),
                        }));
                    }
                    Err(e) if sharing_error(&e) =>
                    {}
                    Err(e) => return Err(e),
                }
            }
            if expired || (on_wait.is_none() && wait.is_zero())
            {
                return Ok(Acquire::Busy(holder(s, &line)));
            }
            if ticket.is_none()
            {
                let id = id();
                let seq = next_seq(&line)?;
                let path = s.queue_dir.join(format!("{seq:012}-{id}.wait"));
                let mut file = Windows::open(&path, false, true, 1)?;
                let label = TicketLabel {
                    id: id.clone(),
                    seq,
                    owner: owner.into(),
                    pid: std::process::id(),
                    queued_utc: timestamp(),
                };
                serde_json::to_writer(&mut file, &label).map_err(io::Error::other)?;
                file.flush()?;
                ticket = Some(Ticket { _file: file, id });
            }
        }
        if let Some(callback) = on_wait.as_mut()
        {
            if !callback()
            {
                return Ok(Acquire::Cancelled);
            }
        }
        else
        {
            thread::sleep(Duration::from_millis(250));
        }
    }
}
#[cfg(test)]
mod tests
{
    use super::*;
    struct Fixture
    {
        root: PathBuf,
        settings: Settings,
    }
    impl Fixture
    {
        fn new() -> Self
        {
            let base = std::env::var_os("AGENTMUTEX_TEST_ROOT")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            fs::create_dir_all(&base).unwrap();
            let root = base.join(format!("agentmutex-test-{}", id()));
            fs::create_dir(&root).unwrap();
            let settings = Settings::new(root.join("lock"), root.join("queue"));
            Self { root, settings }
        }
    }
    impl Drop for Fixture
    {
        fn drop(&mut self)
        {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }
    #[test]
    #[should_panic(expected = "tests must provide isolated")]
    fn legacy_defaults_are_forbidden_in_unit_tests()
    {
        let _ = Settings::legacy();
    }
    #[test]
    fn observation_flags_malformed_live_ticket_without_admitting()
    {
        let f = Fixture::new();
        fs::create_dir_all(&f.settings.queue_dir).unwrap();
        let path = f.settings.queue_dir.join("000000000001-bad.wait");
        let mut ticket = Windows::open(&path, false, true, 1).unwrap();
        ticket.write_all(b"broken").unwrap();
        ticket.flush().unwrap();
        let observed = observe_with_timeout(&f.settings, Duration::from_secs(1)).unwrap();
        assert!(observed.malformed);
        assert!(observed.queue.is_empty());
        assert!(matches!(observed.status, Status::Busy(_)));
        assert!(acquire(&f.settings, "new", Duration::ZERO).is_err());
    }
    #[test]
    fn partial_label_and_stale_pruning()
    {
        let f = Fixture::new();
        let lease = match acquire(&f.settings, "holder", Duration::ZERO).unwrap()
        {
            Acquire::Acquired(x) => x,
            _ => panic!(),
        };
        fs::create_dir_all(&f.settings.queue_dir).unwrap();
        fs::write(
            f.settings.queue_dir.join("000000000001-stale.wait"),
            "partial",
        )
        .unwrap();
        assert!(queue(&f.settings).unwrap().is_empty());
        lease.file.set_len(0).unwrap();
        assert!(
            matches!(status(&f.settings).unwrap(), Status::Busy(ref s) if s == "owner unavailable")
        );
        drop(lease);
        assert!(matches!(status(&f.settings).unwrap(), Status::Free));
    }
    #[test]
    fn timeout_and_label_lifecycle()
    {
        let input: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/conformance/requests.json")).unwrap();
        let f = Fixture::new();
        let lease = match acquire(
            &f.settings,
            input["holder"].as_str().unwrap(),
            Duration::ZERO,
        )
        .unwrap()
        {
            Acquire::Acquired(x) => x,
            _ => panic!(),
        };
        let busy = match status(&f.settings).unwrap()
        {
            Status::Busy(s) => s,
            _ => panic!(),
        };
        let label: Label = serde_json::from_str(&busy).unwrap();
        assert_eq!(label.owner, input["holder"].as_str().unwrap());
        assert!(label.started_utc.ends_with('Z'));
        let s = f.settings.clone();
        let timeout_owner = input["timeout"]["owner"].as_str().unwrap().to_string();
        let seconds = input["timeout"]["seconds"].as_u64().unwrap();
        let waiter = thread::spawn(move || {
            acquire(&s, &timeout_owner, Duration::from_secs(seconds)).unwrap()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop
        {
            let entries = queue(&f.settings).unwrap();
            if let Some(entry) = entries.first()
            {
                assert_eq!(entry.owner, input["timeout"]["owner"].as_str().unwrap());
                assert_eq!(entry.seq, 1);
                assert_ne!(entry.pid, 0);
                assert!(entry.queued_utc.ends_with('Z'));
                break;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(waiter.join().unwrap(), Acquire::Busy(_)));
        assert!(queue(&f.settings).unwrap().is_empty());
        drop(lease);
        assert_eq!(fs::read(&f.settings.lock_path).unwrap(), b"");
    }
    #[test]
    fn cancelling_closes_ticket_and_preserves_holder()
    {
        let input: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/conformance/requests.json")).unwrap();
        let f = Fixture::new();
        let lease = match acquire(
            &f.settings,
            input["holder"].as_str().unwrap(),
            Duration::ZERO,
        )
        .unwrap()
        {
            Acquire::Acquired(x) => x,
            _ => panic!(),
        };
        let mut callback = || {
            assert_eq!(
                queue(&f.settings).unwrap()[0].owner,
                input["cancel"].as_str().unwrap()
            );
            false
        };
        assert!(matches!(
            acquire_with_cancel(
                &f.settings,
                input["cancel"].as_str().unwrap(),
                &mut callback
            )
            .unwrap(),
            Acquire::Cancelled
        ));
        assert!(queue(&f.settings).unwrap().is_empty());
        assert!(matches!(status(&f.settings).unwrap(), Status::Busy(_)));
        drop(lease);
    }
    #[test]
    fn release_surfaces_truncation_failure()
    {
        let f = Fixture::new();
        fs::write(&f.settings.lock_path, b"label").unwrap();
        let file = File::open(&f.settings.lock_path).unwrap();
        assert!(Lease { file, label: None }.release().is_err());
    }
    #[test]
    fn labels_accept_utf8_bom_and_replace_invalid_bytes()
    {
        let f = Fixture::new();
        fs::write(&f.settings.lock_path, b"\xef\xbb\xbfhello\xff").unwrap();
        assert_eq!(read_label(&f.settings.lock_path).unwrap(), "hello\u{fffd}");
        fs::create_dir_all(&f.settings.queue_dir).unwrap();
        let path = f.settings.queue_dir.join("000000000001-head.wait");
        let mut file = Windows::open(&path, false, true, 1).unwrap();
        file.write_all(b"\xef\xbb\xbf{\"id\":\"head\",\"seq\":1,\"owner\":\"a\",\"pid\":1,\"queuedUtc\":\"x\"}").unwrap();
        assert_eq!(queue(&f.settings).unwrap()[0].owner, "a");
        drop(file);
    }
    #[test]
    fn scan_propagates_directory_errors()
    {
        let result = ticket_paths(vec![Err(io::Error::other("enumeration failed"))].into_iter());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("enumeration failed")
        );
    }
    #[test]
    fn rejects_live_ticket_with_mismatched_sequence()
    {
        let f = Fixture::new();
        fs::create_dir_all(&f.settings.queue_dir).unwrap();
        let path = f.settings.queue_dir.join("000000000001-id.wait");
        let mut file = Windows::open(&path, false, true, 1).unwrap();
        write!(
            file,
            "{{\"id\":\"id\",\"seq\":2,\"owner\":\"x\",\"pid\":1,\"queuedUtc\":\"x\"}}"
        )
        .unwrap();
        assert!(
            queue(&f.settings)
                .unwrap_err()
                .to_string()
                .contains("disagree")
        );
        drop(file);
    }
    #[test]
    fn sequence_overflow_is_an_error()
    {
        let label = TicketLabel {
            id: "x".into(),
            seq: u64::MAX,
            owner: "x".into(),
            pid: 1,
            queued_utc: "x".into(),
        };
        assert!(
            next_seq(&[label])
                .unwrap_err()
                .to_string()
                .contains("exhausted")
        );
    }
    #[test]
    fn newcomer_cannot_take_free_lock_ahead_of_live_ticket()
    {
        let f = Fixture::new();
        fs::create_dir_all(&f.settings.queue_dir).unwrap();
        let ticket_path = f.settings.queue_dir.join("000000000001-head.wait");
        let mut file = Windows::open(&ticket_path, false, true, 1).unwrap();
        let label = TicketLabel {
            id: "head".into(),
            seq: 1,
            owner: "head".into(),
            pid: std::process::id(),
            queued_utc: timestamp(),
        };
        serde_json::to_writer(&mut file, &label).unwrap();
        file.flush().unwrap();
        assert!(matches!(
            acquire(&f.settings, "newcomer", Duration::ZERO).unwrap(),
            Acquire::Busy(_)
        ));
        assert!(matches!(status(&f.settings).unwrap(), Status::Busy(_)));
        drop(file);
        assert!(matches!(status(&f.settings).unwrap(), Status::Free));
    }
    #[test]
    fn fifo_conformance_scenario()
    {
        let f = Fixture::new();
        let input: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/conformance/fifo.json")).unwrap();
        let names = input["waiters"].as_array().unwrap();
        let initial = match acquire(&f.settings, "holder", Duration::ZERO).unwrap()
        {
            Acquire::Acquired(x) => x,
            _ => panic!(),
        };
        let departing = input["departing"].as_str().unwrap();
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let mut handles = Vec::new();
        let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        for name in names
        {
            let name = name.as_str().unwrap().to_string();
            let s = f.settings.clone();
            let output = order.clone();
            let expected = name.clone();
            let is_departing = name == departing;
            let cancel = cancel.clone();
            handles.push(thread::spawn(move || {
                if is_departing
                {
                    let mut wait = || {
                        thread::sleep(Duration::from_millis(10));
                        true
                    };
                    assert!(matches!(
                        acquire_with_cancel_flag(&s, &name, &cancel, &mut wait).unwrap(),
                        Acquire::Cancelled
                    ));
                    return;
                }
                let lease = match acquire(&s, &name, Duration::from_secs(30)).unwrap()
                {
                    Acquire::Acquired(x) => x,
                    _ => panic!(),
                };
                output.lock().unwrap().push(name);
                thread::sleep(Duration::from_millis(40));
                drop(lease);
            }));
            let deadline = Instant::now() + Duration::from_secs(5);
            while !queue(&f.settings)
                .unwrap()
                .iter()
                .any(|entry| entry.owner == expected)
            {
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(10));
            }
        }
        cancel.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(5);
        while queue(&f.settings)
            .unwrap()
            .iter()
            .any(|entry| entry.owner == departing)
        {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(
            acquire(&f.settings, "newcomer", Duration::ZERO).unwrap(),
            Acquire::Busy(_)
        ));
        drop(initial);
        for handle in handles
        {
            handle.join().unwrap();
        }
        let expected: Vec<_> = input["expected"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_str().unwrap())
            .collect();
        assert_eq!(*order.lock().unwrap(), expected);
        assert!(queue(&f.settings).unwrap().is_empty());
    }
}
