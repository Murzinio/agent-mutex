//! Put the child in a kill-on-close job before it can create descendants.
use std::{
    ffi::OsString,
    io,
    mem::{size_of, zeroed},
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, GENERIC_READ, GENERIC_WRITE, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    },
    System::{
        Console::{
            CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT,
            CTRL_SHUTDOWN_EVENT, GetConsoleWindow, GetStdHandle, STD_ERROR_HANDLE,
            STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
            QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        },
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessW, DeleteProcThreadAttributeList,
            EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess,
            InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
            ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
            UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};
struct Handle(HANDLE);
impl Drop for Handle
{
    fn drop(&mut self)
    {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
static CLEANED: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn console_handler(event: u32) -> i32
{
    if !matches!(
        event,
        CTRL_C_EVENT
            | CTRL_BREAK_EVENT
            | CTRL_CLOSE_EVENT
            | CTRL_LOGOFF_EVENT
            | CTRL_SHUTDOWN_EVENT
    )
    {
        return 0;
    }
    INTERRUPTED.store(true, Ordering::SeqCst);
    // Console-close handlers must stay alive while the main thread drains the job.
    let deadline = Instant::now() + Duration::from_secs(4);
    while !CLEANED.load(Ordering::SeqCst) && Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(10));
    }
    1
}
struct ConsoleGuard;
impl ConsoleGuard
{
    fn new() -> io::Result<Self>
    {
        INTERRUPTED.store(false, Ordering::SeqCst);
        CLEANED.store(false, Ordering::SeqCst);
        if unsafe { SetConsoleCtrlHandler(Some(console_handler), 1) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self)
    }
}
impl Drop for ConsoleGuard
{
    fn drop(&mut self)
    {
        CLEANED.store(true, Ordering::SeqCst);
        unsafe {
            SetConsoleCtrlHandler(Some(console_handler), 0);
        }
    }
}
fn terminate_and_drain(api: &impl JobApi, job: &Handle) -> io::Result<()>
{
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut last_error = None;
    loop
    {
        if let Err(error) = api.terminate_job(job)
        {
            last_error = Some(error);
        }
        match api.active_processes(job)
        {
            Ok(0) => return Ok(()),
            Ok(_) =>
            {}
            Err(error) => last_error = Some(error),
        }
        if Instant::now() >= deadline
        {
            return Err(io::Error::other(format!(
                "job termination could not be confirmed: {}",
                last_error.map_or_else(|| "timed out".into(), |e| e.to_string())
            )));
        }
        thread::sleep(Duration::from_millis(10));
    }
}
struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for Attributes
{
    fn drop(&mut self)
    {
        unsafe { DeleteProcThreadAttributeList(self.0) }
    }
}
fn duplicate_std(which: u32) -> io::Result<Handle>
{
    let source = unsafe { GetStdHandle(which) };
    prepare_std(which, source)
}

fn prepare_std(which: u32, source: HANDLE) -> io::Result<Handle>
{
    // INVALID_HANDLE_VALUE aliases the current-process pseudo-handle.
    if source == INVALID_HANDLE_VALUE
    {
        return Err(io::Error::other(format!(
            "cannot get standard handle: {}",
            io::Error::last_os_error()
        )));
    }

    unsafe {
        if source.is_null()
        {
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: null_mut(),
                bInheritHandle: 1,
            };
            let access = if which == STD_INPUT_HANDLE
            {
                GENERIC_READ
            }
            else
            {
                GENERIC_WRITE
            };
            let handle = CreateFileW(
                windows_sys::w!("NUL"),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                &security,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE
            {
                return Err(io::Error::other(format!(
                    "cannot open NUL for standard handle: {}",
                    io::Error::last_os_error()
                )));
            }
            return Ok(Handle(handle));
        }

        let mut target = null_mut();
        if DuplicateHandle(
            GetCurrentProcess(),
            source,
            GetCurrentProcess(),
            &mut target,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        ) == 0
        {
            return Err(io::Error::other(format!(
                "cannot duplicate standard handle: {}",
                io::Error::last_os_error()
            )));
        }
        Ok(Handle(target))
    }
}
// Windows CRT argument quoting, preserving arbitrary UTF-16 including unpaired surrogates.
fn quote(arg: &OsString) -> Vec<u16>
{
    let raw: Vec<u16> = arg.encode_wide().collect();
    if !raw.is_empty()
        && !raw
            .iter()
            .any(|c| *c == b' ' as u16 || *c == b'\t' as u16 || *c == b'"' as u16)
    {
        return raw;
    }
    let mut out = vec![b'"' as u16];
    let mut slashes = 0;
    for c in arg.encode_wide()
    {
        if c == b'\\' as u16
        {
            slashes += 1;
            continue;
        }
        if c == b'"' as u16
        {
            out.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2 + 1));
        }
        else
        {
            out.extend(std::iter::repeat_n(b'\\' as u16, slashes));
        }
        slashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
    out.push(b'"' as u16);
    out
}
trait JobApi
{
    fn create_process(
        &self,
        command: &mut [u16],
        flags: u32,
        startup: &STARTUPINFOEXW,
    ) -> io::Result<PROCESS_INFORMATION>
    {
        unsafe {
            let mut process = zeroed();
            if CreateProcessW(
                null(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                flags,
                null(),
                null(),
                &startup.StartupInfo,
                &mut process,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(process)
        }
    }

    fn terminate_job(&self, job: &Handle) -> io::Result<()>
    {
        if unsafe { TerminateJobObject(job.0, 1) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn active_processes(&self, job: &Handle) -> io::Result<u32>
    {
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
            if QueryInformationJobObject(
                job.0,
                JobObjectBasicAccountingInformation,
                &mut info as *mut _ as _,
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(info.ActiveProcesses)
        }
    }
}
struct WindowsJobApi;
impl JobApi for WindowsJobApi {}

fn create_child(
    api: &impl JobApi,
    command: &[u16],
    handles: &[HANDLE; 3],
    job: Option<&Handle>,
) -> io::Result<PROCESS_INFORMATION>
{
    unsafe {
        let count = if job.is_some() { 2 } else { 1 };
        let mut size = 0usize;
        InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size);
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        let attributes = storage.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
        if InitializeProcThreadAttributeList(attributes, count, 0, &mut size) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let _attributes = Attributes(attributes);
        if UpdateProcThreadAttribute(
            attributes,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            handles.as_ptr() as _,
            size_of::<[HANDLE; 3]>(),
            null_mut(),
            null(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if let Some(job) = job
            && UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                &job.0 as *const _ as _,
                size_of::<HANDLE>(),
                null_mut(),
                null(),
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut startup: STARTUPINFOEXW = zeroed();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = handles[0];
        startup.StartupInfo.hStdOutput = handles[1];
        startup.StartupInfo.hStdError = handles[2];
        startup.lpAttributeList = attributes;
        // CreateProcessW can mutate its command line, even on failure.
        let mut command = command.to_vec();
        let flags = creation_flags(!GetConsoleWindow().is_null(), job.is_none());
        api.create_process(&mut command, flags, &startup)
    }
}

fn creation_flags(has_console: bool, suspended: bool) -> u32
{
    EXTENDED_STARTUPINFO_PRESENT
        | if has_console { 0 } else { CREATE_NO_WINDOW }
        | if suspended { CREATE_SUSPENDED } else { 0 }
}

fn create_job() -> io::Result<Handle>
{
    unsafe {
        let raw_job = CreateJobObjectW(null(), null());
        if raw_job.is_null()
        {
            return Err(io::Error::last_os_error());
        }
        let job = Handle(raw_job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as _,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

pub fn run(args: &[OsString]) -> io::Result<u32>
{
    run_with_api(args, &WindowsJobApi)
}

fn run_with_api(args: &[OsString], api: &impl JobApi) -> io::Result<u32>
{
    unsafe {
        let _console = ConsoleGuard::new()?;
        let mut command = Vec::new();
        for (i, arg) in args.iter().enumerate()
        {
            if i > 0
            {
                command.push(b' ' as u16);
            }
            command.extend(quote(arg));
        }
        command.push(0);
        let stdin = duplicate_std(STD_INPUT_HANDLE)?;
        let stdout = duplicate_std(STD_OUTPUT_HANDLE)?;
        let stderr = duplicate_std(STD_ERROR_HANDLE)?;
        let handles = [stdin.0, stdout.0, stderr.0];
        let mut job = create_job()?;
        let (process, suspended) = match create_child(api, &command, &handles, Some(&job))
        {
            Ok(process) => (process, false),
            Err(direct_error) =>
            {
                // A failed job-list launch can leave the job unusable for assignment.
                drop(job);
                job = create_job()?;
                let process = create_child(api, &command, &handles, None).map_err(|error| {
                    io::Error::other(format!(
                        "could not create suspended child: {error}; direct creation failed: {direct_error}"
                    ))
                })?;
                (process, true)
            }
        };
        let proc = Handle(process.hProcess);
        let primary_thread = Handle(process.hThread);
        if suspended && AssignProcessToJobObject(job.0, proc.0) == 0
        {
            let err = format!(
                "could not assign suspended child to job: {}",
                io::Error::last_os_error()
            );
            if TerminateProcess(proc.0, 1) == 0
            {
                return Err(io::Error::other(format!(
                    "{err}; could not terminate suspended child: {}",
                    io::Error::last_os_error()
                )));
            }
            if WaitForSingleObject(proc.0, 3000) != WAIT_OBJECT_0
            {
                return Err(io::Error::other(format!(
                    "{err}; suspended child did not terminate"
                )));
            }
            return Err(io::Error::other(err));
        }
        let result = (|| -> io::Result<u32> {
            if suspended && ResumeThread(primary_thread.0) == u32::MAX
            {
                return Err(io::Error::other(format!(
                    "could not resume suspended child: {}",
                    io::Error::last_os_error()
                )));
            }
            loop
            {
                if INTERRUPTED.load(Ordering::SeqCst)
                {
                    return Err(io::Error::other("console control event received"));
                }
                match WaitForSingleObject(proc.0, 50)
                {
                    WAIT_OBJECT_0 =>
                    {
                        if INTERRUPTED.load(Ordering::SeqCst)
                        {
                            return Err(io::Error::other("console control event received"));
                        }
                        break;
                    }
                    WAIT_TIMEOUT =>
                    {}
                    _ => return Err(io::Error::last_os_error()),
                }
            }
            let mut code = 0;
            if GetExitCodeProcess(proc.0, &mut code) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(code)
        })();
        let cleanup = terminate_and_drain(api, &job);
        match (result, cleanup)
        {
            (_, Err(error)) => Err(error),
            (result, Ok(())) => result,
        }
    }
}

#[cfg(test)]
#[path = "../tests/job/windows.rs"]
mod tests;
