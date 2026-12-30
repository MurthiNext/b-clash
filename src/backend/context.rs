use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Mutex, RwLock, RwLockReadGuard,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
};

use tokio::sync::Mutex as AsyncMutex;

use crate::{
    domain::{BackendState, Notice, NoticeKind},
    settings::GithubProxy,
};

pub(crate) type Repaint = Arc<dyn Fn() + Send + Sync>;

const NOTICE_LIMIT: usize = 32;

pub(crate) struct TagCommitCache {
    pub commits: BTreeMap<String, String>,
    pub next_page: u32,
    pub has_more: bool,
}

impl Default for TagCommitCache {
    fn default() -> Self {
        Self {
            commits: BTreeMap::new(),
            next_page: 1,
            has_more: true,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Context {
    state: Arc<RwLock<BackendState>>,
    notices: Arc<Mutex<VecDeque<Notice>>>,
    repaint: Arc<Mutex<Option<Repaint>>>,
    github_proxy: Arc<AtomicU8>,
    healthcheck_on_start: Arc<AtomicBool>,
    releases_generation: Arc<AtomicU64>,
    tag_commits: Arc<AsyncMutex<TagCommitCache>>,
}

impl Context {
    pub fn new(proxy: GithubProxy, healthcheck_on_start: bool, system_proxy: bool) -> Self {
        let mut state = BackendState::default();
        state.system_proxy.desired = system_proxy;
        Self {
            state: Arc::new(RwLock::new(state)),
            notices: Arc::new(Mutex::new(VecDeque::new())),
            repaint: Arc::new(Mutex::new(None)),
            github_proxy: Arc::new(AtomicU8::new(proxy.code())),
            healthcheck_on_start: Arc::new(AtomicBool::new(healthcheck_on_start)),
            releases_generation: Arc::new(AtomicU64::new(0)),
            tag_commits: Arc::new(AsyncMutex::new(TagCommitCache::default())),
        }
    }

    pub fn update(&self, update: impl FnOnce(&mut BackendState)) {
        {
            let mut state = self.state.write().expect("Backend state lock poisoned");
            update(&mut state);
            state.sequence = state.sequence.wrapping_add(1);
        }
        self.repaint();
    }

    pub fn state(&self) -> RwLockReadGuard<'_, BackendState> {
        self.state.read().expect("Backend state lock poisoned")
    }

    pub fn clear_logs(&self) {
        self.update(|state| {
            if let Some(logs) = &mut state.logs.value {
                logs.clear();
            }
        });
    }

    pub fn notify(&self, kind: NoticeKind, text: impl Into<String>) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let notice = Notice {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            kind,
            text: text.into(),
        };
        {
            let mut notices = self.notices.lock().expect("Notice lock poisoned");
            if notices.len() >= NOTICE_LIMIT {
                notices.pop_front();
            }
            notices.push_back(notice);
        }
        self.repaint();
    }

    pub fn take_notices(&self) -> Vec<Notice> {
        self.notices
            .lock()
            .expect("Notice lock poisoned")
            .drain(..)
            .collect()
    }

    pub fn set_repaint(&self, repaint: Repaint) {
        *self.repaint.lock().expect("Repaint lock poisoned") = Some(repaint);
    }

    pub fn github_proxy(&self) -> GithubProxy {
        GithubProxy::from_code(self.github_proxy.load(Ordering::Relaxed))
    }

    pub fn set_github_proxy(&self, proxy: GithubProxy) {
        self.github_proxy.store(proxy.code(), Ordering::Relaxed);
    }

    pub fn healthcheck_on_start(&self) -> bool {
        self.healthcheck_on_start.load(Ordering::Relaxed)
    }

    pub fn set_healthcheck_on_start(&self, enabled: bool) {
        self.healthcheck_on_start.store(enabled, Ordering::Relaxed);
    }

    pub fn next_releases_generation(&self) -> u64 {
        self.releases_generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn releases_generation(&self) -> u64 {
        self.releases_generation.load(Ordering::Relaxed)
    }

    pub fn tag_commits(&self) -> &Arc<AsyncMutex<TagCommitCache>> {
        &self.tag_commits
    }

    fn repaint(&self) {
        let repaint = self.repaint.lock().expect("Repaint lock poisoned").clone();
        if let Some(repaint) = repaint {
            repaint();
        }
    }
}
