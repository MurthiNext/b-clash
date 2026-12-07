use std::{
    error::Error,
    ffi::OsString,
    io::{self, BufRead, BufReader, Read, Write},
    panic::{self, AssertUnwindSafe},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned, ser::SerializeMap};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::{
    client::{Selection, TestRequest},
    core::{Action, Commands, Managed, Paths},
    i18n,
    model::{Dashboard, LogLevel, RoutingMode, ToastKind},
    settings::{GithubProxy, Preferences, Settings},
    ui::{Page, WindowState},
};

use super::tray::{Tray, wake};

pub const WINDOW_CHILD_ARG: &str = "--window-child";
const REFRESH: Duration = Duration::from_millis(200);

#[derive(Serialize, Deserialize)]
struct Bootstrap {
    directory: OsString,
    window: WindowState,
    settings: Settings,
    startup_error: Option<String>,
}

#[derive(Serialize, Deserialize)]
enum Change {
    Window(usize),
    Page(Page),
    Tray(bool),
    Filter(Option<LogLevel>),
    ClearLogs,
    ClearSwitchError,
}

#[derive(Serialize, Deserialize)]
struct Exchange {
    changes: Vec<Change>,
    action: Option<Action>,
    selection: Option<Selection>,
    mode: Option<RoutingMode>,
    test: bool,
    proxy: GithubProxy,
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
    dashboard: Option<DashboardView<'a>>,
    tray: Option<TrayResult>,
}

#[derive(Deserialize)]
struct Received {
    dashboard: Option<Dashboard>,
    tray: Option<TrayResult>,
}

#[derive(Serialize, Deserialize)]
struct TrayResult {
    error: Option<String>,
}

struct DashboardView<'a>(&'a Dashboard, Page);

impl Serialize for DashboardView<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let data = self.0;
        let mut map = serializer.serialize_map(None)?;
        macro_rules! fields {
            ($($field:ident),* $(,)?) => {
                $(map.serialize_entry(stringify!($field), &data.$field)?;)*
            };
        }
        fields!(
            core,
            revision,
            owns_instance,
            endpoint,
            version,
            routing_mode,
            changing_mode,
            mode_error,
            log_level,
            log_filter,
            toasts,
        );
        match self.1 {
            Page::Proxies => {
                fields!(
                    proxy_groups,
                    proxies,
                    proxy_providers,
                    switching,
                    switch_result,
                    tested,
                    testing,
                    test_error,
                );
            }
            Page::Resources => {
                fields!(
                    proxy_providers,
                    rule_providers,
                    geo,
                    proxy_update_intervals,
                    rule_update_intervals,
                );
            }
            Page::Rules => {
                fields!(rules);
            }
            Page::Logs => {
                fields!(logs);
            }
            Page::Connections => {
                fields!(connections, traffic);
            }
            Page::Traffic => {
                fields!(traffic_history);
            }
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

    pub fn filter(&self, filter: Option<LogLevel>) {
        self.send(Change::Filter(filter));
    }

    pub fn clear_logs(&self) {
        self.send(Change::ClearLogs);
    }

    pub fn clear_switch_error(&self) {
        self.send(Change::ClearSwitchError);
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

pub fn run_window_child() -> Result<(), Box<dyn Error>> {
    let mut pipe = Pipe::new(io::stdin(), io::stdout());
    let init: Bootstrap = pipe.read()?;
    let paths = Paths::new(init.directory.into(), false);
    let mut preferences = Preferences::load(paths.config_dir.join("settings.json"));
    preferences.values = init.settings;
    let (managed, mut commands) = Managed::channels(paths, preferences.values.github_proxy)?;
    let mut window = init.window;
    let (events, incoming) = mpsc::channel();
    let status = Arc::new(WindowStatus::default());
    let host = WindowHost {
        events,
        status: status.clone(),
    };
    let service = &managed;
    thread::scope(|scope| -> Result<(), Box<dyn Error>> {
        let bridge = scope.spawn(move || {
            let result = exchange_window(&mut pipe, &incoming, service, &mut commands, &status);
            if result.is_err() {
                status.disconnected.store(true, Ordering::Relaxed);
                service.source.repaint();
            }
            result
        });
        let shown = window.show(&managed, &mut preferences, Some(&host), init.startup_error);
        if let Ok(to_tray) = &shown {
            let _ = host.events.send(WindowEvent::Closed(Box::new(Closed {
                window,
                settings: preferences.values,
                to_tray: *to_tray,
            })));
        }
        drop(host);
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
    managed: &Managed,
    commands: &mut Commands,
    status: &WindowStatus,
) -> io::Result<()> {
    loop {
        let first = match incoming.recv_timeout(REFRESH) {
            Ok(event) => Some(event),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let mut changes = Vec::new();
        let mut closed = None;
        for event in first.into_iter().chain(incoming.try_iter()) {
            match event {
                WindowEvent::Changed(change) => changes.push(change),
                WindowEvent::Closed(value) => closed = Some(value),
            }
        }
        pipe.send(&Request::Exchange(Exchange {
            changes,
            action: commands.actions.try_recv().ok(),
            selection: commands.selections.try_recv().ok(),
            mode: commands.modes.try_recv().ok(),
            test: commands.tests.try_recv().is_ok(),
            proxy: managed.github_proxy(),
        }))?;
        let reply: Received = pipe.read()?;
        if let Some(closed) = closed {
            return pipe.send(&Request::Closed(closed));
        }
        let updated = reply.dashboard.is_some() || reply.tray.is_some();
        if let Some(mut next) = reply.dashboard {
            let mut current = managed.dashboard.lock().expect("Dashboard lock poisoned");
            for toast in &mut next.toasts {
                if let Some(previous) = current.toasts.iter().find(|item| item.id == toast.id) {
                    toast.shown_y = previous.shown_y;
                }
            }
            *current = next;
        }
        if let Some(tray) = reply.tray {
            *status.tray.lock().expect("Tray status lock poisoned") = Some(tray);
        }
        if updated {
            managed.source.repaint();
        }
    }
}

pub fn run_tray(
    managed: &Managed,
    mut preferences: Preferences,
    restarting: bool,
    mut startup_error: Option<String>,
) -> Result<(), Box<dyn Error>> {
    let tray = match Tray::new() {
        Ok(tray) => tray,
        Err(error) => {
            startup_error
                .get_or_insert_with(|| i18n::format("bclash.desktop.tray_init", &[&error]));
            WindowState::default().show(managed, &mut preferences, None, startup_error)?;
            return Ok(());
        }
    };
    if let Err(error) = tray.set_enabled(preferences.values.uses_tray()) {
        startup_error.get_or_insert_with(|| error.to_string());
    }
    let mut window = WindowState::default();
    let mut settings = preferences.values;
    let mut waiting =
        settings.start_hidden && !restarting && startup_error.is_none() && tray.is_enabled();
    loop {
        if waiting && !tray.wait_for_open()? {
            return Ok(());
        }
        let window_error = startup_error
            .take()
            .or_else(|| tray.take_error().map(|error| error.to_string()));
        let init = Bootstrap {
            directory: managed.paths.config_dir.clone().into_os_string(),
            window: std::mem::take(&mut window),
            settings: settings.clone(),
            startup_error: window_error,
        };
        let closed = run_child(managed, &tray, init);
        if tray.exit_requested() {
            return Ok(());
        }
        let closed = match closed {
            Ok(Some(closed)) => closed,
            Ok(None) => return Ok(()),
            Err(error) if tray.is_enabled() => {
                startup_error = Some(i18n::format("bclash.desktop.window_failed", &[&error]));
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

fn run_child(managed: &Managed, tray: &Tray, init: Bootstrap) -> io::Result<Option<Box<Closed>>> {
    let mut child = Command::new(std::env::current_exe()?)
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
                serve_child(&mut pipe, managed, &events, tray_error, handle, init)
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
    managed: &Managed,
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
        let initial_page = page;
        let mut tray_result = tray_error.lock().expect("Tray error lock poisoned").take();
        for change in exchange.changes {
            match change {
                Change::Window(window) => {
                    events
                        .send(TrayEvent::Window(window))
                        .map_err(io::Error::other)?;
                    wake(handle);
                }
                Change::Page(new_page) => page = new_page,
                Change::Tray(enabled) => {
                    let (sender, reply) = mpsc::sync_channel(1);
                    events
                        .send(TrayEvent::Enabled(enabled, sender))
                        .map_err(io::Error::other)?;
                    wake(handle);
                    tray_result = Some(reply.recv().map_err(io::Error::other)?);
                }
                Change::Filter(filter) => managed.source.update(|data| data.log_filter = filter),
                Change::ClearLogs => managed.source.update(|data| {
                    if let Some(logs) = &mut data.logs.value {
                        logs.clear();
                    }
                }),
                Change::ClearSwitchError => managed.source.update(|data| data.switch_result = None),
            }
        }
        managed.set_github_proxy(exchange.proxy);
        apply_commands(
            managed,
            exchange.action,
            exchange.selection,
            exchange.mode,
            exchange.test,
        );
        let sequence = managed.source.updates.load(Ordering::Relaxed);
        let data = managed.dashboard.lock().expect("Dashboard lock poisoned");
        let changed = sent != Some(sequence) || initial_page != page;
        pipe.encode(&Reply {
            dashboard: changed.then_some(DashboardView(&data, page)),
            tray: tray_result,
        })?;
        drop(data);
        pipe.flush()?;
        sent = Some(sequence);
    }
}

fn apply_commands(
    managed: &Managed,
    action: Option<Action>,
    selection: Option<Selection>,
    mode: Option<RoutingMode>,
    test: bool,
) {
    if let Some(action) = action
        && !managed.request(action)
    {
        managed
            .source
            .notify(ToastKind::Error, i18n::get("bclash.core.busy"));
    }
    if selection.is_none() && mode.is_none() && !test {
        return;
    }
    managed.source.update(|data| {
        if let Some(selection) = selection {
            if !data.switching && managed.select.try_send(selection).is_ok() {
                data.switching = true;
                data.switch_result = None;
            } else {
                data.switch_result = Some(Err(i18n::get("bclash.proxies.request_failed").into()));
            }
        }
        if let Some(mode) = mode {
            if !data.changing_mode && managed.mode.try_send(mode).is_ok() {
                data.changing_mode = true;
                data.mode_error = None;
            } else {
                data.mode_error = Some(i18n::get("bclash.mode.request_failed").into());
            }
        }
        if test {
            if data.testing.is_none() && managed.test.try_send(TestRequest).is_ok() {
                data.test_error = None;
                data.testing = Some(Default::default());
            } else {
                data.test_error = Some(i18n::get("bclash.proxies.test_request_failed").into());
            }
        }
    });
}