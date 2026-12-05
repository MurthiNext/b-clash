mod install;
mod process;

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use eframe::egui;
use tokio::{
    runtime::{Handle, Runtime},
    sync::mpsc,
    task::JoinHandle,
};

use crate::{
    client::{Api, Selection, Source},
    config::{Config, LocalController},
    model::{CoreStatus, Dashboard, RoutingMode},
    traffic::TrafficRecorder,
};

use process::Process;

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

    async fn lock(&self) -> Result<File, String> {
        let mut directory = fs::DirBuilder::new();
        directory.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            directory.mode(0o700);
        }
        directory
            .create(&self.work)
            .map_err(|err| format!("无法创建 B Clash 的数据目录（{}）", err.kind()))?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.config_dir.join("instance.lock"))
            .map_err(|err| format!("无法打开实例锁（{}）", err.kind()))?;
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
                    return Err("此数据目录已被另一个 B Clash 窗口使用".into());
                }
                Err(std::fs::TryLockError::Error(error)) => {
                    return Err(format!("无法锁定实例目录（{}）", error.kind()));
                }
            }
        }
    }

    fn binary(&self) -> PathBuf {
        self.config_dir
            .join("bin")
            .join(format!("mihomo{}", std::env::consts::EXE_SUFFIX))
    }
}

#[derive(Clone, Copy)]
pub enum Action {
    Start,
    Stop,
}

pub struct Managed {
    pub paths: Arc<Paths>,
    pub dashboard: Arc<Mutex<Dashboard>>,
    pub select: mpsc::Sender<Selection>,
    pub mode: mpsc::Sender<RoutingMode>,
    control: Option<mpsc::Sender<Action>>,
    supervisor: Option<JoinHandle<()>>,
    runtime: Runtime,
}

impl Managed {
    pub fn new(ctx: egui::Context, paths: Paths) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let dashboard = Arc::new(Mutex::new(Dashboard::default()));
        let source = Source {
            dashboard: dashboard.clone(),
            ctx,
        };
        let paths = Arc::new(paths);
        let (control, actions) = mpsc::channel(1);
        let (select, selections) = mpsc::channel(1);
        let (mode, modes) = mpsc::channel(1);
        let supervisor =
            runtime.spawn(supervise(paths.clone(), source, actions, selections, modes));
        Ok(Self {
            paths,
            dashboard,
            select,
            mode,
            control: Some(control),
            supervisor: Some(supervisor),
            runtime,
        })
    }

    pub fn request(&self, action: Action) -> bool {
        self.control
            .as_ref()
            .is_some_and(|channel| channel.try_send(action).is_ok())
    }

    pub fn runtime_handle(&self) -> &Handle {
        self.runtime.handle()
    }
}

impl Drop for Managed {
    fn drop(&mut self) {
        self.control.take();
        if let Some(supervisor) = self.supervisor.take() {
            let _ = self.runtime.block_on(supervisor);
        }
    }
}

async fn supervise(
    paths: Arc<Paths>,
    source: Source,
    mut actions: mpsc::Receiver<Action>,
    mut selections: mpsc::Receiver<Selection>,
    mut modes: mpsc::Receiver<RoutingMode>,
) {
    let mut next = Some(Action::Start);
    let mut lock = None;
    let mut traffic = TrafficRecorder::new(paths.config_dir.join("traffic.json"));
    while let Some(action) = next {
        if actions.is_closed() {
            break;
        }
        if matches!(action, Action::Stop) {
            reset(&source, CoreStatus::Stopped);
            next = actions.recv().await;
            continue;
        }
        reset(&source, CoreStatus::Preparing);
        let started = tokio::select! {
            biased;
            command = actions.recv() => {
                next = command;
                continue;
            }
            result = start(&paths, &source, &mut lock, &mut traffic) => result,
        };
        let (mut process, api) = match started {
            Ok(instance) => instance,
            Err(error) => {
                reset(&source, CoreStatus::Failed(error));
                next = actions.recv().await;
                continue;
            }
        };
        while selections.try_recv().is_ok() {}
        while modes.try_recv().is_ok() {}

        let command = tokio::select! {
            result = process.wait() => {
                let error = match result {
                    Ok(status) => format!("mihomo 已退出（{status}），请检查配置后重试"),
                    Err(error) => format!("无法获取 mihomo 进程状态（{}）", error.kind()),
                };
                drop(process);
                traffic.finish_session(&source);
                reset(&source, CoreStatus::Failed(error));
                next = actions.recv().await;
                continue;
            }
            command = actions.recv() => command,
            () = api.observe(&source, &mut selections, &mut modes, &mut traffic) => None,
        };
        reset(&source, CoreStatus::Stopping);
        traffic.finish_session(&source);
        match process.stop().await {
            Ok(()) => next = command,
            Err(error) => {
                drop(process);
                reset(
                    &source,
                    CoreStatus::Failed(format!("无法确认内核已停止（{}）", error.kind())),
                );
                next = if command.is_some() {
                    actions.recv().await
                } else {
                    None
                };
            }
        }
    }
    traffic.finish_session(&source);
}

async fn start(
    paths: &Paths,
    source: &Source,
    lock: &mut Option<File>,
    traffic: &mut TrafficRecorder,
) -> Result<(Process, Api), String> {
    if lock.is_none() {
        let acquired = paths.lock().await;
        traffic.load(source, acquired.is_ok());
        *lock = Some(acquired?);
        source.update(|data| data.owns_instance = true);
    }
    init_config(&paths.config)
        .map_err(|err| format!("无法初始化 config.yaml（{}）", err.kind()))?;
    let mut config = Config::read(&paths.config)?;
    #[cfg(windows)]
    let store_fake_ip = config.stores_fake_ip();
    let proxy_groups = config.proxy_groups.take().unwrap_or_default();
    let binary = paths.binary();
    install::kernel(&binary, source).await?;
    let mut controller = config.controller()?;
    controller.check_listeners()?;
    let local = controller.local.take();
    let api = Api::new(controller)?;
    source.update(|data| {
        data.core = CoreStatus::Starting;
        data.proxy_groups = proxy_groups;
    });
    let process = Process::spawn(
        &binary,
        &paths.work,
        &paths.config,
        local.as_ref(),
        #[cfg(windows)]
        store_fake_ip,
    )
    .await
    .map_err(|err| format!("无法启动 mihomo（{}）", err.kind()))?;
    Ok((process, api))
}

fn reset(source: &Source, core: CoreStatus) {
    source.update(|data| {
        *data = Dashboard {
            revision: data.revision.wrapping_add(1),
            owns_instance: data.owns_instance,
            traffic_history: std::mem::take(&mut data.traffic_history),
            core,
            ..Dashboard::default()
        };
    });
}

fn init_config(path: &Path) -> io::Result<()> {
    if path.try_exists()? {
        return Ok(());
    }
    let local = LocalController::new(None)?;
    let contents = include_str!("../../assets/config.yaml")
        .replace("{{controller}}", &local.address)
        .replace("{{secret}}", &local.secret);
    let mut config =
        tempfile::NamedTempFile::new_in(path.parent().expect("Config has a parent directory"))?;
    config.write_all(contents.as_bytes())?;
    config.as_file().sync_all()?;
    match config.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err.error),
    }
}
