use super::*;
use std::{cell::RefCell, sync::Mutex};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, GetHandleInformation, HANDLE_FLAG_INHERIT,
};

// The Windows console handler and its flags are process-wide.
static CONSOLE_TEST: Mutex<()> = Mutex::new(());

#[test]
fn rejects_the_invalid_standard_handle()
{
    let Err(error) = prepare_std(STD_INPUT_HANDLE, INVALID_HANDLE_VALUE)
    else
    {
        panic!("accepted the current-process pseudo-handle");
    };
    assert!(error.to_string().contains("cannot get standard handle"));
}

#[test]
fn missing_standard_handles_open_inheritable_nul()
{
    use std::{
        fs::File,
        io::{Read, Write},
        os::windows::io::FromRawHandle,
    };

    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
    {
        let handle = prepare_std(which, null_mut()).unwrap();
        let mut flags = 0;
        assert_ne!(unsafe { GetHandleInformation(handle.0, &mut flags) }, 0);
        assert_ne!(flags & HANDLE_FLAG_INHERIT, 0);

        // Transfer ownership to File to exercise the handle's access mode.
        let raw = handle.0;
        std::mem::forget(handle);
        let mut file = unsafe { File::from_raw_handle(raw) };
        let mut byte = [0];
        if which == STD_INPUT_HANDLE
        {
            assert_eq!(file.read(&mut byte).unwrap(), 0);
            assert!(file.write_all(b"x").is_err());
        }
        else
        {
            file.write_all(b"x").unwrap();
            assert!(file.read(&mut byte).is_err());
        }
    }
}

#[derive(Default)]
struct CreationProbe
{
    reject_direct: bool,
    attempts: RefCell<Vec<bool>>,
}

impl JobApi for CreationProbe
{
    fn create_process(
        &self,
        command: &mut [u16],
        flags: u32,
        startup: &STARTUPINFOEXW,
    ) -> io::Result<PROCESS_INFORMATION>
    {
        let suspended = flags & CREATE_SUSPENDED != 0;
        self.attempts.borrow_mut().push(suspended);
        if self.reject_direct && !suspended
        {
            command.fill(0);
            return Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED as i32));
        }
        WindowsJobApi.create_process(command, flags, startup)
    }
}

#[test]
fn creates_a_real_child_directly_in_the_job()
{
    let _serial = CONSOLE_TEST.lock().unwrap();
    let api = CreationProbe::default();
    let args = ["cmd.exe", "/d", "/c", "exit", "42"].map(OsString::from);
    assert_eq!(run_with_api(&args, &api).unwrap(), 42);
    assert_eq!(*api.attempts.borrow(), [false]);
}

#[test]
fn direct_creation_failure_falls_back_to_a_real_suspended_child()
{
    let _serial = CONSOLE_TEST.lock().unwrap();
    let api = CreationProbe {
        reject_direct: true,
        ..CreationProbe::default()
    };
    let args = ["cmd.exe", "/d", "/c", "exit", "42"].map(OsString::from);
    assert_eq!(run_with_api(&args, &api).unwrap(), 42);
    assert_eq!(*api.attempts.borrow(), [false, true]);
}

#[derive(Default)]
struct DrainFailure
{
    queries: std::cell::Cell<u32>,
}

impl JobApi for DrainFailure
{
    fn active_processes(&self, _: &Handle) -> io::Result<u32>
    {
        self.queries.set(self.queries.get() + 1);
        Err(io::Error::other("injected job accounting failure"))
    }
}

#[test]
fn unconfirmed_drain_returns_an_error_and_releases_the_lease()
{
    use agentmutex_core::{Acquire, Settings, acquire};
    use std::{env, fs};

    let _serial = CONSOLE_TEST.lock().unwrap();
    let root = std::path::PathBuf::from(env::var_os("AGENTMUTEX_TEST_ROOT").unwrap())
        .join(format!("job-drain-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let lock = root.join("lock");
    let settings = Settings::new(lock.clone(), root.join("queue"));
    let api = DrainFailure::default();
    let args = ["cmd.exe", "/d", "/c", "exit", "42"].map(OsString::from);
    let result = (|| -> io::Result<u32> {
        let Acquire::Acquired(lease) = acquire(&settings, "drain test", Duration::ZERO)?
        else
        {
            panic!("fixture lease unavailable");
        };
        let code = run_with_api(&args, &api)?;
        lease.release()?;
        Ok(code)
    })();
    let label_cleared = fs::metadata(&lock).unwrap().len() == 0;
    let reacquired = matches!(
        acquire(&settings, "after drain error", Duration::ZERO).unwrap(),
        Acquire::Acquired(_)
    );
    fs::remove_dir_all(&root).unwrap();

    let message = result.unwrap_err().to_string();
    assert!(message.contains("job termination could not be confirmed"));
    assert!(message.contains("injected job accounting failure"));
    assert!(api.queries.get() > 1, "drain did not retry");
    assert!(
        label_cleared,
        "the error path left the lease label in place"
    );
    assert!(reacquired, "the error path kept the lease open");
}

struct ConsoleEventProbe
{
    event: u32,
    handler: RefCell<Option<thread::JoinHandle<i32>>>,
    child: RefCell<Option<Handle>>,
}

impl JobApi for ConsoleEventProbe
{
    fn create_process(
        &self,
        command: &mut [u16],
        flags: u32,
        startup: &STARTUPINFOEXW,
    ) -> io::Result<PROCESS_INFORMATION>
    {
        // Keep the child alive until the handler requests termination, independent
        // of how soon the scheduler would otherwise run it.
        let process = WindowsJobApi.create_process(command, flags | CREATE_SUSPENDED, startup)?;
        let current = unsafe { GetCurrentProcess() };
        let mut duplicate = null_mut();
        assert_ne!(
            unsafe {
                DuplicateHandle(
                    current,
                    process.hProcess,
                    current,
                    &mut duplicate,
                    0,
                    0,
                    DUPLICATE_SAME_ACCESS,
                )
            },
            0
        );
        self.child.replace(Some(Handle(duplicate)));
        assert_eq!(unsafe { WaitForSingleObject(duplicate, 0) }, WAIT_TIMEOUT);

        let event = self.event;
        self.handler.replace(Some(thread::spawn(move || unsafe {
            console_handler(event)
        })));
        let deadline = Instant::now() + Duration::from_secs(2);
        while !INTERRUPTED.load(Ordering::SeqCst)
        {
            assert!(Instant::now() < deadline, "console handler did not start");
            thread::sleep(Duration::from_millis(1));
        }
        Ok(process)
    }

    fn active_processes(&self, job: &Handle) -> io::Result<u32>
    {
        assert!(
            !self.handler.borrow().as_ref().unwrap().is_finished(),
            "console handler returned before job accounting finished"
        );
        WindowsJobApi.active_processes(job)
    }
}

#[test]
fn ctrl_c_and_close_drain_before_the_handler_returns()
{
    let _serial = CONSOLE_TEST.lock().unwrap();
    let args = ["cmd.exe", "/d", "/c", "exit", "42"].map(OsString::from);
    for event in [CTRL_C_EVENT, CTRL_CLOSE_EVENT]
    {
        let api = ConsoleEventProbe {
            event,
            handler: RefCell::new(None),
            child: RefCell::new(None),
        };
        let result = run_with_api(&args, &api);
        assert_eq!(api.handler.into_inner().unwrap().join().unwrap(), 1);
        assert_eq!(
            result.unwrap_err().to_string(),
            "console control event received"
        );
        let child = api.child.into_inner().unwrap();
        // Job accounting and the process object's signaled state need not become
        // observable at the same instant.
        assert_eq!(unsafe { WaitForSingleObject(child.0, 3000) }, WAIT_OBJECT_0);
    }
}

#[test]
fn creation_flags_cover_console_and_suspension()
{
    for has_console in [false, true]
    {
        for suspended in [false, true]
        {
            let flags = super::creation_flags(has_console, suspended);
            assert_eq!(flags & super::CREATE_NO_WINDOW != 0, !has_console);
            assert_eq!(flags & super::CREATE_SUSPENDED != 0, suspended);
            assert_ne!(flags & super::EXTENDED_STARTUPINFO_PRESENT, 0);
        }
    }
}
