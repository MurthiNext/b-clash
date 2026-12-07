pub(crate) mod geo;
mod install;
mod net;
mod process;

use std::{
    fs::{self, File},
    future::Future,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

use eframe::egui;
use tokio::{
    runtime::{Handle, Runtime},
    sync::mpsc,
    task::JoinHandle,
};

use crate::{
    client::{Api, Selection, Source, TestRequest},
    config::{Config, LocalController},
    i18n,
    model::{CoreStatus, Dashboard, RoutingMode, ToastKind},
    settings::GithubProxy,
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

#[derive(Clone, Copy)]
#[cfg_attr(windows, derive(serde::Serialize, serde::Deserialize))]
pub enum Action {
    Start,
    Stop,
    Download,
}

pub struct Managed {
    pub paths: Arc<Paths>,
    pub dashboard: Arc<Mutex<Dashboard>>,
    pub select: mpsc::Sender<Selection>,
    pub mode: mpsc::Sender<RoutingMode>,
    pub test: mpsc::Sender<TestRequest>,
    control: Option<mpsc::Sender<Action>>,
    supervisor: Option<JoinHandle<()>>,
    proxy: Arc<AtomicU8>,
    pub(crate) source: Source,
    runtime: Runtime,
}

pub(crate) struct Commands {
    pub actions: mpsc::Receiver<Action>,
    pub selections: mpsc::Receiver<Selection>,
    pub modes: mpsc::Receiver<RoutingMode>,
    pub tests: mpsc::Receiver<TestRequest>,
}

impl Managed {
    pub fn new(paths: Paths, proxy: GithubProxy) -> io::Result<Self> {
        let (mut managed, commands) = Self::channels(paths, proxy)?;
        let supervisor = managed.runtime.spawn(supervise(
            managed.paths.clone(),
            managed.source.clone(),
            commands.actions,
            commands.selections,
            commands.modes,
            commands.tests,
            managed.proxy.clone(),
        ));
        managed.supervisor = Some(supervisor);
        Ok(managed)
    }

    pub(crate) fn channels(paths: Paths, proxy: GithubProxy) -> io::Result<(Self, Commands)> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let dashboard = Arc::new(Mutex::new(Dashboard::default()));
        let source = Source {
            dashboard: dashboard.clone(),
            repaint: Arc::new(Mutex::new(Weak::new())),
            #[cfg(windows)]
            updates: Arc::default(),
        };
        let paths = Arc::new(paths);
        let (control, actions) = mpsc::channel(1);
        let (select, selections) = mpsc::channel(1);
        let (mode, modes) = mpsc::channel(1);
        let (test, tests) = mpsc::channel(1);
        let proxy = Arc::new(AtomicU8::new(proxy.code()));
        Ok((
            Self {
                paths,
                dashboard,
                select,
                mode,
                test,
                control: Some(control),
                supervisor: None,
                proxy,
                source,
                runtime,
            },
            Commands {
                actions,
                selections,
                modes,
                tests,
            },
        ))
    }

    pub fn attach_window(&self, ctx: &egui::Context) -> Arc<egui::Context> {
        let ctx = Arc::new(ctx.clone());
        *self.source.repaint.lock().expect("Repaint lock poisoned") = Arc::downgrade(&ctx);
        ctx
    }

    pub fn request(&self, action: Action) -> bool {
        self.control
            .as_ref()
            .is_some_and(|channel| channel.try_send(action).is_ok())
    }

    pub fn set_github_proxy(&self, proxy: GithubProxy) {
        self.proxy.store(proxy.code(), Ordering::Relaxed);
    }

    #[cfg(windows)]
    pub fn github_proxy(&self) -> GithubProxy {
        GithubProxy::from_code(self.proxy.load(Ordering::Relaxed))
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
    mut tests: mpsc::Receiver<TestRequest>,
    proxy: Arc<AtomicU8>,
) {
    let mut next = Some(Action::Start);
    let mut lock = None;
    let mut traffic = TrafficRecorder::new(paths.config_dir.join("traffic.json"));
    while let Some(action) = next {
        if actions.is_closed() {
            break;
        }
        match action {
            Action::Stop => {
                reset(&source, CoreStatus::Stopped);
                next = actions.recv().await;
                continue;
            }
            Action::Download => {
                let github_proxy = GithubProxy::from_code(proxy.load(Ordering::Relaxed));
                next = download_kernel(&paths, &source, &mut actions, github_proxy).await;
                continue;
            }
            Action::Start => {}
        }
        reset(&source, CoreStatus::Preparing);
        let github_proxy = GithubProxy::from_code(proxy.load(Ordering::Relaxed));
        let started = tokio::select! {
            biased;
            command = actions.recv() => {
                next = command;
                continue;
            }
            result = start(&paths, &source, &mut lock, &mut traffic, github_proxy) => result,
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
        while tests.try_recv().is_ok() {}

        let command = tokio::select! {
            result = process.wait() => {
                let error = match result {
                    Ok(status) => i18n::format("bclash.error.mihomo_exited", &[&status]),
                    Err(error) => {
                        i18n::format("bclash.error.process_status", &[&error.kind()])
                    }
                };
                drop(process);
                traffic.finish_session(&source);
                reset(&source, CoreStatus::Failed(error));
                next = actions.recv().await;
                continue;
            }
            command = actions.recv() => command,
            () = api.observe(&source, &paths.work, &mut selections, &mut modes, &mut tests, &mut traffic) => None,
        };
        reset(&source, CoreStatus::Stopping);
        traffic.finish_session(&source);
        match process.stop().await {
            Ok(()) => next = command,
            Err(error) => {
                drop(process);
                reset(
                    &source,
                    CoreStatus::Failed(i18n::format("bclash.error.stop_confirm", &[&error.kind()])),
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

async fn download_kernel(
    paths: &Paths,
    source: &Source,
    actions: &mut mpsc::Receiver<Action>,
    proxy: GithubProxy,
) -> Option<Action> {
    reset(source, CoreStatus::Preparing);
    let binary = paths.binary();
    match phase(install::download(&binary, source, proxy), actions).await {
        Phase::Cancelled => {
            reset(source, CoreStatus::Stopped);
            return actions.recv().await;
        }
        Phase::Failed(error) => {
            reset(
                source,
                CoreStatus::Failed(i18n::format("bclash.error.kernel_download", &[&error])),
            );
            return actions.recv().await;
        }
        Phase::Done(()) => {}
    }

    let config = init_config(&paths.config)
        .map_err(|error| i18n::format("bclash.error.config_init", &[&error.kind()]))
        .and_then(|()| Config::read(&paths.config));
    let extras = match config {
        Ok(config) => {
            match phase(geo::complete(&paths.work, &config, source, proxy), actions).await {
                Phase::Done(extras) => extras,
                Phase::Cancelled => {
                    reset(source, CoreStatus::Stopped);
                    source.notify(
                        ToastKind::Info,
                        i18n::get("bclash.core.toast.extras_cancelled"),
                    );
                    return actions.recv().await;
                }
                Phase::Failed(error) => {
                    reset(source, CoreStatus::Stopped);
                    source.notify(
                        ToastKind::Error,
                        i18n::format("bclash.core.toast.extras_failed", &[&error]),
                    );
                    return actions.recv().await;
                }
            }
        }
        Err(error) => {
            reset(source, CoreStatus::Stopped);
            source.notify(
                ToastKind::Error,
                i18n::format("bclash.core.toast.extras_failed", &[&error]),
            );
            return actions.recv().await;
        }
    };

    reset(source, CoreStatus::Stopped);
    if extras.is_empty() {
        source.notify(
            ToastKind::Success,
            i18n::get("bclash.core.toast.downloaded"),
        );
    } else {
        source.notify(
            ToastKind::Success,
            i18n::format(
                "bclash.core.toast.downloaded_extras",
                &[&extras.join(i18n::get("bclash.common.list_separator"))],
            ),
        );
    }
    actions.recv().await
}

enum Phase<T> {
    Done(T),
    Cancelled,
    Failed(String),
}

async fn phase<T>(
    future: impl Future<Output = Result<T, String>>,
    actions: &mut mpsc::Receiver<Action>,
) -> Phase<T> {
    tokio::pin!(future);
    loop {
        tokio::select! {
            biased;
            command = actions.recv() => match command {
                Some(Action::Stop) | None => return Phase::Cancelled,
                Some(Action::Start | Action::Download) => {}
            },
            result = &mut future => return match result {
                Ok(value) => Phase::Done(value),
                Err(error) => Phase::Failed(error),
            },
        }
    }
}

async fn start(
    paths: &Paths,
    source: &Source,
    lock: &mut Option<File>,
    traffic: &mut TrafficRecorder,
    proxy: GithubProxy,
) -> Result<(Process, Api), String> {
    if lock.is_none() {
        let acquired = paths.lock().await;
        traffic.load(source, acquired.is_ok());
        *lock = Some(acquired?);
        source.update(|data| data.owns_instance = true);
    }
    init_config(&paths.config)
        .map_err(|err| i18n::format("bclash.error.config_init", &[&err.kind()]))?;
    let mut config = Config::read(&paths.config)?;
    #[cfg(windows)]
    let store_fake_ip = config.stores_fake_ip();
    let proxy_groups = config.proxy_groups.take().unwrap_or_default();
    let proxy_update_intervals = std::mem::take(&mut config.proxy_providers);
    let rule_update_intervals = std::mem::take(&mut config.rule_providers);
    let binary = paths.binary();
    verify_kernel(&binary)?;
    match geo::complete(&paths.work, &config, source, proxy).await {
        Ok(labels) if !labels.is_empty() => {
            source.notify(
                ToastKind::Success,
                i18n::format(
                    "bclash.core.toast.extras_completed",
                    &[&labels.join(i18n::get("bclash.common.list_separator"))],
                ),
            );
        }
        Ok(_) => {}
        Err(error) => {
            source.notify(
                ToastKind::Error,
                i18n::format("bclash.core.toast.extras_failed_start", &[&error]),
            );
        }
    }
    let mut controller = config.controller()?;
    controller.check_listeners()?;
    let local = controller.local.take();
    let api = Api::new(controller)?;
    source.update(|data| {
        data.core = CoreStatus::Starting;
        data.proxy_groups = proxy_groups;
        data.proxy_update_intervals = proxy_update_intervals;
        data.rule_update_intervals = rule_update_intervals;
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
    .map_err(|err| i18n::format("bclash.error.mihomo_spawn", &[&err.kind()]))?;
    Ok((process, api))
}

fn verify_kernel(binary: &Path) -> Result<(), String> {
    match binary.metadata() {
        Ok(info) if info.is_file() && info.len() > 0 => Ok(()),
        Ok(info) if info.is_file() => Err(i18n::get("bclash.error.kernel_empty").to_owned()),
        Ok(_) => Err(i18n::get("bclash.error.kernel_path_occupied").to_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(i18n::get("bclash.error.kernel_missing").to_owned())
        }
        Err(error) => Err(i18n::format("bclash.error.kernel_read", &[&error.kind()])),
    }
}

fn reset(source: &Source, core: CoreStatus) {
    source.update(|data| {
        let revision = data.revision.wrapping_add(1);
        let owns_instance = data.owns_instance;
        let traffic_history = std::mem::take(&mut data.traffic_history);
        let toasts = std::mem::take(&mut data.toasts);
        *data = Dashboard {
            revision,
            owns_instance,
            traffic_history,
            toasts,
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
