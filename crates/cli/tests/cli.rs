use std::{
    fs,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::System::Threading::DETACHED_PROCESS;
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture
{
    root: PathBuf,
}
impl Fixture
{
    fn new() -> Self
    {
        let base = std::env::var_os("AGENTMUTEX_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        fs::create_dir_all(&base).unwrap();
        let root = base.join(format!(
            "agentmutex-cli-test-{}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self { root }
    }
    fn cmd(&self) -> Command
    {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_agentmutex"));
        cmd.env("AGENTMUTEX_TEST_ROOT", &self.root);
        cmd.arg("--lock-path")
            .arg(self.root.join("lock"))
            .arg("--queue-dir")
            .arg(self.root.join("queue"));
        cmd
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
fn status_run_and_exit_code()
{
    let f = Fixture::new();
    let status = f.cmd().arg("status").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&status.stdout).trim(), "FREE");
    let child = f
        .cmd()
        .args([
            "run", "--owner", "test", "--", "cmd.exe", "/c", "exit", "42",
        ])
        .status()
        .unwrap();
    assert_eq!(child.code(), Some(42));
    assert!(f.cmd().arg("status").status().unwrap().success());
}
#[test]
fn run_without_a_console_propagates_exit_code()
{
    let f = Fixture::new();
    let child = f
        .cmd()
        .creation_flags(DETACHED_PROCESS)
        .args([
            "run", "--owner", "detached", "--", "cmd.exe", "/d", "/c", "exit", "42",
        ])
        .status()
        .unwrap();
    assert_eq!(child.code(), Some(42));
}

#[test]
fn busy_and_timeout()
{
    let f = Fixture::new();
    let marker = f.root.join("ready");
    let release = f.root.join("release");
    let mut holder = f
        .cmd()
        .args([
            "run",
            "--owner",
            "holder",
            "--",
            "pwsh",
            "-NoProfile",
            "-Command",
        ])
        .arg(format!(
            "Set-Content -LiteralPath '{}' -Value ok; while (!(Test-Path -LiteralPath '{}')) {{ Start-Sleep -Milliseconds 25 }}",
            marker.display(), release.display()
        ))
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while !marker.exists()
    {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = f
        .cmd()
        .args([
            "run", "--owner", "other", "--wait", "1", "--", "cmd.exe", "/c", "exit", "0",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(75));
    assert!(String::from_utf8_lossy(&output.stderr).contains("holder"));
    fs::write(release, "release").unwrap();
    holder.wait().unwrap();
}
#[test]
fn pwsh_on_path_propagates_exit_code_and_drains_descendant()
{
    let f = Fixture::new();
    let marker = f.root.join("pid");
    let script = format!(
        "$p = Start-Process pwsh -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 30' -PassThru; Set-Content -LiteralPath '{}' -Value $p.Id; exit 42",
        marker.display()
    );
    let status = f
        .cmd()
        .args([
            "run",
            "--owner",
            "tree",
            "--",
            "pwsh",
            "-NoProfile",
            "-Command",
        ])
        .arg(script)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(42));
    let pid: u32 = fs::read_to_string(marker).unwrap().trim().parse().unwrap();
    let check = Command::new("pwsh")
        .args(["-NoProfile", "-Command"])
        .arg(format!(
            "if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ exit 1 }}"
        ))
        .status()
        .unwrap();
    assert!(check.success(), "descendant survived lease");
}

#[test]
fn test_mode_rejects_default_paths()
{
    let output = Command::new(env!("CARGO_BIN_EXE_agentmutex"))
        .env("AGENTMUTEX_TEST_ROOT", std::env::temp_dir())
        .env_remove("AGENTMUTEX_LOCK_PATH")
        .env_remove("AGENTMUTEX_QUEUE_DIR")
        .arg("status")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("tests must provide isolated"));
}

#[test]
fn missing_helper_and_partial_overrides_fail()
{
    let f = Fixture::new();
    let copy = f.root.join("agentmutex.exe");
    fs::copy(env!("CARGO_BIN_EXE_agentmutex"), &copy).unwrap();
    let base = || {
        let mut c = Command::new(&copy);
        c.env_remove("AGENTMUTEX_TEST_ROOT")
            .env_remove("AGENTMUTEX_INSTALL_DIR")
            .env_remove("AGENTMUTEX_LOCK_PATH")
            .env_remove("AGENTMUTEX_QUEUE_DIR")
            .env("LOCALAPPDATA", &f.root);
        c
    };
    let missing = base().arg("status").output().unwrap();
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("helper not found"));
    for flag in ["--lock-path", "--queue-dir"]
    {
        let output = base()
            .arg(flag)
            .arg(f.root.join("override"))
            .arg("status")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
    }
    assert!(
        base()
            .arg("--lock-path")
            .arg(f.root.join("lock"))
            .arg("--queue-dir")
            .arg(f.root.join("queue"))
            .arg("status")
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn fixture_root_rejects_outside_paths()
{
    let f = Fixture::new();
    let other = Fixture::new();
    for (lock, queue) in [
        (other.root.join("lock"), f.root.join("queue")),
        (f.root.join("lock"), other.root.join("queue")),
    ]
    {
        let output = Command::new(env!("CARGO_BIN_EXE_agentmutex"))
            .env("AGENTMUTEX_TEST_ROOT", &f.root)
            .env("AGENTMUTEX_TESTING", "0")
            .arg("--lock-path")
            .arg(lock)
            .arg("--queue-dir")
            .arg(queue)
            .arg("status")
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("outside AGENTMUTEX_TEST_ROOT"));
    }
}

#[test]
fn redirected_output_reaches_caller()
{
    let f = Fixture::new();
    use std::{io::Write, process::Stdio};
    let mut child = f
        .cmd()
        .args([
            "run",
            "--owner",
            "output",
            "--",
            "pwsh",
            "-NoProfile",
            "-Command",
            "[Console]::Out.Write([Console]::In.ReadLine()); [Console]::Error.Write('err')",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"out\n").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"out");
    assert_eq!(output.stderr, b"err");
}

#[test]
fn resource_arguments()
{
    let f = Fixture::new();
    for bad in [
        &["status", "--resource", "cpu"][..],
        &["status", "--resource", ""],
        &["status", "--resource", "gpu,"],
        &["status", "--resource"],
        &["run", "--owner", "x", "--resource", "GPUs", "--", "cmd.exe"],
    ]
    {
        let output = f.cmd().args(bad).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{bad:?}");
    }
    for good in [
        &["--resource", "gpu"][..],
        &["--resource", "focus,gpu"],
        &["--resource", "gpu", "--resource", "gpu"],
    ]
    {
        let output = f.cmd().arg("status").args(good).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "FREE");
    }
}

#[test]
fn partial_run_status_json_and_busy_exit_code()
{
    let f = Fixture::new();
    let marker = f.root.join("ready");
    let release = f.root.join("release");
    let mut holder = f
        .cmd()
        .args(["run", "--owner", "trainer", "--resource", "gpu", "--"])
        .args(["pwsh", "-NoProfile", "-Command"])
        .arg(format!(
            "Set-Content -LiteralPath '{}' -Value ok; while (!(Test-Path -LiteralPath '{}')) {{ Start-Sleep -Milliseconds 25 }}",
            marker.display(), release.display()
        ))
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while !marker.exists()
    {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    let json = |args: &[&str]| -> serde_json::Value {
        let output = f
            .cmd()
            .args(["status", "--json"])
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let all = json(&[]);
    assert_eq!(all["status"], "BUSY");
    assert_eq!(all["holder"]["owner"], "trainer");
    assert_eq!(all["resources"]["gpu"]["status"], "BUSY");
    assert_eq!(all["resources"]["gpu"]["holder"]["owner"], "trainer");
    assert_eq!(
        all["resources"]["focus"],
        serde_json::json!({"status":"FREE"})
    );
    assert_eq!(json(&["--resource", "focus"])["status"], "FREE");
    assert_eq!(json(&["--resource", "gpu"])["status"], "BUSY");
    let run = |resource: &str| {
        f.cmd()
            .args(["run", "--owner", "other", "--resource", resource, "--"])
            .args(["cmd.exe", "/c", "exit", "0"])
            .output()
            .unwrap()
    };
    assert_eq!(run("focus").status.code(), Some(0));
    let busy = run("gpu");
    assert_eq!(busy.status.code(), Some(75));
    assert!(String::from_utf8_lossy(&busy.stderr).contains("gpu busy after 0 s."));
    assert_eq!(run("gpu,focus").status.code(), Some(75));
    fs::write(release, "release").unwrap();
    holder.wait().unwrap();
}
