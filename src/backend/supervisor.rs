use std::{
    fs::File,
    future::Future,
    io::{self, Write},
    path::Path,
    sync::{Arc, Mutex},
};

use tokio::sync::mpsc;

use super::{
    Command, Context, Paths,
    api::Api,
    config::{Config, LocalController},
    geo, install, ippuretest,
    process::Process,
    traffic::TrafficRecorder,
};
use crate::{
    domain::{BackendState, CoreStatus, NoticeKind},
    i18n,
};

pub(crate) async fn run(
    paths: Arc<Paths>,
    context: Context,
    mut commands: mpsc::Receiver<Command>,
) {
    let mut next = Some(Command::Start);
    let mut lock = None;
    let traffic = Arc::new(Mutex::new(TrafficRecorder::new(
        paths.config_dir.join("traffic.json"),
    )));
    while let Some(command) = next {
        match command {
            Command::Stop => {
                reset(&context, CoreStatus::Stopped);
                next = next_control(&mut commands, &context).await;
                continue;
            }
            Command::Download => {
                next = download_kernel(&paths, &context, &mut commands).await;
                continue;
            }
            Command::Start => {}
            other => {
                apply_command(&context, other);
                next = next_control(&mut commands, &context).await;
                continue;
            }
        }
        reset(&context, CoreStatus::Preparing);
        let started = start_or_command(&paths, &context, &mut commands, &mut lock, &traffic).await;
        let (mut process, api) = match started {
            StartResult::Ready(process, api) => (*process, *api),
            StartResult::Command(command) => {
                next = Some(command);
                continue;
            }
            StartResult::Closed => {
                next = None;
                continue;
            }
            StartResult::Failed(error) => {
                reset(&context, CoreStatus::Failed(error));
                next = next_control(&mut commands, &context).await;
                continue;
            }
        };

        let command = tokio::select! {
            result = process.wait() => {
                let error = match result {
                    Ok(status) => i18n::format("bclash.error.mihomo_exited", &[&status]),
                    Err(error) => {
                        i18n::format("bclash.error.process_status", &[&error.kind()])
                    }
                };
                drop(process);
                finish_traffic(&traffic, &context);
                reset(&context, CoreStatus::Failed(error));
                next = next_control(&mut commands, &context).await;
                continue;
            }
            command = api.observe(&context, &paths, &mut commands, &traffic) => command,
        };
        reset(&context, CoreStatus::Stopping);
        finish_traffic(&traffic, &context);
        match process.stop().await {
            Ok(()) => next = command,
            Err(error) => {
                drop(process);
                reset(
                    &context,
                    CoreStatus::Failed(i18n::format("bclash.error.stop_confirm", &[&error.kind()])),
                );
                next = match command {
                    Some(_) => next_control(&mut commands, &context).await,
                    None => None,
                };
            }
        }
    }
    finish_traffic(&traffic, &context);
}

enum StartResult {
    Ready(Box<Process>, Box<Api>),
    Command(Command),
    Closed,
    Failed(String),
}

async fn start_or_command(
    paths: &Paths,
    context: &Context,
    commands: &mut mpsc::Receiver<Command>,
    lock: &mut Option<File>,
    traffic: &Arc<Mutex<TrafficRecorder>>,
) -> StartResult {
    let future = start(paths, context, lock, traffic);
    tokio::pin!(future);
    loop {
        tokio::select! {
            biased;
            command = commands.recv() => {
                let Some(command) = command else {
                    return StartResult::Closed;
                };
                match command {
                    control @ (Command::Start | Command::Stop | Command::Download) => {
                        return StartResult::Command(control);
                    }
                    other => apply_command(context, other),
                }
            }
            result = &mut future => return match result {
                Ok((process, api)) => StartResult::Ready(Box::new(process), Box::new(api)),
                Err(error) => StartResult::Failed(error),
            },
        }
    }
}

async fn next_control(
    commands: &mut mpsc::Receiver<Command>,
    context: &Context,
) -> Option<Command> {
    loop {
        let command = commands.recv().await?;
        match command {
            control @ (Command::Start | Command::Stop | Command::Download) => {
                return Some(control);
            }
            other => apply_command(context, other),
        }
    }
}

fn apply_command(context: &Context, command: Command) {
    match command {
        Command::ClearLogs => context.clear_logs(),
        Command::SetGithubProxy(proxy) => context.set_github_proxy(proxy),
        Command::Start
        | Command::Stop
        | Command::Download
        | Command::Select(_)
        | Command::SwitchMode(_)
        | Command::SpeedTest(_)
        | Command::IpPureTest { .. } => {}
    }
}

fn finish_traffic(traffic: &Arc<Mutex<TrafficRecorder>>, context: &Context) {
    traffic
        .lock()
        .expect("Traffic recorder lock poisoned")
        .finish_session(context);
}

async fn download_kernel(
    paths: &Paths,
    context: &Context,
    commands: &mut mpsc::Receiver<Command>,
) -> Option<Command> {
    reset(context, CoreStatus::Preparing);
    let binary = paths.binary();
    match phase(install::download(&binary, context), commands, context).await {
        Phase::Cancelled => {
            reset(context, CoreStatus::Stopped);
            return next_control(commands, context).await;
        }
        Phase::Failed(error) => {
            reset(
                context,
                CoreStatus::Failed(i18n::format("bclash.error.kernel_download", &[&error])),
            );
            return next_control(commands, context).await;
        }
        Phase::Done(()) => {}
    }

    let config = init_config(&paths.config)
        .map_err(|error| i18n::format("bclash.error.config_init", &[&error.kind()]))
        .and_then(|()| Config::read(&paths.config));
    let extras = match config {
        Ok(config) => {
            match phase(
                geo::complete(&paths.work, &config, context),
                commands,
                context,
            )
            .await
            {
                Phase::Done(extras) => extras,
                Phase::Cancelled => {
                    reset(context, CoreStatus::Stopped);
                    context.notify(
                        NoticeKind::Info,
                        i18n::get("bclash.core.toast.extras_cancelled"),
                    );
                    return next_control(commands, context).await;
                }
                Phase::Failed(error) => {
                    reset(context, CoreStatus::Stopped);
                    context.notify(
                        NoticeKind::Error,
                        i18n::format("bclash.core.toast.extras_failed", &[&error]),
                    );
                    return next_control(commands, context).await;
                }
            }
        }
        Err(error) => {
            reset(context, CoreStatus::Stopped);
            context.notify(
                NoticeKind::Error,
                i18n::format("bclash.core.toast.extras_failed", &[&error]),
            );
            return next_control(commands, context).await;
        }
    };

    reset(context, CoreStatus::Stopped);
    if extras.is_empty() {
        context.notify(
            NoticeKind::Success,
            i18n::get("bclash.core.toast.downloaded"),
        );
    } else {
        context.notify(
            NoticeKind::Success,
            i18n::format(
                "bclash.core.toast.downloaded_extras",
                &[&extras.join(i18n::get("bclash.common.list_separator"))],
            ),
        );
    }
    next_control(commands, context).await
}

enum Phase<T> {
    Done(T),
    Cancelled,
    Failed(String),
}

async fn phase<T>(
    future: impl Future<Output = Result<T, String>>,
    commands: &mut mpsc::Receiver<Command>,
    context: &Context,
) -> Phase<T> {
    tokio::pin!(future);
    loop {
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                Some(Command::Stop) | None => return Phase::Cancelled,
                Some(Command::Start | Command::Download) => {}
                Some(other) => apply_command(context, other),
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
) -> Result<(Process, Api), String> {
    if lock.is_none() {
        let acquired = paths.lock().await;
        traffic
            .lock()
            .expect("Traffic recorder lock poisoned")
            .load(context, acquired.is_ok());
        *lock = Some(acquired?);
        context.update(|state| state.owns_instance = true);
        ippuretest::load(paths, context);
    }
    init_config(&paths.config)
        .map_err(|err| i18n::format("bclash.error.config_init", &[&err.kind()]))?;
    let (mut config, config_source) = Config::read_with_source(&paths.config)?;
    #[cfg(windows)]
    let store_fake_ip = config.stores_fake_ip();
    let proxy_groups = config.proxy_groups.take().unwrap_or_default();
    let proxy_update_intervals = std::mem::take(&mut config.proxy_providers);
    let rule_update_intervals = std::mem::take(&mut config.rule_providers);
    let binary = paths.binary();
    verify_kernel(&binary)?;
    match geo::complete(&paths.work, &config, context).await {
        Ok(labels) if !labels.is_empty() => {
            context.notify(
                NoticeKind::Success,
                i18n::format(
                    "bclash.core.toast.extras_completed",
                    &[&labels.join(i18n::get("bclash.common.list_separator"))],
                ),
            );
        }
        Ok(_) => {}
        Err(error) => {
            context.notify(
                NoticeKind::Error,
                i18n::format("bclash.core.toast.extras_failed_start", &[&error]),
            );
        }
    }
    let mut controller = config.controller()?;
    controller.check_listeners()?;
    let local = controller.local.take();
    let api = Api::new(controller, config_source)?;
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

fn reset(context: &Context, core: CoreStatus) {
    context.update(|state| {
        let sequence = state.sequence;
        let session = state.session.wrapping_add(1);
        let owns_instance = state.owns_instance;
        let traffic_history = std::mem::take(&mut state.traffic_history);
        let ip_purity = std::mem::take(&mut state.ip_purity);
        *state = BackendState {
            sequence,
            session,
            owns_instance,
            traffic_history,
            ip_purity,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::TrafficTotals, settings::GithubProxy};

    #[test]
    fn reset_keeps_monotonic_sequence_and_instance_ownership() {
        let context = Context::new(GithubProxy::None);
        context.update(|state| {
            state.owns_instance = true;
            state.traffic_history.update(Ok(TrafficTotals::default()));
        });
        let sequence = context.state().sequence;
        reset(&context, CoreStatus::Stopped);
        let state = context.state();
        assert_eq!(state.sequence, sequence.wrapping_add(1));
        assert_eq!(state.session, 1);
        assert!(state.owns_instance);
        assert!(state.traffic_history.value.is_some());
    }
}
