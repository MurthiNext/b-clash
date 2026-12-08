use std::{
    collections::HashMap,
    fs::File,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, Weak},
    time::Duration,
};

use eframe::egui::{Color32, ColorImage, Context, Rect, TextureHandle, TextureOptions, Ui, Vec2};
use reqwest::{Client, Url};
use resvg::{tiny_skia, usvg};
use tokio::{
    runtime::Runtime,
    sync::{Semaphore, oneshot},
    task::{JoinHandle, spawn_blocking},
};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const ICON_PIXELS: u32 = 96;

fn http_client() -> Option<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .ok()
}

pub(super) struct ProxiesIcons {
    icons: HashMap<String, Icon>,
    base: PathBuf,
    runtime: Option<Runtime>,
    window: Weak<Context>,
    slots: Arc<Semaphore>,
    http: Arc<OnceLock<Option<Client>>>,
}

enum Icon {
    Loading(Load),
    Ready(Option<TextureHandle>),
}

struct Load {
    image: oneshot::Receiver<Option<ColorImage>>,
    task: JoinHandle<()>,
}

impl Drop for Load {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl ProxiesIcons {
    pub(super) fn new(base: PathBuf, window: Weak<Context>) -> Self {
        Self {
            base,
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .ok(),
            window,
            slots: Arc::new(Semaphore::new(4)),
            http: Arc::new(OnceLock::new()),
            icons: HashMap::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.icons.clear();
    }

    pub(super) fn paint(&mut self, ui: &Ui, rect: Rect, source: Option<&str>) -> bool {
        let Some(source) = source
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= MAX_BYTES)
        else {
            return false;
        };
        let Some(icon) = self.icons.get_mut(source) else {
            let Some(load) = start(
                self.runtime.as_ref(),
                self.window.clone(),
                self.base.clone(),
                self.slots.clone(),
                self.http.clone(),
                source.to_owned(),
            ) else {
                return false;
            };
            self.icons.insert(source.to_owned(), Icon::Loading(load));
            return false;
        };
        if let Icon::Loading(load) = icon {
            let image = match load.image.try_recv() {
                Ok(image) => image,
                Err(oneshot::error::TryRecvError::Empty) => return false,
                Err(oneshot::error::TryRecvError::Closed) => None,
            };
            *icon = Icon::Ready(image.map(|image| {
                ui.ctx()
                    .load_texture("proxy-group-icon", image, TextureOptions::LINEAR)
            }));
        }
        let Icon::Ready(Some(texture)) = icon else {
            return false;
        };
        let size = texture.size_vec2();
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        let dest = Rect::from_center_size(rect.center(), size * scale);
        ui.painter().image(
            texture.id(),
            dest,
            Rect::from_min_max(Vec2::ZERO.to_pos2(), Vec2::splat(1.0).to_pos2()),
            Color32::WHITE,
        );
        true
    }
}

fn start(
    runtime: Option<&Runtime>,
    window: Weak<Context>,
    base: PathBuf,
    slots: Arc<Semaphore>,
    http: Arc<OnceLock<Option<Client>>>,
    source: String,
) -> Option<Load> {
    let runtime = runtime?;
    let (send, image) = oneshot::channel();
    let task = runtime.spawn(async move {
        let Ok(_slot) = slots.acquire().await else {
            return;
        };
        let result = load(source, base, &http).await;
        if send.send(result).is_ok()
            && let Some(window) = window.upgrade()
        {
            window.request_repaint();
        }
    });
    Some(Load { image, task })
}

async fn load(
    source: String,
    base: PathBuf,
    http: &OnceLock<Option<Client>>,
) -> Option<ColorImage> {
    if let Ok(url) = Url::parse(&source)
        && matches!(url.scheme(), "http" | "https")
    {
        let client = http.get_or_init(http_client).as_ref()?;
        let bytes = download(client, url).await?;
        return spawn_blocking(move || decode(&bytes)).await.ok()?;
    }
    spawn_blocking(move || {
        let bytes = if source.starts_with("data:") {
            let url = data_url::DataUrl::process(&source).ok()?;
            if url.mime_type().type_ != "image" {
                return None;
            }
            url.decode_to_vec().ok()?.0
        } else {
            let path = if source.starts_with("file:") {
                Url::parse(&source).ok()?.to_file_path().ok()?
            } else {
                base.join(&source)
            };
            read_file(&path)?
        };
        decode(&bytes)
    })
    .await
    .ok()?
}

async fn download(client: &Client, url: Url) -> Option<Vec<u8>> {
    let mut response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    if response
        .content_length()
        .is_some_and(|len| len > MAX_BYTES as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_BYTES - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_BYTES).then_some(bytes)
}

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if reader.format().is_some() {
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        let pixels = reader
            .decode()
            .ok()?
            .thumbnail(ICON_PIXELS, ICON_PIXELS)
            .into_rgba8();
        return Some(ColorImage::from_rgba_unmultiplied(
            [pixels.width() as usize, pixels.height() as usize],
            pixels.as_raw(),
        ));
    }

    let mut options = usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = usvg::Tree::from_data(bytes, &options).ok()?;
    let size = tree.size();
    let scale = ICON_PIXELS as f32 / size.width().max(size.height());
    let width = (size.width() * scale).ceil() as u32;
    let height = (size.height() * scale).ceil() as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width.max(1), height.max(1))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(ColorImage::from_rgba_premultiplied(
        [pixmap.width() as usize, pixmap.height() as usize],
        pixmap.data(),
    ))
}
