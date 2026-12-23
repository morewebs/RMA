//! A command's processes, all of them: a job object on Windows, a process
//! group elsewhere. Ending one ends everything the command started.

use std::fs::File;
use std::io;
use std::time::Duration;

use tokio::process::{Child, Command};

pub(super) use platform::{Tree, output_pipe};

/// How often a wait looks again.
const STEP: Duration = Duration::from_millis(10);
/// How long processes get to clean up after a polite request.
#[cfg(unix)]
const GRACE: Duration = Duration::from_secs(2);
/// How long to wait for processes that are being killed.
const KILL_WAIT: Duration = Duration::from_secs(5);

/// Starts `command` with everything it will ever start inside a new tree. Its
/// output, normal and error, arrives in one pipe in the order it was written.
pub(super) fn spawn(mut command: Command) -> io::Result<(Child, Tree, File)> {
    let (reader, writer) = output_pipe()?;
    command
        .stdin(std::process::Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    let (child, tree) = Tree::start(&mut command)?;
    // `command` is dropped here and closes this process's writing ends.
    Ok((child, tree, reader))
}

impl Tree {
    /// Ends every process and returns when they are gone.
    pub async fn end(&self, child: Option<&mut Child>) {
        #[cfg(unix)]
        let mut child = child;
        #[cfg(unix)]
        {
            self.ask();
            if self.gone_within(child.as_deref_mut(), GRACE).await {
                return;
            }
        }
        self.kill();
        self.gone_within(child, KILL_WAIT).await;
    }

    pub async fn gone_within(&self, child: Option<&mut Child>, limit: Duration) -> bool {
        tokio::time::timeout(limit, async {
            if let Some(child) = child {
                let _ = child.wait().await;
            }
            while self.alive() {
                tokio::time::sleep(STEP).await;
            }
        })
        .await
        .is_ok()
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod platform {
    use std::fs::File;
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr;

    use tokio::process::{Child, Command};
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn CreatePipe(
            read: *mut HANDLE,
            write: *mut HANDLE,
            attributes: *const core::ffi::c_void,
            size: u32,
        ) -> i32;
    }

    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtResumeProcess(process: HANDLE) -> i32;
    }

    pub fn output_pipe() -> io::Result<(File, File)> {
        let (mut read, mut write) = (ptr::null_mut(), ptr::null_mut());
        // SAFETY: both handles are written before a success is reported, and
        // are owned by nobody else. Without attributes they are not inherited.
        unsafe {
            if CreatePipe(&mut read, &mut write, ptr::null(), 64 * 1024) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok((File::from_raw_handle(read), File::from_raw_handle(write)))
        }
    }

    /// Ends its processes when dropped.
    pub struct Tree {
        job: OwnedHandle,
    }

    impl Tree {
        /// The process starts suspended, joins the job, and only then runs,
        /// so nothing it starts can be outside. The job sits inside any job
        /// this process is in, and does not allow breaking away.
        pub fn start(command: &mut Command) -> io::Result<(Child, Self)> {
            let tree = Self::new()?;
            command
                .kill_on_drop(true)
                .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
            let child = command.spawn()?;
            let process = child
                .raw_handle()
                .ok_or_else(|| io::Error::other("the shell ended at once"))?;
            // SAFETY: the job and the process handle are both open here. If
            // this fails, dropping the child ends the suspended process.
            unsafe {
                if AssignProcessToJobObject(tree.job.as_raw_handle(), process) == 0 {
                    return Err(io::Error::last_os_error());
                }
                let status = NtResumeProcess(process);
                if status < 0 {
                    return Err(io::Error::other(format!(
                        "the shell could not be started (status {status:#x})"
                    )));
                }
            }
            Ok((child, tree))
        }

        fn new() -> io::Result<Self> {
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the handle is checked before it is owned, and the limits
            // outlive the call that reads them.
            unsafe {
                let job = CreateJobObjectW(ptr::null(), ptr::null());
                if job.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let job = OwnedHandle::from_raw_handle(job);
                let set = SetInformationJobObject(
                    job.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    ptr::from_ref(&limits).cast(),
                    size_of_val(&limits) as u32,
                );
                if set == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self { job })
            }
        }

        pub fn kill(&self) {
            // SAFETY: the job handle is open for as long as self lives.
            unsafe {
                TerminateJobObject(self.job.as_raw_handle(), 1);
            }
        }

        pub fn alive(&self) -> bool {
            let mut counts = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: the job handle is open, and the buffer has the size
            // that is passed with it.
            let read = unsafe {
                QueryInformationJobObject(
                    self.job.as_raw_handle(),
                    JobObjectBasicAccountingInformation,
                    ptr::from_mut(&mut counts).cast(),
                    size_of_val(&counts) as u32,
                    ptr::null_mut(),
                )
            };
            read != 0 && counts.ActiveProcesses > 0
        }
    }
}

#[cfg(unix)]
#[allow(unsafe_code)]
mod platform {
    use std::fs::File;
    use std::io;
    use std::os::fd::FromRawFd;

    use tokio::process::{Child, Command};

    pub fn output_pipe() -> io::Result<(File, File)> {
        let mut ends = [0; 2];
        // SAFETY: the array has room for both descriptors, which are owned by
        // nobody else once the call succeeds.
        unsafe {
            #[cfg(any(target_os = "linux", target_os = "android"))]
            if libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
                return Err(io::Error::last_os_error());
            }
            #[cfg(not(any(target_os = "linux", target_os = "android")))]
            {
                if libc::pipe(ends.as_mut_ptr()) != 0 {
                    return Err(io::Error::last_os_error());
                }
                for end in ends {
                    libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC);
                }
            }
            Ok((File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1])))
        }
    }

    pub struct Tree {
        group: libc::pid_t,
    }

    impl Tree {
        /// The process leads a new session, and so a new group, and has no
        /// terminal to ask questions on.
        pub fn start(command: &mut Command) -> io::Result<(Child, Self)> {
            // SAFETY: setsid is safe to call between fork and exec.
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            let child = command.spawn()?;
            let group = child
                .id()
                .and_then(|id| libc::pid_t::try_from(id).ok())
                .ok_or_else(|| io::Error::other("the shell ended at once"))?;
            Ok((child, Self { group }))
        }

        fn signal(&self, signal: libc::c_int) -> bool {
            // SAFETY: a plain system call; the group id came from setsid.
            unsafe { libc::kill(-self.group, signal) == 0 }
        }

        pub fn ask(&self) {
            self.signal(libc::SIGTERM);
        }

        pub fn kill(&self) {
            self.signal(libc::SIGKILL);
        }

        pub fn alive(&self) -> bool {
            self.signal(0)
        }
    }
}
