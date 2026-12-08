use std::{
    fs::File,
    io,
    path::Path,
    process::{ExitStatus, Stdio},
    time::Duration,
};

use tokio::process::{Child, Command};

use super::config::LocalController;

pub struct Process {
    child: Child,
    #[cfg(windows)]
    _job: windows::Job,
    #[cfg(windows)]
    console: Option<windows::Console>,
}

impl Process {
    pub async fn spawn(
        binary: &Path,
        work: &Path,
        config: &Path,
        local: Option<&LocalController>,
        log: Option<&Path>,
        #[cfg(windows)] store_fake_ip: bool,
    ) -> io::Result<Self> {
        let mut command = Command::new(binary);
        command
            .arg("-d")
            .arg(work)
            .arg("-f")
            .arg(config)
            .current_dir(work)
            .stdin(Stdio::null())
            .kill_on_drop(true);
        if let Some(path) = log {
            let stdout = File::create(path)?;
            command
                .stdout(Stdio::from(stdout.try_clone()?))
                .stderr(Stdio::from(stdout));
        } else {
            command.stdout(Stdio::null()).stderr(Stdio::null());
        }
        for (key, _) in std::env::vars_os() {
            let name = key.to_string_lossy().to_ascii_uppercase();
            if name.starts_with("CLASH_OVERRIDE_")
                || matches!(
                    name.as_str(),
                    "CLASH_CONFIG_STRING" | "CLASH_POST_UP" | "CLASH_POST_DOWN"
                )
            {
                command.env_remove(key);
            }
        }
        if let Some(local) = local {
            command.env("CLASH_OVERRIDE_EXTERNAL_CONTROLLER", &local.address);
            command.env("CLASH_OVERRIDE_SECRET", &local.secret);
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
            };

            let console = if store_fake_ip {
                command.creation_flags(CREATE_NEW_PROCESS_GROUP);
                Some(windows::Console::acquire()?)
            } else {
                command.creation_flags(CREATE_NO_WINDOW);
                None
            };
            let job = windows::Job::new()?;
            let mut child = command.spawn()?;
            if let Err(error) = job.assign(&child) {
                let _ = child.kill().await;
                return Err(error);
            }
            Ok(Self {
                child,
                _job: job,
                console,
            })
        }
        #[cfg(unix)]
        {
            Ok(Self {
                child: command.spawn()?,
            })
        }
    }

    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child.wait().await
    }

    pub async fn stop(&mut self) -> io::Result<()> {
        if let Some(pid) = self.child.id() {
            #[cfg(unix)]
            let signaled = {
                use nix::{
                    sys::signal::{Signal, kill},
                    unistd::Pid,
                };
                kill(Pid::from_raw(pid as i32), Signal::SIGTERM).is_ok()
            };
            #[cfg(windows)]
            let signaled = self
                .console
                .as_ref()
                .is_some_and(|console| console.interrupt(pid));
            if signaled
                && let Ok(Ok(_)) = tokio::time::timeout(Duration::from_secs(5), self.wait()).await
            {
                return Ok(());
            }
        }
        self.child.kill().await
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        io,
        mem::{size_of, transmute},
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr,
    };

    use tokio::process::Child;
    use windows_sys::Win32::System::Console::{
        AllocConsole, CTRL_BREAK_EVENT, FreeConsole, GenerateConsoleCtrlEvent,
        GetConsoleProcessList, GetConsoleWindow,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};

    use crate::i18n;

    pub struct Console {
        owned: bool,
    }

    impl Console {
        pub fn acquire() -> io::Result<Self> {
            let mut attached = 0;
            if unsafe { GetConsoleProcessList(&mut attached, 1) } != 0 {
                return Ok(Self { owned: false });
            }
            if !Self::allocate_without_window() {
                if unsafe { AllocConsole() } == 0 {
                    return Err(io::Error::last_os_error());
                }
                let window = unsafe { GetConsoleWindow() };
                if !window.is_null() {
                    unsafe { ShowWindow(window, SW_HIDE) };
                }
            }
            Ok(Self { owned: true })
        }

        fn allocate_without_window() -> bool {
            #[repr(C)]
            struct Options {
                mode: i32,
                use_show_window: i32,
                show_window: u16,
            }
            type Allocate = unsafe extern "system" fn(*const Options, *mut i32) -> i32;
            const NO_WINDOW: i32 = 2;

            let kernel = unsafe { GetModuleHandleA(c"kernel32.dll".as_ptr().cast()) };
            if kernel.is_null() {
                return false;
            }
            // 旧版 Windows 没有 AllocConsoleWithOptions。
            let Some(allocate) =
                (unsafe { GetProcAddress(kernel, c"AllocConsoleWithOptions".as_ptr().cast()) })
            else {
                return false;
            };
            let allocate: Allocate = unsafe { transmute(allocate) };
            let options = Options {
                mode: NO_WINDOW,
                use_show_window: 0,
                show_window: 0,
            };
            unsafe { allocate(&options, ptr::null_mut()) >= 0 }
        }

        pub fn interrupt(&self, group: u32) -> bool {
            unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, group) != 0 }
        }
    }

    impl Drop for Console {
        fn drop(&mut self) {
            if self.owned {
                unsafe { FreeConsole() };
            }
        }
    }

    pub struct Job(OwnedHandle);

    impl Job {
        pub fn new() -> io::Result<Self> {
            let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let configured = unsafe {
                SetInformationJobObject(
                    job.0.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    ptr::from_ref(&limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if configured == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }

        pub fn assign(&self, child: &Child) -> io::Result<()> {
            let process = child
                .raw_handle()
                .ok_or_else(|| io::Error::other(i18n::get("bclash.error.kernel_process_exited")))?;
            if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
}
