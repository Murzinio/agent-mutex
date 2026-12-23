//! Windows implementation of the AgentMutex v1.1 file protocol.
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
    fn resource_path(&self, resource: Resource) -> PathBuf
    {
        let mut path = self.lock_path.clone().into_os_string();
        path.push(".");
        path.push(resource.name());
        path.into()
    }
    fn prepare(&self) -> io::Result<()>
    {
        if let Some(root) = std::env::var_os("AGENTMUTEX_TEST_ROOT")
        {
            let root = fs::canonicalize(root)
                .map_err(|e| io::Error::other(format!("invalid test root: {e}")))?;
            let resource_files = Resource::ALL.map(|r| self.resource_path(r));
            for path in [&self.lock_path, &self.queue_dir]
                .into_iter()
                .chain(&resource_files)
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
/// One named part of the machine that can be reserved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource
{
    Gpu,
    Focus,
}
impl Resource
{
    /// All resources in canonical order.
    pub const ALL: [Resource; 2] = [Resource::Gpu, Resource::Focus];
    pub fn name(self) -> &'static str
    {
        match self
        {
            Resource::Gpu => "gpu",
            Resource::Focus => "focus",
        }
    }
    fn bit(self) -> u8
    {
        match self
        {
            Resource::Gpu => 1,
            Resource::Focus => 2,
        }
    }
}
impl std::str::FromStr for Resource
{
    type Err = String;
    fn from_str(name: &str) -> Result<Self, String>
    {
        Resource::ALL
            .into_iter()
            .find(|r| r.name() == name)
            .ok_or_else(|| format!("unknown resource '{name}' (expected gpu or focus)"))
    }
}
/// A non-empty set of resources. The full set is the whole PC, the v1 behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resources(u8);
impl Resources
{
    pub const GPU: Resources = Resources(1);
    pub const FOCUS: Resources = Resources(2);
    pub const ALL: Resources = Resources(3);
    /// Duplicates collapse; an empty list is not a set.
    pub fn from_list(list: impl IntoIterator<Item = Resource>) -> Option<Self>
    {
        let bits = list.into_iter().fold(0, |bits, r| bits | r.bit());
        (bits != 0).then_some(Resources(bits))
    }
    pub fn contains(self, resource: Resource) -> bool
    {
        self.0 & resource.bit() != 0
    }
    pub fn intersects(self, other: Resources) -> bool
    {
        self.0 & other.0 != 0
    }
    pub fn is_all(&self) -> bool
    {
        *self == Resources::ALL
    }
    /// Members in canonical order.
    pub fn iter(self) -> impl Iterator<Item = Resource>
    {
        Resource::ALL.into_iter().filter(move |r| self.contains(*r))
    }
}
impl Default for Resources
{
    fn default() -> Self
    {
        Resources::ALL
    }
}
impl From<Resource> for Resources
{
    fn from(resource: Resource) -> Self
    {
        Resources(resource.bit())
    }
}
impl Serialize for Resources
{
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error>
    {
        serializer.collect_seq(self.iter().map(Resource::name))
    }
}
impl<'de> Deserialize<'de> for Resources
{
    /// Anything that is not a list of known names conflicts with everything.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error>
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let list = value.as_array().and_then(|names| {
            names
                .iter()
                .map(|name| name.as_str()?.parse::<Resource>().ok())
                .collect::<Option<Vec<_>>>()
        });
        Ok(list
            .and_then(Resources::from_list)
            .unwrap_or(Resources::ALL))
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Label
{
    pub owner: String,
    pub pid: u32,
    pub started_utc: String,
    #[serde(default, skip_serializing_if = "Resources::is_all")]
    pub resources: Resources,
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
    #[serde(default, skip_serializing_if = "Resources::is_all")]
    pub resources: Resources,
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
    /// The handle holding the label: the lock file, or the resource file of a partial lease.
    file: File,
    label: Option<Label>,
    /// The read-only handle on the lock file held by a partial lease.
    _shared: Option<File>,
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
/// Prune stale tickets and read the live ones; also returns the first unreadable live ticket.
fn scan_live(s: &Settings) -> io::Result<(Vec<TicketLabel>, Option<io::Error>)>
{
    let mut paths = ticket_paths(fs::read_dir(&s.queue_dir)?.map(|e| e.map(|e| e.path())))?;
    paths.sort();
    let mut live = Vec::new();
    let mut bad = None;
    for path in paths
    {
        match Windows::open(&path, false, false, 0)
        {
            Ok(file) =>
            {
                drop(file);
                fs::remove_file(path)?;
            }
            Err(e) if sharing_error(&e) => match read_ticket(&path)
            {
                Ok(label) => live.push(label),
                Err(e) => bad = bad.or(Some(e)),
            },
            Err(e) => return Err(e),
        }
    }
    Ok((live, bad))
}
fn read_ticket(path: &Path) -> io::Result<TicketLabel>
{
    let text = read_label(path)?;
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
    Ok(label)
}
fn scan(s: &Settings) -> io::Result<Vec<TicketLabel>>
{
    match scan_live(s)?
    {
        (live, None) => Ok(live),
        (_, Some(e)) => Err(e),
    }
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
/// Whether someone holds write access, without creating or changing the file.
fn held(path: &Path) -> io::Result<bool>
{
    use std::os::windows::fs::OpenOptionsExt;
    match OpenOptions::new().read(true).share_mode(1).open(path)
    {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) if sharing_error(&e) => Ok(true),
        Err(e) => Err(e),
    }
}
/// Labels of the live holders blocking `set`; a label may be empty.
fn live_holders(s: &Settings, set: Resources) -> io::Result<Vec<String>>
{
    if held(&s.lock_path)?
    {
        return Ok(vec![read_label(&s.lock_path).unwrap_or_default()]);
    }
    let mut labels = Vec::new();
    for resource in set.iter()
    {
        let path = s.resource_path(resource);
        if held(&path)?
        {
            labels.push(read_label(&path).unwrap_or_default());
        }
    }
    Ok(labels)
}
fn describe(holders: Vec<String>, waiter: Option<&TicketLabel>) -> String
{
    let labels: Vec<_> = holders.into_iter().filter(|l| !l.is_empty()).collect();
    if let [gpu, focus] = labels.as_slice()
    {
        let object =
            |l: &str| serde_json::from_str::<serde_json::Value>(l).is_ok_and(|v| v.is_object());
        if object(gpu) && object(focus)
        {
            let open = gpu.trim_end().strip_suffix('}').unwrap_or(gpu);
            return format!("{open},\"holders\":[{gpu},{focus}]}}");
        }
    }
    if let Some(first) = labels.into_iter().next()
    {
        return first;
    }
    if let Some(first) = waiter
    {
        return serde_json::json!({"owner": format!("Next: {}", first.owner), "pid": first.pid, "queued": true}).to_string();
    }
    "owner unavailable".into()
}
/// Whether a request for `set` would be admitted now. Call under the gate.
fn view(s: &Settings, set: Resources, line: &[TicketLabel]) -> io::Result<Status>
{
    let waiter = line.iter().find(|t| t.resources.intersects(set));
    let holders = live_holders(s, set)?;
    if waiter.is_none() && holders.is_empty()
    {
        if !set.is_all()
        {
            return Ok(Status::Free);
        }
        match Windows::open(&s.lock_path, true, false, 1)
        {
            Ok(_) => return Ok(Status::Free),
            Err(e) if sharing_error(&e) =>
            {}
            Err(e) => return Err(e),
        }
    }
    Ok(Status::Busy(describe(holders, waiter)))
}
/// One resource in an observation.
#[derive(Debug)]
pub struct ResourceState
{
    pub resource: Resource,
    /// Whether a request for this resource alone would be admitted now.
    pub status: Status,
    /// Label of the live holder, if any; a whole-PC holder appears on every resource.
    pub holder: Option<String>,
}
/// A single gated view; malformed live tickets are flagged and never treated as absent.
#[derive(Debug)]
pub struct Observation
{
    /// Status of the whole PC.
    pub status: Status,
    /// In canonical order: GPU, then focus.
    pub resources: [ResourceState; 2],
    pub queue: Vec<TicketLabel>,
    pub malformed: bool,
}
fn snapshot(s: &Settings, queue: Vec<TicketLabel>, malformed: bool) -> io::Result<Observation>
{
    let state = |set: Resources| -> io::Result<Status> {
        if malformed
        {
            let waiter = queue.iter().find(|t| t.resources.intersects(set));
            Ok(Status::Busy(describe(live_holders(s, set)?, waiter)))
        }
        else
        {
            view(s, set, &queue)
        }
    };
    let resource = |resource: Resource| -> io::Result<ResourceState> {
        let holder = live_holders(s, resource.into())?
            .into_iter()
            .next()
            .map(|label| describe(vec![label], None));
        Ok(ResourceState {
            resource,
            status: state(resource.into())?,
            holder,
        })
    };
    let status = state(Resources::ALL)?;
    let resources = [resource(Resource::Gpu)?, resource(Resource::Focus)?];
    Ok(Observation {
        status,
        resources,
        queue,
        malformed,
    })
}
/// Like `observe_with_timeout`, but waits for the gate and fails on a malformed live ticket.
pub fn observe(s: &Settings) -> io::Result<Observation>
{
    s.prepare()?;
    let _gate = gate(s)?;
    let line = scan(s)?;
    snapshot(s, line, false)
}
pub fn observe_with_timeout(s: &Settings, timeout: Duration) -> io::Result<Observation>
{
    s.prepare()?;
    let start = Instant::now();
    let _gate = gate_until(s, || start.elapsed() >= timeout)?;
    let (line, bad) = scan_live(s)?;
    snapshot(s, line, bad.is_some())
}
pub fn status(s: &Settings) -> io::Result<Status>
{
    status_resources(s, Resources::ALL)
}
/// Whether a request for `resources` would be admitted now.
pub fn status_resources(s: &Settings, resources: Resources) -> io::Result<Status>
{
    s.prepare()?;
    let _gate = gate(s)?;
    let line = scan(s)?;
    view(s, resources, &line)
}
/// Observe status with a bounded wait for the admission gate.
pub fn status_with_timeout(s: &Settings, timeout: Duration) -> io::Result<Status>
{
    s.prepare()?;
    let start = Instant::now();
    let _gate = gate_until(s, || start.elapsed() >= timeout)?;
    let line = scan(s)?;
    view(s, Resources::ALL, &line)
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
/// Try to open the lease handles. Call under the gate; `None` means busy.
fn try_lease(s: &Settings, owner: &str, resources: Resources) -> io::Result<Option<Lease>>
{
    let busy = |e: io::Error| if sharing_error(&e) { Ok(None) } else { Err(e) };
    let path = match resources.iter().next()
    {
        Some(resource) if !resources.is_all() => s.resource_path(resource),
        _ => s.lock_path.clone(),
    };
    let mut file = match Windows::open(&path, true, false, 1)
    {
        Ok(file) => file,
        Err(e) => return busy(e),
    };
    let shared = if resources.is_all()
    {
        None
    }
    else
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Nobody else has the lock file open, so any label in it is stale.
        match Windows::open(&s.lock_path, true, false, 1)
        {
            Ok(stale) => stale.set_len(0)?,
            Err(e) if sharing_error(&e) =>
            {}
            Err(e) => return Err(e),
        }
        // The read/write open above created the file if it was missing.
        match OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&s.lock_path)
        {
            Ok(shared) => Some(shared),
            Err(e) => return busy(e),
        }
    };
    let label = Label {
        owner: owner.into(),
        pid: std::process::id(),
        started_utc: timestamp(),
        resources,
    };
    file.set_len(0)?;
    serde_json::to_writer(&mut file, &label).map_err(io::Error::other)?;
    file.flush()?;
    Ok(Some(Lease {
        file,
        label: Some(label),
        _shared: shared,
    }))
}
pub fn acquire(s: &Settings, owner: &str, wait: Duration) -> io::Result<Acquire>
{
    acquire_resources(s, owner, wait, Resources::ALL)
}
pub fn acquire_resources(
    s: &Settings,
    owner: &str,
    wait: Duration,
    resources: Resources,
) -> io::Result<Acquire>
{
    acquire_inner(s, owner, resources, wait, None, None)
}

/// The callback is called outside the gate; false cancels without losing a live place early.
pub fn acquire_with_cancel(
    s: &Settings,
    owner: &str,
    on_wait: &mut dyn FnMut() -> bool,
) -> io::Result<Acquire>
{
    acquire_resources_with_cancel(s, owner, Resources::ALL, on_wait)
}
pub fn acquire_resources_with_cancel(
    s: &Settings,
    owner: &str,
    resources: Resources,
    on_wait: &mut dyn FnMut() -> bool,
) -> io::Result<Acquire>
{
    acquire_inner(s, owner, resources, Duration::ZERO, Some(on_wait), None)
}
/// Like `acquire_with_cancel`, but cancellation also interrupts waiting for the gate.
pub fn acquire_with_cancel_flag(
    s: &Settings,
    owner: &str,
    cancel: &AtomicBool,
    on_wait: &mut dyn FnMut() -> bool,
) -> io::Result<Acquire>
{
    acquire_resources_with_cancel_flag(s, owner, Resources::ALL, cancel, on_wait)
}
pub fn acquire_resources_with_cancel_flag(
    s: &Settings,
    owner: &str,
    resources: Resources,
    cancel: &AtomicBool,
    on_wait: &mut dyn FnMut() -> bool,
) -> io::Result<Acquire>
{
    acquire_inner(
        s,
        owner,
        resources,
        Duration::ZERO,
        Some(on_wait),
        Some(cancel),
    )
}

fn acquire_inner(
    s: &Settings,
    owner: &str,
    resources: Resources,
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
            let own = ticket.as_ref().map(|t| t.id.as_str());
            // The first earlier waiter that wants something we want.
            let ahead = line
                .iter()
                .take_while(|e| Some(e.id.as_str()) != own)
                .find(|e| e.resources.intersects(resources));
            let expired = on_wait.is_none() && ticket.is_some() && start.elapsed() >= wait;
            if ahead.is_none()
                && !expired
                && let Some(lease) = try_lease(s, owner, resources)?
            {
                return Ok(Acquire::Acquired(lease));
            }
            if expired || (on_wait.is_none() && wait.is_zero())
            {
                return Ok(Acquire::Busy(describe(live_holders(s, resources)?, ahead)));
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
                    resources,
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
        assert!(
            Lease {
                file,
                label: None,
                _shared: None
            }
            .release()
            .is_err()
        );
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
            resources: Resources::ALL,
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
            resources: Resources::ALL,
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
    fn take(f: &Fixture, owner: &str, resources: Resources) -> Option<Lease>
    {
        match acquire_resources(&f.settings, owner, Duration::ZERO, resources).unwrap()
        {
            Acquire::Acquired(lease) => Some(lease),
            _ => None,
        }
    }
    fn busy(status: Status) -> serde_json::Value
    {
        match status
        {
            Status::Busy(label) => serde_json::from_str(&label).unwrap(),
            Status::Free => panic!("free"),
        }
    }
    fn free(f: &Fixture, resources: Resources) -> bool
    {
        matches!(
            status_resources(&f.settings, resources).unwrap(),
            Status::Free
        )
    }
    /// A live ticket written by hand, held until the file is dropped.
    fn raw_ticket(f: &Fixture, seq: u64, resources: &str) -> File
    {
        fs::create_dir_all(&f.settings.queue_dir).unwrap();
        let path = f
            .settings
            .queue_dir
            .join(format!("{seq:012}-raw{seq}.wait"));
        let mut file = Windows::open(&path, false, true, 1).unwrap();
        write!(
            file,
            "{{\"id\":\"raw{seq}\",\"seq\":{seq},\"owner\":\"raw\",\"pid\":1,\"queuedUtc\":\"x\"{resources}}}"
        )
        .unwrap();
        file
    }
    #[test]
    fn partial_leases_coexist_and_exclude_the_whole_pc()
    {
        let f = Fixture::new();
        let gpu = take(&f, "g", Resources::GPU).unwrap();
        assert!(take(&f, "g2", Resources::GPU).is_none());
        assert!(take(&f, "all", Resources::ALL).is_none());
        let one = busy(status(&f.settings).unwrap());
        assert_eq!(one["owner"], "g");
        assert_eq!(one["resources"], serde_json::json!(["gpu"]));
        assert!(one.get("holders").is_none());
        assert!(free(&f, Resources::FOCUS) && !free(&f, Resources::GPU));
        let focus = take(&f, "f", Resources::FOCUS).unwrap();
        let both = busy(status(&f.settings).unwrap());
        assert_eq!(both["owner"], "g");
        assert_eq!(both["holders"][0]["owner"], "g");
        assert_eq!(both["holders"][1]["owner"], "f");
        assert_eq!(
            busy(status_resources(&f.settings, Resources::FOCUS).unwrap())["owner"],
            "f"
        );
        let seen = observe(&f.settings).unwrap();
        assert!(seen.resources[0].holder.as_ref().unwrap().contains("\"g\""));
        assert!(seen.resources[1].holder.as_ref().unwrap().contains("\"f\""));
        assert_eq!(fs::read(&f.settings.lock_path).unwrap(), b"");
        gpu.release().unwrap();
        assert!(take(&f, "all", Resources::ALL).is_none());
        drop(focus);
        for resource in Resource::ALL
        {
            assert_eq!(fs::read(f.settings.resource_path(resource)).unwrap(), b"");
        }
        let whole = take(&f, "all", Resources::ALL).unwrap();
        assert!(take(&f, "g", Resources::GPU).is_none());
        assert!(take(&f, "f", Resources::FOCUS).is_none());
        let label = fs::read_to_string(&f.settings.lock_path).unwrap();
        assert!(!label.contains("resources"));
        let seen = observe(&f.settings).unwrap();
        assert!(
            seen.resources
                .iter()
                .all(|r| r.holder.as_deref() == Some(label.as_str()))
        );
        drop(whole);
        assert!(free(&f, Resources::ALL));
    }
    #[test]
    fn partial_lease_truncates_a_stale_lock_label()
    {
        let f = Fixture::new();
        fs::write(&f.settings.lock_path, "{\"owner\":\"crashed\"}").unwrap();
        fs::write(f.settings.resource_path(Resource::Focus), "stale").unwrap();
        // Status neither trusts nor changes stale labels.
        assert!(free(&f, Resources::ALL));
        assert!(!fs::read(&f.settings.lock_path).unwrap().is_empty());
        let _gpu = take(&f, "g", Resources::GPU).unwrap();
        assert_eq!(fs::read(&f.settings.lock_path).unwrap(), b"");
        assert_eq!(busy(status(&f.settings).unwrap())["owner"], "g");
        assert!(free(&f, Resources::FOCUS));
    }
    #[test]
    fn a_reader_does_not_keep_a_stale_label_alive()
    {
        use std::os::windows::fs::OpenOptionsExt;
        let f = Fixture::new();
        fs::write(&f.settings.lock_path, "{\"owner\":\"crashed\"}").unwrap();
        let _reader = OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&f.settings.lock_path)
            .unwrap();
        let _gpu = take(&f, "g", Resources::GPU).unwrap();
        assert_eq!(fs::read(&f.settings.lock_path).unwrap(), b"");
    }
    #[test]
    fn closed_handles_free_partial_leases()
    {
        let f = Fixture::new();
        let mut gpu = take(&f, "g", Resources::GPU).unwrap();
        // As after a crash: the handles close and the label stays behind.
        let shared = gpu._shared.take();
        let label = fs::read(f.settings.resource_path(Resource::Gpu)).unwrap();
        drop((gpu, shared));
        fs::write(f.settings.resource_path(Resource::Gpu), label).unwrap();
        assert!(free(&f, Resources::ALL));
        assert!(take(&f, "all", Resources::ALL).is_some());
    }
    #[test]
    fn focus_passes_a_waiting_gpu_request()
    {
        let f = Fixture::new();
        let _gpu = take(&f, "g", Resources::GPU).unwrap();
        let ticket = raw_ticket(&f, 1, ",\"resources\":[\"gpu\"]");
        assert!(!free(&f, Resources::ALL));
        assert!(free(&f, Resources::FOCUS));
        assert!(take(&f, "f", Resources::FOCUS).is_some());
        drop(ticket);
    }
    #[test]
    fn nothing_passes_an_earlier_whole_pc_waiter()
    {
        let f = Fixture::new();
        let _gpu = take(&f, "g", Resources::GPU).unwrap();
        let ticket = raw_ticket(&f, 1, "");
        assert!(take(&f, "f", Resources::FOCUS).is_none());
        let next = busy(status_resources(&f.settings, Resources::FOCUS).unwrap());
        assert_eq!(next["owner"], "Next: raw");
        drop(ticket);
        assert!(take(&f, "f", Resources::FOCUS).is_some());
    }
    #[test]
    fn unreadable_resources_in_a_ticket_conflict_with_everything()
    {
        for value in [
            "[\"cpu\"]",
            "[\"gpu\",\"cpu\"]",
            "[]",
            "\"gpu\"",
            "[1]",
            "null",
        ]
        {
            let f = Fixture::new();
            let ticket = raw_ticket(&f, 1, &format!(",\"resources\":{value}"));
            assert_eq!(queue(&f.settings).unwrap()[0].resources, Resources::ALL);
            assert!(take(&f, "g", Resources::GPU).is_none(), "{value}");
            assert!(take(&f, "f", Resources::FOCUS).is_none(), "{value}");
            drop(ticket);
        }
    }
    #[test]
    fn resources_conformance_scenario()
    {
        let f = Fixture::new();
        let input: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/conformance/resources.json"))
                .unwrap();
        let set = |v: &serde_json::Value| serde_json::from_value::<Resources>(v.clone()).unwrap();
        let initial = take(&f, "holder", set(&input["holder"])).unwrap();
        let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut handles = Vec::new();
        for (index, waiter) in input["waiters"].as_array().unwrap().iter().enumerate()
        {
            let name = waiter["owner"].as_str().unwrap().to_string();
            let resources = set(&waiter["resources"]);
            let s = f.settings.clone();
            let output = order.clone();
            handles.push(thread::spawn(move || {
                let wait = Duration::from_secs(30);
                let lease = match acquire_resources(&s, &name, wait, resources).unwrap()
                {
                    Acquire::Acquired(x) => x,
                    _ => panic!(),
                };
                output.lock().unwrap().push(name);
                thread::sleep(Duration::from_millis(40));
                drop(lease);
            }));
            let deadline = Instant::now() + Duration::from_secs(5);
            while queue(&f.settings).unwrap().len() <= index
            {
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(10));
            }
            // Only the first waiter leaves the passing request free to go.
            assert_eq!(
                take(&f, "passing", set(&input["passing"])).is_some(),
                index == 0
            );
        }
        drop(initial);
        for handle in handles
        {
            handle.join().unwrap();
        }
        assert_eq!(serde_json::json!(*order.lock().unwrap()), input["expected"]);
    }
    #[test]
    fn only_partial_tickets_carry_resources()
    {
        let f = Fixture::new();
        let _whole = take(&f, "holder", Resources::ALL).unwrap();
        for (resources, expected) in [(Resources::ALL, false), (Resources::GPU, true)]
        {
            let mut inspect = || {
                let path = fs::read_dir(&f.settings.queue_dir)
                    .unwrap()
                    .map(|e| e.unwrap().path())
                    .find(|p| p.extension().is_some_and(|x| x == "wait"))
                    .unwrap();
                assert_eq!(read_label(&path).unwrap().contains("resources"), expected);
                false
            };
            acquire_resources_with_cancel(&f.settings, "waiter", resources, &mut inspect).unwrap();
        }
    }
}
