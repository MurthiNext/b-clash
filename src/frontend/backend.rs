use std::sync::{Arc, RwLockReadGuard};

use eframe::egui;

use crate::{
    backend::{Backend, Command, Paths},
    domain::{BackendState, Notice},
};

pub trait BackendClient: Send + Sync {
    fn state(&self) -> RwLockReadGuard<'_, BackendState>;
    fn send(&self, command: Command) -> bool;
    fn take_notices(&self) -> Vec<Notice>;
    fn attach(&self, ctx: &egui::Context) -> Arc<egui::Context>;
    fn paths(&self) -> &Paths;
}

pub struct LocalBackend {
    backend: Arc<Backend>,
}

impl LocalBackend {
    pub fn new(backend: Arc<Backend>) -> Self {
        Self { backend }
    }
}

impl BackendClient for LocalBackend {
    fn state(&self) -> RwLockReadGuard<'_, BackendState> {
        self.backend.state()
    }

    fn send(&self, command: Command) -> bool {
        self.backend.send(command)
    }

    fn take_notices(&self) -> Vec<Notice> {
        self.backend.take_notices()
    }

    fn attach(&self, ctx: &egui::Context) -> Arc<egui::Context> {
        let ctx = Arc::new(ctx.clone());
        let weak = Arc::downgrade(&ctx);
        self.backend.attach_repaint(move || {
            if let Some(ctx) = weak.upgrade() {
                ctx.request_repaint();
            }
        });
        ctx
    }

    fn paths(&self) -> &Paths {
        self.backend.paths()
    }
}
