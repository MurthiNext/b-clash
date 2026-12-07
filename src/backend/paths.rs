use std::{
    fs::{self, File},
    path::PathBuf,
    time::Duration,
};

use crate::i18n;

pub struct Paths {
    pub work: PathBuf,
    pub config: PathBuf,
    pub config_dir: PathBuf,
    wait_for_previous: bool,
}

impl Paths {
    pub fn new(config_dir: PathBuf, wait_for_previous: bool) -> Self {
        Self {
            work: config_dir.join("mihomo"),
            config: config_dir.join("config.yaml"),
            config_dir,
            wait_for_previous,
        }
    }

    pub(crate) async fn lock(&self) -> Result<File, String> {
        let mut directory = fs::DirBuilder::new();
        directory.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            directory.mode(0o700);
        }
        directory
            .create(&self.work)
            .map_err(|err| i18n::format("bclash.error.data_dir", &[&err.kind()]))?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.config_dir.join("instance.lock"))
            .map_err(|err| i18n::format("bclash.error.instance_lock_open", &[&err.kind()]))?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(std::fs::TryLockError::WouldBlock)
                    if self.wait_for_previous && tokio::time::Instant::now() < deadline =>
                {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(i18n::get("bclash.error.instance_in_use").into());
                }
                Err(std::fs::TryLockError::Error(error)) => {
                    return Err(i18n::format("bclash.error.instance_lock", &[&error.kind()]));
                }
            }
        }
    }

    pub fn binary(&self) -> PathBuf {
        self.config_dir
            .join("bin")
            .join(format!("mihomo{}", std::env::consts::EXE_SUFFIX))
    }
}
