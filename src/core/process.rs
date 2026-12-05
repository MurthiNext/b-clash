use std::{
    io,
    path::Path,
    process::{ExitStatus, Stdio},
};

use tokio::process::{Child, Command};

use crate::config::LocalController;

pub struct Process {
    child: Child,
    #[cfg(windows)]
    _job: windows::Job,
}

impl Process {
    pub async fn spawn(
        binary: &Path,
        work: &Path,
        config: &Path,
        local: Option<&LocalController>,
    ) -> io::Result<Self> {
        let mut command = Command::new(binary);
        command
            .arg("-d")
            .arg(work)
            .arg("-f")
            .arg(config)
            .current_dir(work)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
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
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);

        #[cfg(windows)]
        {
            let job = windows::Job::new()?;
            let mut child = command.spawn()?;
            if let Err(error) = job.assign(&child) {
                let _ = child.kill().await;
                return Err(error);
            }
            Ok(Self { child, _job: job })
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
        #[cfg(unix)]
        if let Some(pid) = self.child.id() {
            use nix::{
                sys::signal::{Signal, kill},
                unistd::Pid,
            };
            let _ = kill(Pid::from_raw(pid as i32), Signal::SIGTERM);
            if let Ok(Ok(_)) =
                tokio::time::timeout(std::time::Duration::from_secs(3), self.wait()).await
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
        mem::size_of,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr,
    };

    use tokio::process::Child;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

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
                .ok_or_else(|| io::Error::other("Kernel process has exited"))?;
            if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
}
