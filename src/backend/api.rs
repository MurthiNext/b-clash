use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{StreamExt, stream};
use reqwest::{Method, StatusCode, header::AUTHORIZATION};
use serde::{Deserialize, de::DeserializeOwned};
use tokio::{
    sync::{Mutex as AsyncMutex, mpsc},
    task::JoinSet,
    time,
};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{
        Error as WsError, Message, client::IntoClientRequest, protocol::WebSocketConfig,
    },
};

use super::{
    Command, Context, Paths, Selection, TestScope,
    config::{Controller, HealthCheckConfig, SystemProxyTarget},
    geo, install, ippuretest,
    system_proxy::SystemProxyManager,
    traffic::TrafficRecorder,
};
use crate::{
    domain::{
        BackendState, Catalog, Connections, CoreStatus, Feed, GLOBAL_GROUP, GeoConfig, LOG_LIMIT,
        Log, LogLevel, NoticeKind, Proxy, ProxyProviders, ProxyProvidersResponse, RoutingMode,
        TRAFFIC_SAMPLES, TestProgress, Traffic, Version, choose_healthcheck_url,
        normalize_expected_status,
    },
    i18n,
};

const DEFAULT_HEALTHCHECK_TIMEOUT_MS: u64 = 5_000;
const MAX_HEALTHCHECK_TIMEOUT_MS: u64 = 32_767;
const HEALTHCHECK_CONCURRENCY: usize = 12;

#[derive(Clone)]
pub struct Api {
    controller: Controller,
    http: reqwest::Client,
    config_source: Arc<[u8]>,
    healthchecks: Arc<HealthCheckConfig>,
    proxy_target: Option<SystemProxyTarget>,
    has_tun_settings: bool,
    config_patch: Arc<AsyncMutex<()>>,
}

impl Api {
    pub fn new(
        controller: Controller,
        config_source: Vec<u8>,
        healthchecks: HealthCheckConfig,
        proxy_target: Option<SystemProxyTarget>,
        has_tun_settings: bool,
    ) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| i18n::get("bclash.error.controller_connect").to_owned())?;
        Ok(Self {
            controller,
            http,
            config_source: config_source.into(),
            healthchecks: Arc::new(healthchecks),
            proxy_target,
            has_tun_settings,
            config_patch: Arc::new(AsyncMutex::new(())),
        })
    }

    pub async fn observe(
        &self,
        context: &Context,
        paths: &Arc<Paths>,
        commands: &mut mpsc::Receiver<Command>,
        recorder: &Arc<Mutex<TrafficRecorder>>,
        system_proxy: &Arc<Mutex<SystemProxyManager>>,
    ) -> Option<Command> {
        context.update(|state| {
            state.endpoint = Some(self.controller.endpoint.to_string());
            state.log_level = self.controller.log_level;
        });
        match self.wait_online(context, commands).await {
            Online::Ready => {}
            Online::Command(command) => return Some(command),
            Online::Closed => return None,
        }

        let mut tasks = JoinSet::new();
        if context.state().system_proxy.desired {
            context.update(|state| {
                state.system_proxy.changing = true;
                state.system_proxy.error = None;
            });
            let api = self.clone();
            let context = context.clone();
            let system_proxy = Arc::clone(system_proxy);
            tasks.spawn(async move {
                api.run_set_system_proxy(context, system_proxy, true, true)
                    .await;
            });
        }
        if context.healthcheck_on_start() {
            context.update(|state| state.healthchecking = Some(TestProgress::default()));
            let api = self.clone();
            let context = context.clone();
            tasks.spawn(async move {
                for _ in 0..300 {
                    if proxies_ready(&context.state()) {
                        break;
                    }
                    time::sleep(Duration::from_millis(100)).await;
                }
                api.run_healthcheck(context, TestScope::All).await;
            });
        }
        {
            let api = self.clone();
            let context = context.clone();
            tasks.spawn(async move {
                api.poll(context, "version", 5, |state| &mut state.version)
                    .await;
            });
        }
        {
            let api = self.clone();
            let context = context.clone();
            tasks.spawn(async move {
                api.poll(context, "rules", 15, |state| &mut state.rules)
                    .await;
            });
        }
        {
            let api = self.clone();
            let context = context.clone();
            tasks.spawn(async move {
                api.poll(context, "providers/rules", 4, |state| {
                    &mut state.rule_providers
                })
                .await;
            });
        }
        {
            let api = self.clone();
            let context = context.clone();
            tasks.spawn(async move { api.providers(context).await });
        }
        {
            let api = self.clone();
            let context = context.clone();
            let recorder = Arc::clone(recorder);
            tasks.spawn(async move { api.connections(context, recorder).await });
        }
        {
            let api = self.clone();
            let context = context.clone();
            tasks.spawn(async move { api.proxies(context).await });
        }
        {
            let api = self.clone();
            let context = context.clone();
            let work = paths.work.clone();
            tasks.spawn(async move { api.configs(context, work).await });
        }
        {
            let api = self.clone();
            let context = context.clone();
            tasks.spawn(async move { api.stream(context, "traffic", TRAFFIC).await });
        }
        if self.controller.log_level.is_some() {
            let api = self.clone();
            let context = context.clone();
            tasks.spawn(async move {
                // 保留所有级别，由前端决定显示范围。
                api.stream(context, "logs?level=debug&format=structured", LOGS)
                    .await;
            });
        }

        loop {
            tokio::select! {
                biased;
                command = commands.recv() => {
                    let Some(command) = command else {
                        break;
                    };
                    match command {
                        Command::Select(selection) => {
                            let busy = context.state().switching;
                            if !busy {
                                context.update(|state| {
                                    state.switching = true;
                                    state.switch_error = None;
                                });
                                let api = self.clone();
                                let context = context.clone();
                                tasks.spawn(async move {
                                    api.run_select(context, selection).await;
                                });
                            }
                        }
                        Command::SwitchMode(mode) => {
                            let busy = context.state().changing_mode;
                            if !busy {
                                context.update(|state| {
                                    state.changing_mode = true;
                                    state.mode_error = None;
                                });
                                let api = self.clone();
                                let context = context.clone();
                                tasks.spawn(async move {
                                    api.run_switch_mode(context, mode).await;
                                });
                            }
                        }
                        Command::HealthCheck(scope) => {
                            let busy = context.state().healthchecking.is_some();
                            if !busy {
                                context.update(|state| {
                                    state.healthchecking = Some(TestProgress::default());
                                });
                                let api = self.clone();
                                let context = context.clone();
                                tasks.spawn(async move { api.run_healthcheck(context, scope).await });
                            }
                        }
                        Command::IpPureTest { scope, site } => {
                            let busy = context.state().ip_purity_testing.is_some();
                            if !busy {
                                context.update(|state| {
                                    state.ip_purity_testing = Some(TestProgress::default());
                                });
                                let api = self.clone();
                                let context = context.clone();
                                let paths = Arc::clone(paths);
                                tasks.spawn(async move {
                                    let result = api.run_ip_purity_test(&context, &paths, scope, site).await;
                                    context.update(|state| state.ip_purity_testing = None);
                                    if let Err(error) = result {
                                        context.notify(NoticeKind::Error, i18n::format("bclash.ippuretest.failed", &[&error]));
                                    }
                                });
                            }
                        }
                        Command::ClearLogs => context.clear_logs(),
                        Command::SetGithubProxy(proxy) => context.set_github_proxy(proxy),
                        Command::SetHealthCheckOnStart(enabled) => {
                            context.set_healthcheck_on_start(enabled);
                        }
                        Command::SetSystemProxy(enable) => {
                            let busy = {
                                let state = context.state();
                                state.system_proxy.changing || state.tun_changing
                            };
                            if !busy {
                                context.update(|state| {
                                    state.system_proxy.changing = true;
                                    state.system_proxy.error = None;
                                    state.tun_error = None;
                                });
                                let api = self.clone();
                                let context = context.clone();
                                let system_proxy = Arc::clone(system_proxy);
                                tasks.spawn(async move {
                                    api.run_set_system_proxy(context, system_proxy, enable, false)
                                        .await;
                                });
                            }
                        }
                        Command::SetTun(enable) => {
                            let busy = {
                                let state = context.state();
                                state.system_proxy.changing || state.tun_changing
                            };
                            if !busy {
                                context.update(|state| {
                                    state.tun_changing = true;
                                    state.tun_error = None;
                                    state.system_proxy.error = None;
                                });
                                let api = self.clone();
                                let context = context.clone();
                                let system_proxy = Arc::clone(system_proxy);
                                tasks.spawn(async move {
                                    api.run_set_tun(context, system_proxy, enable).await;
                                });
                            }
                        }
                        Command::FetchReleases(request) => {
                            install::spawn_fetch_releases(context, request);
                        }
                        control @ (Command::Start
                        | Command::Stop
                        | Command::Download
                        | Command::SwitchKernel(_)) => {
                            tasks.abort_all();
                            return Some(control);
                        }
                    }
                }
                result = tasks.join_next(), if !tasks.is_empty() => {
                    let _ = result;
                }
            }
        }
        tasks.abort_all();
        None
    }

    async fn wait_online(
        &self,
        context: &Context,
        commands: &mut mpsc::Receiver<Command>,
    ) -> Online {
        let started = time::Instant::now();
        let mut retry = Box::pin(time::sleep(Duration::ZERO));
        loop {
            tokio::select! {
                biased;
                command = commands.recv() => {
                    let Some(command) = command else {
                        return Online::Closed;
                    };
                    match command {
                        control @ (Command::Start
                        | Command::Stop
                        | Command::Download
                        | Command::SwitchKernel(_)) => {
                            return Online::Command(control);
                        }
                        Command::FetchReleases(request) => {
                            install::spawn_fetch_releases(context, request);
                        }
                        Command::ClearLogs => context.clear_logs(),
                        Command::SetGithubProxy(proxy) => context.set_github_proxy(proxy),
                        Command::SetHealthCheckOnStart(enabled) => {
                            context.set_healthcheck_on_start(enabled);
                        }
                        Command::Select(_)
                        | Command::SwitchMode(_)
                        | Command::HealthCheck(_)
                        | Command::IpPureTest { .. }
                        | Command::SetSystemProxy(_)
                        | Command::SetTun(_) => {}
                    }
                }
                _ = &mut retry => {
                    match self.get::<Version>("version").await {
                        Ok(version) => {
                            context.update(|state| {
                                state.core = CoreStatus::Running;
                                state.installed_version = Some(version.version.clone());
                                state.switching_version = None;
                                state.version.update(Ok(version));
                            });
                            return Online::Ready;
                        }
                        Err(error) => {
                            let timed_out = started.elapsed() >= Duration::from_secs(4);
                            if timed_out {
                                context.update(|state| state.version.update(Err(error)));
                            }
                            retry = Box::pin(time::sleep(if timed_out {
                                Duration::from_secs(2)
                            } else {
                                Duration::from_millis(250)
                            }));
                        }
                    }
                }
            }
        }
    }

    async fn run_select(&self, context: Context, selection: Selection) {
        let result = self.apply_selection(selection).await;
        context.update(|state| {
            state.switching = false;
            state.switch_error = result.err();
        });
        let proxies = self.get("proxies").await;
        context.update(|state| state.update_proxies(proxies));
    }

    async fn run_switch_mode(&self, context: Context, mode: RoutingMode) {
        let _guard = self.config_patch.lock().await;
        let result = self
            .send(
                self.request(Method::PATCH, self.configs_url())
                    .json(&serde_json::json!({ "mode": mode })),
            )
            .await;
        context.update(|state| {
            state.changing_mode = false;
            state.mode_error = result.err();
            if state.mode_error.is_none() {
                state.routing_mode.update(Ok(mode));
            }
        });
    }

    async fn run_set_system_proxy(
        &self,
        context: Context,
        system_proxy: Arc<Mutex<SystemProxyManager>>,
        enable: bool,
        from_startup: bool,
    ) {
        if enable {
            let Some(target) = self.proxy_target.clone() else {
                let error = i18n::get("bclash.core.system_proxy_no_port").to_owned();
                context.update(|state| {
                    state.system_proxy.desired = false;
                    state.system_proxy.active = false;
                    state.system_proxy.changing = false;
                    state.system_proxy.address = None;
                    state.system_proxy.error = Some(error.clone());
                });
                if from_startup {
                    context.notify(
                        NoticeKind::Error,
                        i18n::format("bclash.core.system_proxy_auto_failed", &[&error]),
                    );
                }
                return;
            };
            let applied = tokio::task::spawn_blocking(move || {
                system_proxy
                    .lock()
                    .expect("System proxy lock poisoned")
                    .enable(&target)
            })
            .await
            .unwrap_or_else(|error| {
                Err(i18n::format(
                    "bclash.core.system_proxy_apply_failed",
                    &[&error],
                ))
            });
            match applied {
                Ok(server) => {
                    let tun_result = self.disable_tun_if_enabled().await;
                    context.update(|state| {
                        state.system_proxy.desired = true;
                        state.system_proxy.active = true;
                        state.system_proxy.changing = false;
                        state.system_proxy.address = Some(server);
                        state.system_proxy.error = None;
                        match tun_result {
                            Ok(tun_enabled) => {
                                state.tun_enabled.update(Ok(tun_enabled));
                                state.tun_error = None;
                            }
                            Err(error) => {
                                state.tun_error =
                                    Some(i18n::format("bclash.core.tun_disable_failed", &[&error]));
                            }
                        }
                    });
                }
                Err(error) => {
                    context.update(|state| {
                        state.system_proxy.desired = false;
                        state.system_proxy.active = false;
                        state.system_proxy.changing = false;
                        state.system_proxy.address = None;
                        state.system_proxy.error = Some(error.clone());
                    });
                    if from_startup {
                        context.notify(
                            NoticeKind::Error,
                            i18n::format("bclash.core.system_proxy_auto_failed", &[&error]),
                        );
                    }
                }
            }
            return;
        }

        let disabled = tokio::task::spawn_blocking(move || {
            system_proxy
                .lock()
                .expect("System proxy lock poisoned")
                .disable()
        })
        .await
        .unwrap_or_else(|error| {
            Err(i18n::format(
                "bclash.core.system_proxy_restore_failed",
                &[&error],
            ))
        });
        context.update(|state| {
            state.system_proxy.changing = false;
            match disabled {
                Ok(()) => {
                    state.system_proxy.desired = false;
                    state.system_proxy.active = false;
                    state.system_proxy.address = None;
                    state.system_proxy.error = None;
                }
                Err(error) => {
                    state.system_proxy.error = Some(error);
                }
            }
        });
    }

    async fn run_set_tun(
        &self,
        context: Context,
        system_proxy: Arc<Mutex<SystemProxyManager>>,
        enable: bool,
    ) {
        #[cfg(windows)]
        if enable && !crate::desktop::is_elevated() {
            context.update(|state| {
                state.tun_changing = false;
                state.tun_error = Some(i18n::get("bclash.core.tun_admin_required").to_owned());
            });
            return;
        }

        let tun_result = {
            let _guard = self.config_patch.lock().await;
            let payload = if enable && !self.has_tun_settings {
                serde_json::json!({
                    "tun": {
                        "enable": true,
                        "stack": "mixed",
                        "auto-route": true,
                        "auto-detect-interface": true,
                        "dns-hijack": ["any:53", "tcp://any:53"],
                    }
                })
            } else {
                serde_json::json!({ "tun": { "enable": enable } })
            };
            match self
                .send(
                    self.request(Method::PATCH, self.configs_url())
                        .json(&payload),
                )
                .await
            {
                Ok(_) => self.query_tun_enabled().await,
                Err(error) => Err(error),
            }
        };

        match tun_result {
            Ok(actual) if enable && !actual => {
                context.update(|state| {
                    state.tun_enabled.update(Ok(false));
                    state.tun_changing = false;
                    state.tun_error = Some(i18n::get("bclash.core.tun_enable_failed").to_owned());
                });
            }
            Ok(actual) => {
                let disable_proxy = if actual {
                    let needs_disable = {
                        let state = context.state();
                        state.system_proxy.active || state.system_proxy.desired
                    };
                    if needs_disable {
                        Some(
                            tokio::task::spawn_blocking(move || {
                                system_proxy
                                    .lock()
                                    .expect("System proxy lock poisoned")
                                    .disable()
                            })
                            .await
                            .unwrap_or_else(|error| {
                                Err(i18n::format(
                                    "bclash.core.system_proxy_restore_failed",
                                    &[&error],
                                ))
                            }),
                        )
                    } else {
                        None
                    }
                } else {
                    None
                };
                context.update(|state| {
                    state.tun_enabled.update(Ok(actual));
                    state.tun_changing = false;
                    state.tun_error = None;
                    if let Some(result) = disable_proxy {
                        state.system_proxy.desired = false;
                        match result {
                            Ok(()) => {
                                state.system_proxy.active = false;
                                state.system_proxy.address = None;
                                state.system_proxy.error = None;
                            }
                            Err(error) => {
                                state.system_proxy.error = Some(error);
                            }
                        }
                    }
                });
            }
            Err(error) => {
                context.update(|state| {
                    state.tun_changing = false;
                    state.tun_error =
                        Some(i18n::format("bclash.core.tun_switch_failed", &[&error]));
                });
            }
        }
    }

    async fn disable_tun_if_enabled(&self) -> Result<bool, String> {
        let _guard = self.config_patch.lock().await;
        if !self.query_tun_enabled().await? {
            return Ok(false);
        }
        self.send(
            self.request(Method::PATCH, self.configs_url())
                .json(&serde_json::json!({ "tun": { "enable": false } })),
        )
        .await?;
        self.query_tun_enabled().await
    }

    async fn query_tun_enabled(&self) -> Result<bool, String> {
        #[derive(Deserialize)]
        struct TunOnly {
            #[serde(default)]
            tun: Option<TunStatus>,
        }

        #[derive(Deserialize)]
        struct TunStatus {
            #[serde(default)]
            enable: bool,
        }

        let configs = self.get::<TunOnly>("configs").await?;
        Ok(configs.tun.is_some_and(|tun| tun.enable))
    }

    async fn run_healthcheck(&self, context: Context, scope: TestScope) {
        match scope {
            TestScope::Selected { group, member } => {
                self.healthcheck_selected(&context, &group, member).await;
            }
            TestScope::All => self.healthcheck_all(&context).await,
        }
    }

    async fn run_ip_purity_test(
        &self,
        context: &Context,
        paths: &Paths,
        scope: TestScope,
        site: crate::settings::IpPuritySite,
    ) -> Result<(), String> {
        let catalog = self.get::<Catalog>("proxies").await?;
        let providers: ProxyProviders = self
            .get::<ProxyProvidersResponse>("providers/proxies")
            .await?
            .into();
        let targets = match scope {
            TestScope::Selected { member, .. } => {
                let local = catalog.proxies.get(&member);
                let provider = providers
                    .provider(&member)
                    .filter(|_| local.is_none())
                    .map(str::to_owned);
                if member.is_empty()
                    || local.is_some_and(|proxy| proxy.all.is_some() || is_group_kind(proxy))
                    || (local.is_none() && provider.is_none())
                {
                    return Err(i18n::get("bclash.ippuretest.no_selection").to_owned());
                }
                vec![(member, provider)]
            }
            TestScope::All => {
                let mut seen = HashSet::new();
                healthcheck_targets(&catalog, &providers, &self.healthchecks)
                    .into_iter()
                    .filter(|(name, target)| {
                        target.provider.is_some() || catalog.proxies.contains_key(name)
                    })
                    .filter(|(name, _)| seen.insert(name.clone()))
                    .map(|(name, target)| (name, target.provider))
                    .collect()
            }
        };
        ippuretest::run(
            paths,
            context,
            site,
            Arc::clone(&self.config_source),
            catalog,
            providers,
            targets,
        )
        .await
    }

    async fn connections(&self, context: Context, recorder: Arc<Mutex<TrafficRecorder>>) {
        loop {
            let result = self.get::<Connections>("connections").await;
            {
                let mut recorder = recorder.lock().expect("Traffic recorder lock poisoned");
                context.update(|state| {
                    if let Ok(snapshot) = &result {
                        let totals = state
                            .traffic_history
                            .value
                            .get_or_insert_with(Default::default);
                        recorder.record(snapshot, totals);
                    }
                    state.connections.update(result);
                });
            }
            recorder
                .lock()
                .expect("Traffic recorder lock poisoned")
                .save_if_due(&context);
            time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn providers(&self, context: Context) {
        loop {
            let result = self
                .get::<ProxyProvidersResponse>("providers/proxies")
                .await
                .map(Into::into);
            context.update(|state| state.update_proxy_providers(result));
            time::sleep(Duration::from_secs(4)).await;
        }
    }

    async fn poll<T: DeserializeOwned + Send + 'static>(
        &self,
        context: Context,
        path: &'static str,
        seconds: u64,
        feed: fn(&mut BackendState) -> &mut Feed<T>,
    ) {
        loop {
            let result = self.get(path).await;
            context.update(|state| feed(state).update(result));
            time::sleep(Duration::from_secs(seconds)).await;
        }
    }

    async fn proxies(&self, context: Context) {
        let mut refresh = time::interval(Duration::from_secs(4));
        refresh.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        loop {
            refresh.tick().await;
            let result = self.get("proxies").await;
            context.update(|state| state.update_proxies(result));
        }
    }

    async fn configs(&self, context: Context, work: PathBuf) {
        #[derive(Deserialize)]
        struct TunStatus {
            #[serde(default)]
            enable: bool,
        }

        #[derive(Deserialize)]
        struct Configs {
            mode: RoutingMode,
            #[serde(default)]
            tun: Option<TunStatus>,
            #[serde(flatten)]
            geo: GeoConfig,
        }

        let mut refresh = time::interval(Duration::from_secs(4));
        refresh.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        loop {
            refresh.tick().await;
            match self.get::<Configs>("configs").await {
                Ok(config) => {
                    let tun = config.tun.is_some_and(|tun| tun.enable);
                    let geo = geo::resources(&work, config.geo);
                    context.update(|state| {
                        if !state.changing_mode {
                            state.routing_mode.update(Ok(config.mode));
                        }
                        if !state.tun_changing && !state.system_proxy.changing {
                            state.tun_enabled.update(Ok(tun));
                        }
                        state.geo.update(Ok(geo));
                    });
                }
                Err(error) => context.update(|state| {
                    state.routing_mode.update(Err(error.clone()));
                    state.tun_enabled.update(Err(error.clone()));
                    state.geo.update(Err(error));
                }),
            }
        }
    }

    async fn apply_selection(&self, selection: Selection) -> Result<(), String> {
        let group = selection.group().to_owned();
        if matches!(group.as_str(), "" | "." | "..") {
            return Err(i18n::get("bclash.error.group_name").to_owned());
        }
        let mut url = self.controller.endpoint.clone();
        url.path_segments_mut()
            .expect("Controller URL is hierarchical")
            .extend(["proxies", &group]);
        let request = match selection {
            Selection::Choose { member, .. } => self
                .request(Method::PUT, url)
                .timeout(Duration::from_secs(8))
                .json(&serde_json::json!({ "name": member })),
            Selection::Automatic { .. } => self.request(Method::DELETE, url),
        };
        self.send(request).await.map(|_| ())
    }

    async fn healthcheck_selected(&self, context: &Context, group: &str, member: String) {
        if member.is_empty() {
            context.update(|state| state.healthchecking = None);
            context.notify(
                NoticeKind::Info,
                i18n::get("bclash.healthcheck.no_selection"),
            );
            return;
        }

        let (target, group_health) = {
            let state = context.state();
            let catalog = state.proxies.value.as_ref();
            let providers = state.proxy_providers.value.as_ref();
            let group_health = catalog.map_or_else(GroupHealth::default, |catalog| {
                selected_group_health(catalog, group, &member, &self.healthchecks)
            });
            let local = catalog.and_then(|catalog| catalog.proxies.get(&member));
            let known = local.is_some() || providers.is_some_and(|p| p.provider(&member).is_some());
            let target = known.then(|| {
                healthcheck_target(&member, local, providers, &group_health, &self.healthchecks)
            });
            (target, group_health)
        };
        let target = match target {
            Some(target) => target,
            None => {
                let providers: ProxyProviders = match self
                    .get::<ProxyProvidersResponse>("providers/proxies")
                    .await
                {
                    Ok(providers) => providers.into(),
                    Err(error) => {
                        context.update(|state| state.healthchecking = None);
                        context.notify(
                            NoticeKind::Error,
                            i18n::format("bclash.healthcheck.failed", &[&error]),
                        );
                        return;
                    }
                };
                healthcheck_target(
                    &member,
                    None,
                    Some(&providers),
                    &group_health,
                    &self.healthchecks,
                )
            }
        };
        let delay = self.delay(&member, &target).await.unwrap_or(0);
        let (kind, result) = if delay > 0 {
            (
                NoticeKind::Success,
                i18n::format("bclash.common.milliseconds", &[&delay]),
            )
        } else {
            (
                NoticeKind::Error,
                i18n::get("bclash.proxies.latency_unavailable").to_owned(),
            )
        };
        let text = i18n::format("bclash.healthcheck.selected_result", &[&result, &member]);
        self.finish_healthcheck(context).await;
        context.notify(kind, text);
    }

    async fn healthcheck_all(&self, context: &Context) {
        let catalog = match self.get::<Catalog>("proxies").await {
            Ok(catalog) => catalog,
            Err(error) => {
                context.update(|state| state.healthchecking = None);
                context.notify(
                    NoticeKind::Error,
                    i18n::format("bclash.healthcheck.failed", &[&error]),
                );
                return;
            }
        };
        let providers = match self
            .get::<ProxyProvidersResponse>("providers/proxies")
            .await
        {
            Ok(providers) => providers.into(),
            Err(error) => {
                context.update(|state| state.healthchecking = None);
                context.notify(
                    NoticeKind::Error,
                    i18n::format("bclash.healthcheck.failed", &[&error]),
                );
                return;
            }
        };
        let targets = healthcheck_targets(&catalog, &providers, &self.healthchecks);
        if targets.is_empty() {
            context.update(|state| state.healthchecking = None);
            context.notify(NoticeKind::Info, i18n::get("bclash.healthcheck.no_targets"));
            return;
        }
        let total = targets.len();
        context.update(|state| {
            state.healthchecking = Some(TestProgress {
                total,
                ..TestProgress::default()
            });
        });

        let mut available = 0;
        let mut results =
            stream::iter(targets.into_iter().map(|(name, target)| async move {
                self.delay(&name, &target).await.unwrap_or(0)
            }))
            .buffer_unordered(HEALTHCHECK_CONCURRENCY);
        while let Some(delay) = results.next().await {
            let ok = delay > 0;
            available += usize::from(ok);
            context.update(|state| {
                if let Some(progress) = &mut state.healthchecking {
                    progress.done += 1;
                    progress.available += usize::from(ok);
                }
            });
        }

        self.finish_healthcheck(context).await;
        context.notify(
            NoticeKind::Info,
            i18n::format("bclash.healthcheck.completed", &[&available, &total]),
        );
    }

    async fn finish_healthcheck(&self, context: &Context) {
        let proxies = self.get::<Catalog>("proxies").await;
        let providers = self
            .get::<ProxyProvidersResponse>("providers/proxies")
            .await
            .map(Into::into);
        context.update(|state| {
            state.healthchecking = None;
            state.update_proxies(proxies);
            state.update_proxy_providers(providers);
        });
    }

    async fn delay(&self, name: &str, target: &HealthCheckTarget) -> Result<u16, String> {
        #[derive(Deserialize)]
        struct Delay {
            delay: u16,
        }

        if matches!(name, "" | "." | "..")
            || matches!(target.provider.as_deref(), Some("" | "." | ".."))
        {
            return Err(i18n::get("bclash.healthcheck.invalid_name").to_owned());
        }
        let mut endpoint = self.controller.endpoint.clone();
        {
            let mut segments = endpoint
                .path_segments_mut()
                .expect("Controller URL is hierarchical");
            if let Some(provider) = &target.provider {
                segments.extend(["providers", "proxies", provider, name, "healthcheck"]);
            } else {
                segments.extend(["proxies", name, "delay"]);
            }
        }
        {
            let mut query = endpoint.query_pairs_mut();
            query.append_pair("timeout", &target.timeout_ms.to_string());
            query.append_pair("url", &target.url);
            if let Some(expected) = &target.expected {
                query.append_pair("expected", expected);
            }
        }
        let response = self
            .send(
                self.request(Method::GET, endpoint)
                    .timeout(Duration::from_millis(target.timeout_ms) + Duration::from_secs(2)),
            )
            .await?;
        response
            .json::<Delay>()
            .await
            .map(|body| body.delay)
            .map_err(|err| {
                if err.is_decode() {
                    i18n::get("bclash.healthcheck.decode").to_owned()
                } else {
                    http_error(err)
                }
            })
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        let url = self
            .controller
            .endpoint
            .join(path)
            .expect("API path is valid");
        let response = self.send(self.request(Method::GET, url)).await?;
        response.json().await.map_err(|err| {
            if err.is_decode() {
                i18n::get("bclash.error.controller_decode").to_owned()
            } else {
                http_error(err)
            }
        })
    }

    fn request(&self, method: Method, url: reqwest::Url) -> reqwest::RequestBuilder {
        let request = self.http.request(method, url);
        match &self.controller.authorization {
            Some(auth) => request.header(AUTHORIZATION, auth.clone()),
            None => request,
        }
    }

    fn configs_url(&self) -> reqwest::Url {
        self.controller
            .endpoint
            .join("configs")
            .expect("API path is valid")
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
        let response = request.send().await.map_err(http_error)?;
        if !response.status().is_success() {
            return Err(status_error(response.status()));
        }
        Ok(response)
    }

    async fn stream<T: DeserializeOwned + Send + 'static>(
        &self,
        context: Context,
        path: &'static str,
        stream: Stream<T>,
    ) {
        loop {
            let error = self.read_stream(&context, path, &stream).await;
            context.update(|state| (stream.failed)(state, error));
            time::sleep(Duration::from_secs(3)).await;
        }
    }

    async fn read_stream<T: DeserializeOwned>(
        &self,
        context: &Context,
        path: &str,
        stream: &Stream<T>,
    ) -> String {
        let mut url = self
            .controller
            .endpoint
            .join(path)
            .expect("API path is valid");
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).expect("WebSocket scheme is valid");
        let mut request = url
            .as_str()
            .into_client_request()
            .expect("WebSocket URL is valid");
        if let Some(auth) = &self.controller.authorization {
            request.headers_mut().insert(AUTHORIZATION, auth.clone());
        }
        let config = WebSocketConfig::default()
            .max_frame_size(Some(128 * 1024))
            .max_message_size(Some(128 * 1024));
        let mut socket = match time::timeout(
            Duration::from_secs(5),
            connect_async_with_config(request, Some(config), false),
        )
        .await
        {
            Ok(Ok((socket, _))) => socket,
            Ok(Err(WsError::Http(response))) => return status_error(response.status()),
            Ok(Err(WsError::Tls(_))) => return i18n::get("bclash.error.ws_tls").to_owned(),
            Ok(Err(_)) => return i18n::get("bclash.error.ws_connect").to_owned(),
            Err(_) => return i18n::get("bclash.error.ws_timeout").to_owned(),
        };
        context.update(stream.opened);
        loop {
            let message = if let Some(idle_timeout) = stream.idle_timeout {
                match time::timeout(idle_timeout, socket.next()).await {
                    Ok(message) => message,
                    Err(_) => return i18n::get("bclash.error.ws_idle").to_owned(),
                }
            } else {
                socket.next().await
            };
            let bytes = match message {
                Some(Ok(Message::Text(text))) => text.into(),
                Some(Ok(Message::Binary(bytes))) => bytes,
                Some(Ok(Message::Close(_)) | Err(_)) | None => {
                    return i18n::get("bclash.error.ws_closed").to_owned();
                }
                _ => continue,
            };
            match serde_json::from_slice::<T>(&bytes) {
                Ok(value) => context.update(|state| (stream.received)(state, value)),
                Err(_) => return i18n::get("bclash.error.ws_decode").to_owned(),
            }
        }
    }
}

enum Online {
    Ready,
    Command(Command),
    Closed,
}

struct HealthCheckTarget {
    url: String,
    provider: Option<String>,
    expected: Option<String>,
    timeout_ms: u64,
}

#[derive(Clone, Default)]
struct GroupHealth {
    url: String,
    timeout: Option<u64>,
    expected: Option<String>,
}

fn proxies_ready(state: &BackendState) -> bool {
    if state.proxies.value.is_none() {
        return false;
    }
    if state.proxy_update_intervals.is_empty() {
        return true;
    }
    state
        .proxy_providers
        .value
        .as_ref()
        .is_some_and(|providers| {
            state.proxy_update_intervals.keys().all(|name| {
                providers
                    .resources
                    .get(name)
                    .is_some_and(|resource| resource.proxy_count > 0)
            })
        })
}

fn healthcheck_targets(
    catalog: &Catalog,
    providers: &ProxyProviders,
    config: &HealthCheckConfig,
) -> Vec<(String, HealthCheckTarget)> {
    let mut targets = Vec::new();
    let mut visited = HashSet::new();
    let mut seen = HashSet::new();
    let mut groups: Vec<_> = catalog
        .proxies
        .iter()
        .filter(|(_, proxy)| proxy.all.is_some())
        .collect();
    groups.sort_by_key(|(name, _)| name.as_str() == GLOBAL_GROUP);
    for (name, group) in groups {
        if visited.insert(name.clone()) {
            let health = group_health(name, group, config);
            collect_group(
                group,
                &health,
                catalog,
                providers,
                config,
                &mut visited,
                &mut seen,
                &mut targets,
            );
        }
    }
    targets
}

fn collect_group(
    group: &Proxy,
    health: &GroupHealth,
    catalog: &Catalog,
    providers: &ProxyProviders,
    config: &HealthCheckConfig,
    visited: &mut HashSet<String>,
    seen: &mut HashSet<(String, String, Option<String>, Option<String>, u64)>,
    targets: &mut Vec<(String, HealthCheckTarget)>,
) {
    for name in group.all.as_deref().unwrap_or_default() {
        let local = catalog.proxies.get(name);
        let proxy = local.or_else(|| providers.get(name));
        if let Some(nested) = proxy.filter(|proxy| proxy.all.is_some()) {
            if visited.insert(name.clone()) {
                let nested_health = group_health(name, nested, config);
                collect_group(
                    nested,
                    &nested_health,
                    catalog,
                    providers,
                    config,
                    visited,
                    seen,
                    targets,
                );
            }
            continue;
        }
        if proxy.is_some_and(|proxy| is_builtin(proxy) || is_group_kind(proxy)) {
            continue;
        }
        let target = healthcheck_target(name, local, Some(providers), health, config);
        let key = (
            name.clone(),
            target.url.clone(),
            target.provider.clone(),
            target.expected.clone(),
            target.timeout_ms,
        );
        if seen.insert(key) {
            targets.push((name.clone(), target));
        }
    }
}

fn group_health(name: &str, group: &Proxy, config: &HealthCheckConfig) -> GroupHealth {
    let own = config.group(name);
    GroupHealth {
        url: group.test_url.trim().to_owned(),
        timeout: own.and_then(|option| option.timeout),
        expected: normalize_expected_status(&group.expected_status)
            .map(str::to_owned)
            .or_else(|| own.and_then(|option| option.expected_status.clone())),
    }
}

fn selected_group_health(
    catalog: &Catalog,
    group: &str,
    member: &str,
    config: &HealthCheckConfig,
) -> GroupHealth {
    let Some(current) = catalog.proxies.get(group) else {
        return GroupHealth::default();
    };
    let mut health = group_health(group, current, config);
    let mut current = current;
    let mut visited = HashSet::new();
    visited.insert(group);
    while current.all.is_some() {
        let next_name = current.now.as_str();
        if next_name.is_empty() || next_name == member {
            break;
        }
        let Some(next) = catalog.proxies.get(next_name) else {
            break;
        };
        if next.all.is_none() || !visited.insert(next_name) {
            break;
        }
        health = group_health(next_name, next, config);
        current = next;
    }
    health
}

fn healthcheck_target(
    name: &str,
    local: Option<&Proxy>,
    providers: Option<&ProxyProviders>,
    group: &GroupHealth,
    config: &HealthCheckConfig,
) -> HealthCheckTarget {
    let providers = providers.filter(|_| local.is_none());
    let provider = providers.and_then(|providers| providers.provider(name));
    let proxy = local.or_else(|| providers?.get(name));
    let proxy_url = proxy.map_or("", |proxy| proxy.test_url.trim());
    let provider_url = providers
        .and_then(|providers| providers.test_url(name))
        .map(str::trim)
        .filter(|url| !url.is_empty());
    let url = choose_healthcheck_url(proxy_url, provider_url, &group.url).to_owned();
    let provider_option = provider.and_then(|provider| config.provider(provider));
    let (expected, timeout) = if proxy_url.is_empty() && provider_url.is_some() {
        (
            resolve_expected(
                providers.and_then(|providers| providers.expected_status(name)),
                provider_option.and_then(|option| option.expected_status.as_deref()),
            )
            .or_else(|| group.expected.clone()),
            provider_option
                .and_then(|option| option.timeout)
                .or(group.timeout),
        )
    } else {
        (
            resolve_expected(
                local.map(|proxy| proxy.expected_status.as_str()),
                config
                    .group(name)
                    .and_then(|option| option.expected_status.as_deref()),
            )
            .or_else(|| group.expected.clone()),
            group.timeout,
        )
    };
    let timeout_ms = timeout
        .map(|timeout| timeout.clamp(1, MAX_HEALTHCHECK_TIMEOUT_MS))
        .unwrap_or(DEFAULT_HEALTHCHECK_TIMEOUT_MS);
    HealthCheckTarget {
        url,
        provider: provider.map(str::to_owned),
        expected,
        timeout_ms,
    }
}

fn resolve_expected(api: Option<&str>, config: Option<&str>) -> Option<String> {
    api.and_then(normalize_expected_status)
        .or_else(|| config.and_then(normalize_expected_status))
        .map(str::to_owned)
}

fn is_builtin(proxy: &Proxy) -> bool {
    matches!(
        proxy.kind.as_str(),
        "Direct" | "Reject" | "RejectDrop" | "Pass" | "PassRule" | "Dns" | "Compatible"
    )
}

fn is_group_kind(proxy: &Proxy) -> bool {
    matches!(
        proxy.kind.as_str(),
        "Selector" | "URLTest" | "Fallback" | "LoadBalance" | "Relay"
    )
}

fn http_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        i18n::get("bclash.error.controller_timeout").to_owned()
    } else if error.is_connect() {
        i18n::get("bclash.error.controller_unreachable").to_owned()
    } else {
        i18n::get("bclash.error.controller_request").to_owned()
    }
}

fn status_error(status: StatusCode) -> String {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            i18n::get("bclash.error.controller_denied").to_owned()
        }
        _ => i18n::format("bclash.error.controller_http", &[&status.as_u16()]),
    }
}

struct Stream<T> {
    idle_timeout: Option<Duration>,
    opened: fn(&mut BackendState),
    received: fn(&mut BackendState, T),
    failed: fn(&mut BackendState, String),
}

const TRAFFIC: Stream<Traffic> = Stream {
    idle_timeout: Some(Duration::from_secs(7)),
    opened: |state| state.traffic.update(Ok(Default::default())),
    received: |state, mut sample| {
        if sample.time.is_none() {
            sample.time = Some(chrono::Utc::now().timestamp());
        }
        let history = state.traffic.value.get_or_insert_with(Default::default);
        if history.len() >= TRAFFIC_SAMPLES {
            history.pop_front();
        }
        history.push_back(sample);
    },
    failed: |state, error| {
        state.traffic.value = None;
        state.traffic.error = Some(error);
    },
};

const LOGS: Stream<Log> = Stream {
    idle_timeout: None,
    opened: |state| {
        state.logs.error = None;
        state.logs.value.get_or_insert_with(Default::default);
    },
    received: |state, log| {
        let incoming = log.level().unwrap_or(LogLevel::Debug);
        let history = state.logs.value.get_or_insert_with(Default::default);
        if history.len() >= LOG_LIMIT {
            let lowest = history
                .iter()
                .map(|entry| entry.level().unwrap_or(LogLevel::Debug))
                .min()
                .unwrap_or(LogLevel::Debug);
            if incoming < lowest {
                return;
            }
            if let Some(index) = history
                .iter()
                .rposition(|entry| entry.level().unwrap_or(LogLevel::Debug) == lowest)
            {
                history.remove(index);
            }
        }
        history.push_front(log);
    },
    failed: |state, error| state.logs.error = Some(error),
};
