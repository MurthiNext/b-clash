use std::{
    collections::VecDeque,
    error::Error,
    ffi::OsString,
    io::{self, BufRead, BufReader, Read, Write},
    panic::{self, AssertUnwindSafe},
    process::{Command as ProcessCommand, Stdio},
    sync::{
        Arc, Mutex, RwLock, RwLockReadGuard, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use eframe::egui;
use serde::{Deserialize, Serialize, de::DeserializeOwned, ser::SerializeMap};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use super::tray::{Tray, wake};
use crate::{
    backend::{Command, Paths},
    domain::{BackendState, Notice},
    frontend::{BackendClient, Page, WindowState},
    settings::{Preferences, Settings},
};

pub const WINDOW_CHILD_ARG: &str = "--window-child";

const REFRESH: Duration = Duration::from_millis(200);

#[derive(Serialize, Deserialize)]
struct Bootstrap {
    directory: OsString,
    window: WindowState,
    settings: Settings,
    startup_error: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
enum Change {
    Window(usize),
    Page(Page),
    Tray(bool),
}

#[derive(Serialize, Deserialize)]
struct Exchange {
    page: Page,
    changes: Vec<Change>,
    commands: Vec<Command>,
}

#[derive(Serialize, Deserialize)]
struct Closed {
    window: WindowState,
    settings: Settings,
    to_tray: bool,
}

#[derive(Serialize, Deserialize)]
enum Request {
    Exchange(Exchange),
    Closed(Box<Closed>),
}

#[derive(Serialize)]
struct Reply<'a> {
    state: Option<StateView<'a>>,
    notices: Vec<Notice>,
    tray: Option<TrayResult>,
}

#[derive(Deserialize)]
struct Received {
    state: Option<BackendState>,
    notices: Vec<Notice>,
    tray: Option<TrayResult>,
}

#[derive(Serialize, Deserialize)]
struct TrayResult {
    error: Option<String>,
}

struct StateView<'a>(&'a BackendState, Page);

impl Serialize for StateView<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let data = self.0;
        let mut map = serializer.serialize_map(None)?;
        macro_rules! fields {
            ($($field:ident),* $(,)?) => {{
                $(map.serialize_entry(stringify!($field), &data.$field)?;)*
            }};
        }
        fields!(
            core,
            sequence,
            session,
            owns_instance,
            endpoint,
            version,
            routing_mode,
            changing_mode,
            mode_error,
            log_level,
            switching,
            switch_error,
            testing,
        );
        match self.1 {
            Page::Proxies => fields!(
                proxy_groups,
                proxies,
                proxy_providers,
                tested,
                ip_purity,
                ip_purity_testing
            ),
            Page::Resources => fields!(
                proxy_providers,
                rule_providers,
                geo,
                proxy_update_intervals,
                rule_update_intervals,
            ),
            Page::Rules => fields!(rules),
            Page::Logs => fields!(logs),
            Page::Connections => fields!(connections, traffic),
            Page::Traffic => fields!(traffic_history),
            Page::Options => {}
        }
        map.end()
    }
}

struct Pipe<R, W> {
    input: BufReader<R>,
    output: W,
    read_buffer: Vec<u8>,
    write_buffer: Vec<u8>,
}

impl<R: Read, W: Write> Pipe<R, W> {
    fn new(input: R, output: W) -> Self {
        Self {
            input: BufReader::new(input),
            output,
            read_buffer: Vec::new(),
            write_buffer: Vec::new(),
        }
    }

    fn read<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        self.read_buffer.clear();
        if self.input.read_until(b'\n', &mut self.read_buffer)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        serde_json::from_slice(&self.read_buffer).map_err(io::Error::other)
    }

    fn encode(&mut self, payload: &impl Serialize) -> io::Result<()> {
        self.write_buffer.clear();
        serde_json::to_writer(&mut self.write_buffer, payload)?;
        self.write_buffer.push(b'\n');
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.write_all(&self.write_buffer)?;
        self.output.flush()
    }

    fn send(&mut self, payload: &impl Serialize) -> io::Result<()> {
        self.encode(payload)?;
        self.flush()
    }
}

#[derive(Default)]
struct WindowStatus {
    tray: Mutex<Option<TrayResult>>,
    disconnected: AtomicBool,
}

enum WindowEvent {
    Changed(Change),
    Command(Command),
    Closed(Box<Closed>),
}

pub struct WindowHost {
    events: mpsc::Sender<WindowEvent>,
    status: Arc<WindowStatus>,
}

impl WindowHost {
    fn send(&self, change: Change) {
        let _ = self.events.send(WindowEvent::Changed(change));
    }

    pub fn attach(&self, window: &eframe::CreationContext<'_>) {
        if let Some(handle) = super::window_handle(window) {
            self.send(Change::Window(handle as usize));
        }
    }

    pub fn page(&self, page: Page) {
        self.send(Change::Page(page));
    }

    pub fn set_tray_enabled(&self, enabled: bool) {
        self.send(Change::Tray(enabled));
    }

    pub fn disconnected(&self) -> bool {
        self.status.disconnected.load(Ordering::Relaxed)
    }

    pub fn take_error(&self) -> Option<Option<String>> {
        self.status
            .tray
            .lock()
            .ok()?
            .take()
            .map(|result| result.error)
    }
}

struct Mirror {
    state: Arc<RwLock<BackendState>>,
    events: Mutex<Option<mpsc::Sender<WindowEvent>>>,
    window: Arc<Mutex<Weak<egui::Context>>>,
    notices: Arc<Mutex<VecDeque<Notice>>>,
    paths: Arc<Paths>,
}

impl Mirror {
    fn repaint(&self) {
        let window = self
            .window
            .lock()
            .expect("Window context lock poisoned")
            .clone();
        if let Some(window) = window.upgrade() {
            window.request_repaint();
        }
    }

    fn detach(&self) {
        self.events
            .lock()
            .expect("Window event lock poisoned")
            .take();
    }
}

impl BackendClient for Mirror {
    fn state(&self) -> RwLockReadGuard<'_, BackendState> {
        self.state.read().expect("Mirror state lock poisoned")
    }

    fn send(&self, command: Command) -> bool {
        self.events
            .lock()
            .expect("Window event lock poisoned")
            .as_ref()
            .is_some_and(|events| events.send(WindowEvent::Command(command)).is_ok())
    }

    fn take_notices(&self) -> Vec<Notice> {
        self.notices
            .lock()
            .expect("Notice lock poisoned")
            .drain(..)
            .collect()
    }

    fn attach(&self, ctx: &egui::Context) -> Arc<egui::Context> {
        let ctx = Arc::new(ctx.clone());
        *self.window.lock().expect("Window context lock poisoned") = Arc::downgrade(&ctx);
        ctx
    }

    fn paths(&self) -> &Paths {
        &self.paths
    }
}

pub fn run_window_child() -> Result<(), Box<dyn Error>> {
    let mut pipe = Pipe::new(io::stdin(), io::stdout());
    let init: Bootstrap = pipe.read()?;
    let paths = Arc::new(Paths::new(init.directory.clone().into(), false));
    let mut preferences = Preferences::load(paths.config_dir.join("settings.json"));
    preferences.values = init.settings.clone();
    let mut window = init.window;
    let (events, incoming) = mpsc::channel();
    let status = Arc::new(WindowStatus::default());
    let host = WindowHost {
        events: events.clone(),
        status: status.clone(),
    };
    let mirror = Mirror {
        state: Arc::new(RwLock::new(BackendState::default())),
        events: Mutex::new(Some(events.clone())),
        window: Arc::new(Mutex::new(Weak::new())),
        notices: Arc::new(Mutex::new(VecDeque::new())),
        paths,
    };
    thread::scope(|scope| -> Result<(), Box<dyn Error>> {
        let bridge = {
            let mirror = &mirror;
            let status = &status;
            scope.spawn(move || {
                let result = exchange_window(&mut pipe, &incoming, mirror, status);
                if result.is_err() {
                    status.disconnected.store(true, Ordering::Relaxed);
                    mirror.repaint();
                }
                result
            })
        };
        let shown = window.show(&mirror, &mut preferences, Some(&host), init.startup_error);
        if let Ok(to_tray) = &shown {
            let _ = events.send(WindowEvent::Closed(Box::new(Closed {
                window,
                settings: preferences.values.clone(),
                to_tray: *to_tray,
            })));
        }
        mirror.detach();
        drop(host);
        drop(events);
        let connected = bridge
            .join()
            .map_err(|_| io::Error::other("Window bridge panicked"))?;
        shown?;
        connected?;
        Ok(())
    })
}

fn exchange_window<R: Read, W: Write>(
    pipe: &mut Pipe<R, W>,
    incoming: &mpsc::Receiver<WindowEvent>,
    mirror: &Mirror,
    status: &WindowStatus,
) -> io::Result<()> {
    let mut page = Page::default();
    loop {
        let first = match incoming.recv_timeout(REFRESH) {
            Ok(event) => Some(event),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let mut changes = Vec::new();
        let mut commands = Vec::new();
        let mut closed = None;
        for event in first.into_iter().chain(incoming.try_iter()) {
            match event {
                WindowEvent::Changed(Change::Page(new_page)) => {
                    page = new_page;
                    changes.push(Change::Page(new_page));
                }
                WindowEvent::Changed(change) => changes.push(change),
                WindowEvent::Command(command) => commands.push(command),
                WindowEvent::Closed(value) => closed = Some(value),
            }
        }
        pipe.send(&Request::Exchange(Exchange {
            page,
            changes,
            commands,
        }))?;
        let reply: Received = pipe.read()?;
        let updated = reply.state.is_some() || !reply.notices.is_empty() || reply.tray.is_some();
        if let Some(next) = reply.state {
            *mirror.state.write().expect("Mirror state lock poisoned") = next;
        }
        if !reply.notices.is_empty() {
            mirror
                .notices
                .lock()
                .expect("Notice lock poisoned")
                .extend(reply.notices);
        }
        if let Some(tray) = reply.tray {
            *status.tray.lock().expect("Tray status lock poisoned") = Some(tray);
        }
        if updated {
            mirror.repaint();
        }
        if let Some(closed) = closed {
            return pipe.send(&Request::Closed(closed));
        }
    }
}

pub fn run_tray(
    backend: &dyn BackendClient,
    mut preferences: Preferences,
    restarting: bool,
    mut startup_error: Option<String>,
) -> Result<(), Box<dyn Error>> {
    let tray = match Tray::new() {
        Ok(tray) => tray,
        Err(error) => {
            startup_error
                .get_or_insert_with(|| crate::i18n::format("bclash.desktop.tray_init", &[&error]));
            crate::frontend::WindowState::default().show(
                backend,
                &mut preferences,
                None,
                startup_error,
            )?;
            return Ok(());
        }
    };
    if let Err(error) = tray.set_enabled(preferences.values.uses_tray()) {
        startup_error.get_or_insert(error.to_string());
    }
    let mut window = WindowState::default();
    let mut settings = preferences.values.clone();
    let mut waiting =
        settings.start_hidden && !restarting && startup_error.is_none() && tray.is_enabled();
    let mut first = true;
    loop {
        if waiting && !tray.wait_for_open()? {
            return Ok(());
        }
        let window_error = startup_error
            .take()
            .or_else(|| tray.take_error().map(|error| error.to_string()));
        let init = Bootstrap {
            directory: backend.paths().config_dir.clone().into_os_string(),
            window: std::mem::take(&mut window),
            settings: settings.clone(),
            startup_error: window_error,
        };
        if !first {
            // 窗口重开时不重放陈旧提示。
            let _ = backend.take_notices();
        }
        let closed = run_child(backend, &tray, init);
        first = false;
        if tray.exit_requested() {
            return Ok(());
        }
        let closed = match closed {
            Ok(Some(closed)) => closed,
            Ok(None) => return Ok(()),
            Err(error) if tray.is_enabled() => {
                startup_error = Some(crate::i18n::format(
                    "bclash.desktop.window_failed",
                    &[&error],
                ));
                waiting = true;
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        if !closed.to_tray || !tray.is_enabled() {
            return Ok(());
        }
        window = closed.window;
        settings = closed.settings;
        waiting = true;
    }
}

enum TrayEvent {
    Window(usize),
    Enabled(bool, mpsc::SyncSender<TrayResult>),
    Closed(io::Result<Box<Closed>>),
}

fn run_child(
    backend: &dyn BackendClient,
    tray: &Tray,
    init: Bootstrap,
) -> io::Result<Option<Box<Closed>>> {
    let mut child = ProcessCommand::new(std::env::current_exe()?)
        .arg(WINDOW_CHILD_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let process = child.id();
    unsafe { AllowSetForegroundWindow(process) };
    let mut pipe = Pipe::new(
        child.stdout.take().expect("Window stdout is piped"),
        child.stdin.take().expect("Window stdin is piped"),
    );
    let handle = tray.wake_handle();
    let tray_error = Mutex::new(None);
    thread::scope(|scope| {
        let (events, incoming) = mpsc::channel();
        let tray_error = &tray_error;
        scope.spawn(move || {
            let closed = panic::catch_unwind(AssertUnwindSafe(|| {
                serve_child(&mut pipe, backend, &events, tray_error, handle, init)
            }))
            .unwrap_or_else(|_| Err(io::Error::other("Window bridge panicked")));
            let _ = events.send(TrayEvent::Closed(closed));
            wake(handle);
        });
        let result = dispatch_child(tray, process, &incoming, tray_error);
        drop(incoming);
        tray.detach();
        if !matches!(result, Ok(Some(_))) {
            let _ = child.kill();
        }
        let status = child.wait()?;
        if !status.success() && matches!(result, Ok(Some(_))) {
            return Err(io::Error::other(format!("Window process exited: {status}")));
        }
        result
    })
}

fn dispatch_child(
    tray: &Tray,
    process: u32,
    incoming: &mpsc::Receiver<TrayEvent>,
    tray_error: &Mutex<Option<TrayResult>>,
) -> io::Result<Option<Box<Closed>>> {
    loop {
        for event in incoming.try_iter() {
            match event {
                TrayEvent::Window(handle) => tray.attach(handle, process),
                TrayEvent::Enabled(enabled, reply) => {
                    let error = tray
                        .set_enabled(enabled)
                        .err()
                        .map(|error| error.to_string());
                    let _ = reply.send(TrayResult { error });
                }
                TrayEvent::Closed(result) => return result.map(Some),
            }
        }
        if !tray.dispatch()? {
            return Ok(None);
        }
        if let Some(error) = tray.take_error() {
            *tray_error.lock().expect("Tray error lock poisoned") = Some(TrayResult {
                error: Some(error.to_string()),
            });
        }
    }
}

fn serve_child<R: Read, W: Write>(
    pipe: &mut Pipe<R, W>,
    backend: &dyn BackendClient,
    events: &mpsc::Sender<TrayEvent>,
    tray_error: &Mutex<Option<TrayResult>>,
    handle: usize,
    init: Bootstrap,
) -> io::Result<Box<Closed>> {
    pipe.send(&init)?;
    let mut page = Page::default();
    let mut sent = None;
    loop {
        let exchange = match pipe.read::<Request>()? {
            Request::Closed(closed) => return Ok(closed),
            Request::Exchange(exchange) => exchange,
        };
        let tray_result = tray_error.lock().expect("Tray error lock poisoned").take();
        for change in exchange.changes {
            match change {
                Change::Window(window) => {
                    events
                        .send(TrayEvent::Window(window))
                        .map_err(io::Error::other)?;
                    wake(handle);
                }
                Change::Tray(enabled) => {
                    let (sender, reply) = mpsc::sync_channel(1);
                    events
                        .send(TrayEvent::Enabled(enabled, sender))
                        .map_err(io::Error::other)?;
                    wake(handle);
                    let _ = reply.recv().map_err(io::Error::other)?;
                }
                Change::Page(_) => {}
            }
        }
        for command in exchange.commands {
            let _ = backend.send(command);
        }
        let previous_page = page;
        page = exchange.page;
        let data = backend.state();
        let sequence = data.sequence;
        let changed = sent != Some(sequence) || previous_page != page;
        let notices = backend.take_notices();
        pipe.encode(&Reply {
            state: changed.then_some(StateView(&data, page)),
            notices,
            tray: tray_result,
        })?;
        drop(data);
        pipe.flush()?;
        sent = Some(sequence);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{
        backend::{Selection, TestScope},
        domain::{
            Catalog, Connections, CoreStatus, GeoConfig, GeoFile, GeoFileStatus, GeoResources,
            IpPurity, ProxyProvidersResponse, RoutingMode, TestProgress,
        },
        settings::{GithubProxy, IpPuritySite},
    };

    #[test]
    fn page_views_decode_into_backend_state() {
        let mut state = BackendState {
            sequence: 9,
            session: 3,
            core: CoreStatus::Running,
            endpoint: Some("http://127.0.0.1:9090/".into()),
            ..BackendState::default()
        };
        state.routing_mode.update(Ok(RoutingMode::Rule));
        state.proxies.update(Ok(Catalog {
            proxies: BTreeMap::new(),
        }));
        let providers: ProxyProvidersResponse = serde_json::from_str(
            r#"{
                "providers": {
                    "sub": {
                        "vehicleType": "HTTP",
                        "updatedAt": "2024-01-01T00:00:00Z",
                        "testUrl": "https://www.gstatic.com/generate_204",
                        "proxies": [{
                            "name": "node",
                            "type": "Shadowsocks",
                            "now": "",
                            "fixed": "",
                            "hidden": false,
                            "alive": true,
                            "history": [],
                            "testUrl": "",
                            "extra": {}
                        }],
                        "subscriptionInfo": {"Upload": 1, "Download": 2, "Total": 10}
                    }
                }
            }"#,
        )
        .unwrap();
        state.proxy_providers.update(Ok(providers.into()));
        state.geo.update(Ok(GeoResources {
            config: GeoConfig {
                geo_auto_update: Some(true),
                geo_update_interval: Some(24),
                geodata_mode: Some(true),
            },
            files: Ok([
                GeoFile {
                    label: "GEOSITE".into(),
                    name: "GeoSite.dat".into(),
                    status: GeoFileStatus::Present(Some(std::time::SystemTime::now())),
                },
                GeoFile {
                    label: "GEOIP".into(),
                    name: "GeoIP.dat".into(),
                    status: GeoFileStatus::Missing,
                },
                GeoFile {
                    label: "ASN".into(),
                    name: "ASN.mmdb".into(),
                    status: GeoFileStatus::Unavailable,
                },
            ]),
        }));
        state.connections.update(Ok(Connections {
            upload_total: 0,
            download_total: 0,
            connections: Vec::new(),
        }));
        state.traffic.update(Ok(Default::default()));
        state.logs.update(Ok(Default::default()));
        state.traffic_history.update(Ok(Default::default()));
        state.testing = Some(TestProgress {
            total: 2,
            done: 1,
            available: 1,
        });
        state.tested.insert("node".into(), 120);
        state.ip_purity_testing = Some(TestProgress::default());
        state
            .ip_purity
            .entry(IpPuritySite::Ippure)
            .or_default()
            .insert(
                "node".into(),
                IpPurity {
                    ip: "192.0.2.1".parse().unwrap(),
                    risk: Some(25),
                    tested_at: 1_765_000_000,
                },
            );

        for page in [
            Page::Proxies,
            Page::Rules,
            Page::Resources,
            Page::Logs,
            Page::Connections,
            Page::Traffic,
            Page::Options,
        ] {
            let bytes = serde_json::to_vec(&StateView(&state, page)).unwrap();
            let decoded: BackendState = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(decoded.sequence, state.sequence);
            assert_eq!(decoded.session, state.session);
            assert!(matches!(decoded.core, CoreStatus::Running));
            assert_eq!(decoded.routing_mode.value, Some(RoutingMode::Rule));
            assert!(decoded.testing.is_some());
            assert_eq!(decoded.ip_purity_testing.is_some(), page == Page::Proxies);
            let provider = decoded
                .proxy_providers
                .value
                .as_ref()
                .and_then(|providers| providers.get("node"));
            match page {
                Page::Proxies => {
                    assert!(decoded.proxies.value.is_some());
                    assert_eq!(decoded.tested.get("node"), Some(&120));
                    assert_eq!(
                        decoded.ip_purity[&IpPuritySite::Ippure]["node"].risk,
                        Some(25)
                    );
                    assert_eq!(
                        decoded.ip_purity[&IpPuritySite::Ippure]["node"].tested_at,
                        1_765_000_000
                    );
                    assert!(provider.is_some());
                }
                Page::Resources => {
                    assert!(decoded.proxies.value.is_none());
                    assert!(provider.is_some());
                    let geo = decoded.geo.value.as_ref().expect("geo resources");
                    let files = geo.files.as_ref().expect("geo files");
                    assert!(matches!(&files[0].status, GeoFileStatus::Present(Some(_))));
                    assert!(matches!(&files[1].status, GeoFileStatus::Missing));
                    assert!(matches!(&files[2].status, GeoFileStatus::Unavailable));
                }
                _ => {
                    assert!(decoded.proxies.value.is_none());
                    assert!(decoded.proxy_providers.value.is_none());
                    assert!(decoded.tested.is_empty());
                }
            }
        }
    }

    #[test]
    fn commands_round_trip() {
        let commands = vec![
            Command::Start,
            Command::Stop,
            Command::Download,
            Command::Select(Selection::Choose {
                group: "G".into(),
                member: "M".into(),
            }),
            Command::Select(Selection::Automatic { group: "G".into() }),
            Command::SwitchMode(RoutingMode::Global),
            Command::SpeedTest(TestScope::Selected {
                group: "G".into(),
                member: "M".into(),
            }),
            Command::SpeedTest(TestScope::All),
            Command::IpPureTest {
                scope: TestScope::All,
                site: IpPuritySite::Ping0,
            },
            Command::ClearLogs,
            Command::SetGithubProxy(GithubProxy::ProxyCc),
        ];
        let bytes = serde_json::to_vec(&commands).unwrap();
        let decoded: Vec<Command> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded.len(), commands.len());
        assert!(decoded.iter().any(|command| matches!(
            command,
            Command::SpeedTest(TestScope::Selected { group, member }) if group == "G" && member == "M"
        )));
        assert!(
            decoded
                .iter()
                .any(|command| matches!(command, Command::SpeedTest(TestScope::All)))
        );
        assert!(decoded.iter().any(|command| matches!(
            command,
            Command::IpPureTest {
                scope: TestScope::All,
                site: IpPuritySite::Ping0,
            }
        )));
    }
}
