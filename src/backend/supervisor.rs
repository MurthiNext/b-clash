use std::{
    fs::File,
    future::Future,
    io::{self, Write},
    path::Path,
    process::ExitStatus,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use tokio::{sync::mpsc, task::JoinHandle};

use super::{
    Command, Context, Paths,
    api::Api,
    config::{Config, LocalController},
    geo,
    install::{self, StagedKernel},
    ippuretest,
    process::Process,
    system_proxy::SystemProxyManager,
    traffic::TrafficRecorder,
};
use crate::{
    domain::{
        BackendState, CoreStatus, KernelDownload, KernelRelease, NoticeKind, SystemProxyState,
    },
    t,
};

struct DownloadJob {
    id: u64,
    handle: JoinHandle<()>,
    installing: bool,
}

#[derive(Clone)]
pub(super) struct KernelDownloader {
    paths: Arc<Paths>,
    context: Context,
    ready: mpsc::Sender<(u64, StagedKernel)>,
    next_id: Arc<AtomicU64>,
    slot: Arc<Mutex<Option<DownloadJob>>>,
}

impl KernelDownloader {
    fn new(paths: Arc<Paths>, context: Context, ready: mpsc::Sender<(u64, StagedKernel)>) -> Self {
        Self {
            paths,
            context,
            ready,
            next_id: Arc::new(AtomicU64::new(1)),
            slot: Arc::new(Mutex::new(None)),
        }
    }

    pub(super) fn start(&self, release: KernelRelease) {
        let mut slot = self.slot.lock().expect("Download slot lock poisoned");
        if slot.is_some() {
            return;
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.context.update(|state| {
            state.kernel_download = Some(KernelDownload {
                version: release.version.clone(),
                received: 0,
                total: release.asset_size,
            });
        });

        let binary = self.paths.binary();
        let context = self.context.clone();
        let ready = self.ready.clone();
        let slot_ref = Arc::clone(&self.slot);
        let handle = tokio::spawn(async move {
            match install::stage_release(&binary, &release, &context).await {
                Ok(staged) => {
                    let _ = ready.send((id, staged)).await;
                }
                Err(error) => {
                    let mut guard = slot_ref.lock().expect("Download slot lock poisoned");
                    if guard.as_ref().is_some_and(|job| job.id == id) {
                        *guard = None;
                        drop(guard);
                        context.update(|state| state.kernel_download = None);
                        context
                            .notify(NoticeKind::Error, t!("bclash.error.kernel_download", error));
                    }
                }
            }
        });
        *slot = Some(DownloadJob {
            id,
            handle,
            installing: false,
        });
    }

    pub(super) fn cancel(&self) {
        let aborted = {
            let mut slot = self.slot.lock().expect("Download slot lock poisoned");
            if slot.as_ref().is_some_and(|job| job.installing) {
                return;
            }
            slot.take()
        };
        if let Some(job) = aborted {
            job.handle.abort();
            self.context.update(|state| state.kernel_download = None);
        }
    }

    fn begin_install(&self, id: u64) -> bool {
        let mut slot = self.slot.lock().expect("Download slot lock poisoned");
        let Some(job) = slot.as_mut().filter(|job| job.id == id) else {
            return false;
        };
        job.installing = true;
        true
    }

    fn finish_install(&self) {
        let mut slot = self.slot.lock().expect("Download slot lock poisoned");
        *slot = None;
        drop(slot);
        self.context.update(|state| state.kernel_download = None);
    }

    fn shutdown(&self) {
        let job = self
            .slot
            .lock()
            .expect("Download slot lock poisoned")
            .take();
        if let Some(job) = job {
            job.handle.abort();
        }
    }
}

enum Action {
    Start,
    Stop,
    Install(StagedKernel),
}

pub(crate) async fn run(
    paths: Arc<Paths>,
    context: Context,
    mut commands: mpsc::Receiver<Command>,
) {
    let mut next = Some(Action::Start);
    let mut restart_after_install = false;
    let mut lock = None;
    let traffic = Arc::new(Mutex::new(TrafficRecorder::new(
        paths.config_dir.join("traffic.json"),
    )));
    let system_proxy = Arc::new(Mutex::new(SystemProxyManager::new(
        paths.config_dir.join("system-proxy.json"),
    )));
    let (staged_tx, mut staged_rx) = mpsc::channel(1);
    let downloader = KernelDownloader::new(paths.clone(), context.clone(), staged_tx);

    while let Some(action) = next {
        match action {
            Action::Stop => {
                restart_after_install = false;
                restore_system_proxy(&system_proxy, &context);
                reset(&context, CoreStatus::Stopped);
                next = next_action(&mut commands, &mut staged_rx, &downloader, &context).await;
                continue;
            }
            Action::Install(staged) => {
                let restart = std::mem::take(&mut restart_after_install);
                restore_system_proxy(&system_proxy, &context);
                next = install_staged(
                    &paths,
                    &context,
                    &mut commands,
                    &mut staged_rx,
                    &downloader,
                    staged,
                    restart,
                )
                .await;
                continue;
            }
            Action::Start => {
                restart_after_install = false;
            }
        }

        reset(&context, CoreStatus::Preparing);
        let started = start_or_action(
            &paths,
            &context,
            &mut commands,
            &mut staged_rx,
            &downloader,
            &mut lock,
            &traffic,
            &system_proxy,
        )
        .await;
        let (mut process, api) = match started {
            StartResult::Ready(process, api) => (*process, *api),
            StartResult::Action(action) => {
                if matches!(action, Action::Install(_)) {
                    restart_after_install = true;
                }
                next = Some(action);
                continue;
            }
            StartResult::Closed => {
                next = None;
                continue;
            }
            StartResult::Failed(error) => {
                restore_system_proxy(&system_proxy, &context);
                reset(&context, CoreStatus::Failed(error));
                next = next_action(&mut commands, &mut staged_rx, &downloader, &context).await;
                continue;
            }
        };

        enum RunEvent {
            Exited(io::Result<ExitStatus>),
            Action(Option<Action>),
        }

        let event = tokio::select! {
            result = process.wait() => RunEvent::Exited(result),
            command = api.observe(
                &context,
                &paths,
                &mut commands,
                &downloader,
                &traffic,
                &system_proxy,
            ) => RunEvent::Action(command.map(control_action)),
            Some(staged) = next_staged(&mut staged_rx, &downloader) => {
                RunEvent::Action(Some(Action::Install(staged)))
            }
        };

        let action = match event {
            RunEvent::Exited(result) => {
                let error = match result {
                    Ok(status) => t!("bclash.error.mihomo_exited", status),
                    Err(error) => t!("bclash.error.kernel_process", error.kind()),
                };
                drop(process);
                restore_system_proxy(&system_proxy, &context);
                finish_traffic(&traffic, &context);
                reset(&context, CoreStatus::Failed(error));
                next = next_action(&mut commands, &mut staged_rx, &downloader, &context).await;
                continue;
            }
            RunEvent::Action(action) => action,
        };

        if matches!(action, Some(Action::Install(_))) {
            restart_after_install = true;
        }
        restore_system_proxy(&system_proxy, &context);
        reset(&context, CoreStatus::Stopping);
        finish_traffic(&traffic, &context);
        match process.stop().await {
            Ok(()) => next = action,
            Err(error) => {
                drop(process);
                if matches!(action, Some(Action::Install(_))) {
                    downloader.finish_install();
                }
                reset(
                    &context,
                    CoreStatus::Failed(t!("bclash.error.kernel_process", error.kind())),
                );
                next = match action {
                    Some(_) => {
                        next_action(&mut commands, &mut staged_rx, &downloader, &context).await
                    }
                    None => None,
                };
            }
        }
    }

    downloader.shutdown();
    restore_system_proxy(&system_proxy, &context);
    finish_traffic(&traffic, &context);
}

fn control_action(command: Command) -> Action {
    match command {
        Command::Start => Action::Start,
        Command::Stop => Action::Stop,
        _ => unreachable!("Only Start and Stop are lifecycle control commands"),
    }
}

async fn next_staged(
    staged_rx: &mut mpsc::Receiver<(u64, StagedKernel)>,
    downloader: &KernelDownloader,
) -> Option<StagedKernel> {
    while let Some((id, staged)) = staged_rx.recv().await {
        if downloader.begin_install(id) {
            return Some(staged);
        }
    }
    None
}

enum StartResult {
    Ready(Box<Process>, Box<Api>),
    Action(Action),
    Closed,
    Failed(String),
}

#[expect(clippy::too_many_arguments)]
async fn start_or_action(
    paths: &Paths,
    context: &Context,
    commands: &mut mpsc::Receiver<Command>,
    staged_rx: &mut mpsc::Receiver<(u64, StagedKernel)>,
    downloader: &KernelDownloader,
    lock: &mut Option<File>,
    traffic: &Arc<Mutex<TrafficRecorder>>,
    system_proxy: &Arc<Mutex<SystemProxyManager>>,
) -> StartResult {
    let future = start(paths, context, lock, traffic, system_proxy);
    tokio::pin!(future);
    loop {
        tokio::select! {
            biased;
            command = commands.recv() => {
                let Some(command) = command else {
                    return StartResult::Closed;
                };
                match command {
                    control @ (Command::Start | Command::Stop) => {
                        return StartResult::Action(control_action(control));
                    }
                    other => apply_command(context, downloader, other),
                }
            }
            Some(staged) = next_staged(staged_rx, downloader) => {
                return StartResult::Action(Action::Install(staged));
            }
            result = &mut future => return match result {
                Ok((process, api)) => StartResult::Ready(Box::new(process), Box::new(api)),
                Err(error) => StartResult::Failed(error),
            },
        }
    }
}

async fn next_action(
    commands: &mut mpsc::Receiver<Command>,
    staged_rx: &mut mpsc::Receiver<(u64, StagedKernel)>,
    downloader: &KernelDownloader,
    context: &Context,
) -> Option<Action> {
    loop {
        tokio::select! {
            biased;
            command = commands.recv() => {
                let command = command?;
                match command {
                    control @ (Command::Start | Command::Stop) => {
                        return Some(control_action(control));
                    }
                    other => apply_command(context, downloader, other),
                }
            }
            Some(staged) = next_staged(staged_rx, downloader) => {
                return Some(Action::Install(staged));
            }
        }
    }
}

fn apply_command(context: &Context, downloader: &KernelDownloader, command: Command) {
    match command {
        Command::ClearLogs => context.clear_logs(),
        Command::SetGithubProxy(proxy) => context.set_github_proxy(proxy),
        Command::SetHealthCheckOnStart(enabled) => context.set_healthcheck_on_start(enabled),
        Command::FetchReleases(request) => install::spawn_fetch_releases(context, request),
        Command::SwitchKernel(release) => downloader.start(release),
        Command::CancelDownload => downloader.cancel(),
        Command::Start
        | Command::Stop
        | Command::Select(_)
        | Command::SwitchMode(_)
        | Command::HealthCheck(_)
        | Command::IpPureTest { .. }
        | Command::SetSystemProxy(_)
        | Command::SetTun(_) => {}
    }
}

fn finish_traffic(traffic: &Arc<Mutex<TrafficRecorder>>, context: &Context) {
    traffic
        .lock()
        .expect("Traffic recorder lock poisoned")
        .finish_session(context);
}

fn restore_system_proxy(system_proxy: &Arc<Mutex<SystemProxyManager>>, context: &Context) {
    let mut manager = system_proxy.lock().expect("System proxy lock poisoned");
    if !manager.has_pending_restore() {
        context.update(|state| {
            state.system_proxy.active = false;
            state.system_proxy.changing = false;
            state.system_proxy.address = None;
        });
        return;
    }
    let result = manager.disable();
    context.update(|state| {
        state.system_proxy.changing = false;
        match result {
            Ok(()) => {
                state.system_proxy.active = false;
                state.system_proxy.address = None;
            }
            Err(error) => {
                state.system_proxy.error = Some(error);
            }
        }
    });
}

async fn install_staged(
    paths: &Paths,
    context: &Context,
    commands: &mut mpsc::Receiver<Command>,
    staged_rx: &mut mpsc::Receiver<(u64, StagedKernel)>,
    downloader: &KernelDownloader,
    staged: StagedKernel,
    restart: bool,
) -> Option<Action> {
    let result = staged.install(&paths.binary()).await;
    downloader.finish_install();
    let version = match result {
        Ok(version) => {
            context.update(|state| state.installed_version = Some(version.clone()));
            version
        }
        Err(error) => {
            let message = t!("bclash.error.kernel_download", error);
            context.notify(NoticeKind::Error, message.clone());
            reset(context, CoreStatus::Failed(message));
            return next_action(commands, staged_rx, downloader, context).await;
        }
    };

    context.notify(
        NoticeKind::Success,
        t!("bclash.core.toast.switched", version),
    );
    if restart {
        return Some(Action::Start);
    }

    let Some(extras) = complete_extras(paths, context, commands, downloader).await else {
        reset(context, CoreStatus::Stopped);
        return next_action(commands, staged_rx, downloader, context).await;
    };
    if !extras.is_empty() {
        context.notify(
            NoticeKind::Success,
            t!(
                "bclash.core.toast.extras_completed",
                extras.join(t!("bclash.common.list_separator"))
            ),
        );
    }
    reset(context, CoreStatus::Stopped);
    next_action(commands, staged_rx, downloader, context).await
}

async fn complete_extras(
    paths: &Paths,
    context: &Context,
    commands: &mut mpsc::Receiver<Command>,
    downloader: &KernelDownloader,
) -> Option<Vec<&'static str>> {
    let config = init_config(&paths.config)
        .map_err(|error| t!("bclash.error.write", "config.yaml", error.kind()))
        .and_then(|()| Config::read(&paths.config));
    match config {
        Ok(config) => match phase(
            geo::complete(&paths.work, &config, context),
            commands,
            downloader,
            context,
        )
        .await
        {
            Phase::Done(extras) => Some(extras),
            Phase::Cancelled => {
                context.notify(NoticeKind::Info, t!("bclash.core.toast.extras_cancelled"));
                None
            }
            Phase::Failed(error) => {
                context.notify(
                    NoticeKind::Error,
                    t!("bclash.core.toast.extras_failed", error),
                );
                Some(Vec::new())
            }
        },
        Err(error) => {
            context.notify(
                NoticeKind::Error,
                t!("bclash.core.toast.extras_failed", error),
            );
            Some(Vec::new())
        }
    }
}

enum Phase<T> {
    Done(T),
    Cancelled,
    Failed(String),
}

async fn phase<T>(
    future: impl Future<Output = Result<T, String>>,
    commands: &mut mpsc::Receiver<Command>,
    downloader: &KernelDownloader,
    context: &Context,
) -> Phase<T> {
    tokio::pin!(future);
    loop {
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                Some(Command::Stop) | None => return Phase::Cancelled,
                Some(Command::Start) => {}
                Some(other) => apply_command(context, downloader, other),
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
    context: &Context,
    lock: &mut Option<File>,
    traffic: &Arc<Mutex<TrafficRecorder>>,
    system_proxy: &Arc<Mutex<SystemProxyManager>>,
) -> Result<(Process, Api), String> {
    if lock.is_none() {
        let acquired = paths.lock().await;
        traffic
            .lock()
            .expect("Traffic recorder lock poisoned")
            .load(context, acquired.is_ok());
        *lock = Some(acquired?);
        context.update(|state| state.owns_instance = true);
        let desired = context.state().system_proxy.desired;
        system_proxy
            .lock()
            .expect("System proxy lock poisoned")
            .recover(desired);
        ippuretest::load(paths, context);
    }
    init_config(&paths.config)
        .map_err(|err| t!("bclash.error.write", "config.yaml", err.kind()))?;
    let (mut config, config_source) = Config::read_with_source(&paths.config)?;
    #[cfg(windows)]
    let store_fake_ip = config.stores_fake_ip();
    let healthchecks = config.healthcheck_config();
    let proxy_target = config.system_proxy_target();
    let has_tun_settings = config.has_tun_settings();
    let proxy_groups = config.proxy_groups.take().unwrap_or_default();
    let proxy_update_intervals = config.proxy_update_intervals();
    let rule_update_intervals = std::mem::take(&mut config.rule_providers);
    let binary = paths.binary();
    if context.state().installed_version.is_none()
        && let Some(version) = install::probe_installed_version(&binary).await
    {
        context.update(|state| state.installed_version = Some(version));
    }
    verify_kernel(&binary)?;
    match geo::complete(&paths.work, &config, context).await {
        Ok(labels) if !labels.is_empty() => {
            context.notify(
                NoticeKind::Success,
                t!(
                    "bclash.core.toast.extras_completed",
                    labels.join(t!("bclash.common.list_separator"))
                ),
            );
        }
        Ok(_) => {}
        Err(error) => {
            context.notify(
                NoticeKind::Error,
                t!("bclash.core.toast.extras_failed", error),
            );
        }
    }
    let mut controller = config.controller()?;
    controller.check_listeners()?;
    let local = controller.local.take();
    let api = Api::new(
        controller,
        config_source,
        healthchecks,
        proxy_target,
        has_tun_settings,
    )?;
    context.update(|state| {
        state.core = CoreStatus::Starting;
        state.proxy_groups = proxy_groups;
        state.proxy_update_intervals = proxy_update_intervals;
        state.rule_update_intervals = rule_update_intervals;
    });
    let process = Process::spawn(
        &binary,
        &paths.work,
        &paths.config,
        local.as_ref(),
        None,
        #[cfg(windows)]
        store_fake_ip,
    )
    .await
    .map_err(|err| t!("bclash.error.mihomo_spawn", err.kind()))?;
    Ok((process, api))
}

fn verify_kernel(binary: &Path) -> Result<(), String> {
    match binary.metadata() {
        Ok(info) if info.is_file() && info.len() > 0 => Ok(()),
        Ok(info) if info.is_file() => Err(t!("bclash.error.kernel_missing").to_owned()),
        Ok(_) => Err(t!("bclash.error.kernel_path_occupied").to_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(t!("bclash.error.kernel_missing").to_owned())
        }
        Err(error) => Err(t!("bclash.error.read", "mihomo", error.kind())),
    }
}

fn reset(context: &Context, core: CoreStatus) {
    context.update(|state| {
        let sequence = state.sequence;
        let session = state.session.wrapping_add(1);
        let owns_instance = state.owns_instance;
        let traffic_history = std::mem::take(&mut state.traffic_history);
        let ip_purity = std::mem::take(&mut state.ip_purity);
        let releases = std::mem::take(&mut state.releases);
        let installed_version = state.installed_version.take();
        let kernel_download = state.kernel_download.take();
        let system_proxy = SystemProxyState {
            desired: state.system_proxy.desired,
            active: state.system_proxy.active,
            changing: false,
            address: state.system_proxy.address.clone(),
            error: (!matches!(core, CoreStatus::Preparing))
                .then(|| state.system_proxy.error.clone())
                .flatten(),
        };
        *state = BackendState {
            sequence,
            session,
            owns_instance,
            traffic_history,
            ip_purity,
            releases,
            installed_version,
            kernel_download,
            system_proxy,
            core,
            ..BackendState::default()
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
