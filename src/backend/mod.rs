mod api;
mod command;
mod config;
mod context;
mod geo;
mod install;
mod ippuretest;
mod net;
mod paths;
mod process;
mod supervisor;
mod system_proxy;
mod traffic;

pub use command::{Command, ReleasesRequest, Selection, TestScope};
pub use paths::Paths;

use std::{
    io,
    sync::{Arc, RwLockReadGuard},
};

use tokio::{runtime::Runtime, sync::mpsc, task::JoinHandle};

use crate::{
    domain::{BackendState, Notice},
    settings::GithubProxy,
};

pub(crate) use context::Context;

pub struct Backend {
    context: Context,
    commands: Option<mpsc::Sender<Command>>,
    runtime: Runtime,
    supervisor: Option<JoinHandle<()>>,
    paths: Arc<Paths>,
}

impl Backend {
    pub fn start(
        paths: Paths,
        proxy: GithubProxy,
        healthcheck_on_start: bool,
        system_proxy: bool,
    ) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let context = Context::new(proxy, healthcheck_on_start, system_proxy);
        let paths = Arc::new(paths);
        let (commands, receiver) = mpsc::channel(64);
        let supervisor = runtime.spawn(supervisor::run(paths.clone(), context.clone(), receiver));
        Ok(Self {
            context,
            commands: Some(commands),
            runtime,
            supervisor: Some(supervisor),
            paths,
        })
    }

    pub fn state(&self) -> RwLockReadGuard<'_, BackendState> {
        self.context.state()
    }

    pub fn send(&self, command: Command) -> bool {
        self.commands
            .as_ref()
            .is_some_and(|channel| channel.try_send(command).is_ok())
    }

    pub fn take_notices(&self) -> Vec<Notice> {
        self.context.take_notices()
    }

    pub fn attach_repaint(&self, repaint: impl Fn() + Send + Sync + 'static) {
        self.context.set_repaint(Arc::new(repaint));
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.commands.take();
        if let Some(supervisor) = self.supervisor.take() {
            let _ = self.runtime.block_on(supervisor);
        }
    }
}
