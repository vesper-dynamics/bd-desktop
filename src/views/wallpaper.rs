//! Passive wallpaper layer: a built-in default or explicitly recorded image.
//! Decode away from the UI; never scan directories or change host background.
use bd_gui::ui::{App, Context, RenderImage, Window, div, img, prelude::*, px};
use bd_gui::{DesktopRole, DesktopSurface, Role, color};
use bd_theme::settings::{
    MAX_WALLPAPER_BYTES, MAX_WALLPAPER_DIMENSION, MAX_WALLPAPER_PIXELS, ThemeStore, Wallpaper,
    WallpaperFile,
};
use image::{DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, imageops::FilterType};
use std::{io::Cursor, sync::Arc, time::Duration};

const DRAW_EDGE: u32 = 4096;

#[derive(Clone)]
struct Art {
    image: Arc<RenderImage>,
    backdrop: Arc<RenderImage>,
}

fn dimensions_ok(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= MAX_WALLPAPER_DIMENSION
        && height <= MAX_WALLPAPER_DIMENSION
        && u64::from(width) * u64::from(height) <= MAX_WALLPAPER_PIXELS
}
fn render_image(image: DynamicImage) -> Arc<RenderImage> {
    let mut image = image.into_rgba8();
    // GPUI's decoded image interface expects BGRA.
    for pixel in image.as_mut().as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(smallvec::smallvec![Frame::new(image)]))
}
fn decode(bytes: &[u8], expected: (u32, u32)) -> Option<Art> {
    if bytes.len() as u64 > MAX_WALLPAPER_BYTES || !dimensions_ok(expected.0, expected.1) {
        return None;
    }
    let format = image::guess_format(bytes).ok()?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP
    ) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_WALLPAPER_DIMENSION);
    limits.max_image_height = Some(MAX_WALLPAPER_DIMENSION);
    limits.max_alloc = Some(192 * 1024 * 1024);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    if decoder.dimensions() != expected {
        return None;
    }
    let image = DynamicImage::from_decoder(decoder).ok()?;
    // Bound the retained GPU textures. The original aspect is unchanged.
    let image = if image.width() > DRAW_EDGE || image.height() > DRAW_EDGE {
        image.resize(DRAW_EDGE, DRAW_EDGE, FilterType::Triangle)
    } else {
        image
    };
    // A small blurred cover fills the margins of a contained photograph,
    // without stretching or cropping the sharp wallpaper itself.
    let backdrop = image.resize(320, 320, FilterType::Triangle).blur(9.0);
    Some(Art {
        image: render_image(image),
        backdrop: render_image(backdrop),
    })
}
fn load(file: &WallpaperFile) -> Option<Art> {
    let art = decode(&file.read_verified().ok()?, (file.width(), file.height()))?;
    // A replaced file while the decoder was busy must not be published.
    file.verify_identity().ok()?;
    Some(art)
}

fn load_default() -> Option<Art> {
    decode(
        bd_theme::DEFAULT_WALLPAPER_PNG,
        bd_theme::DEFAULT_WALLPAPER_DIMENSIONS,
    )
}

/// Polling reload state is worker-owned, so a slow or corrupt file cannot
/// synchronously block the UI. Changes to the setting replace the previous art;
/// invalid/revoked data falls back to the themed default.
#[derive(Default)]
struct Poller {
    initialized: bool,
    observed: Option<Wallpaper>,
    art: Option<Art>,
    custom_active: bool,
}
impl Poller {
    fn poll(&mut self, store: &ThemeStore) -> bool {
        let choice = store.read_wallpaper().ok().flatten();
        if !self.initialized || choice != self.observed {
            self.initialized = true;
            self.observed = choice;
            let custom = match &self.observed {
                Some(Wallpaper::Image(file)) => load(file),
                _ => None,
            };
            self.custom_active = custom.is_some();
            self.art = custom.or_else(load_default);
            if store.read_wallpaper().ok().flatten() != self.observed {
                // A newer explicit selection arrived during decode. Keep the
                // previous observation so the next tick loads the newest one.
                self.art = None;
                self.initialized = false;
                self.custom_active = false;
            }
            return true;
        }
        if let Some(Wallpaper::Image(file)) = &self.observed
            && self.custom_active
            && file.verify_identity().is_err()
        {
            self.custom_active = false;
            self.art = load_default();
            return true;
        }
        false
    }
}
struct Background {
    art: Option<Art>,
    ready: bool,
}
impl Background {
    fn new(cx: &mut Context<Self>) -> Self {
        if let Some(store) = ThemeStore::user() {
            cx.spawn(async move |weak, cx| {
                let mut worker = Poller::default();
                loop {
                    let (next, changed) = cx
                        .background_executor()
                        .spawn({
                            let store = store.clone();
                            async move {
                                let changed = worker.poll(&store);
                                (worker, changed)
                            }
                        })
                        .await;
                    worker = next;
                    let result = weak.update(cx, |view, cx| {
                        if changed {
                            if let Some(old) = view.art.take() {
                                cx.drop_image(old.image, None);
                                cx.drop_image(old.backdrop, None);
                            }
                            view.art = worker.art.clone();
                            view.ready = true;
                        }
                        // Also repaint a live theme change in the fallback.
                        cx.notify();
                    });
                    if result.is_err() {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(1250))
                        .await;
                }
            })
            .detach();
        }
        Self {
            art: None,
            ready: false,
        }
    }
}
impl bd_gui::ui::Render for Background {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(bd_gui::canvas_bg())
            .when_some(self.art.as_ref(), |root, art| {
                root.child(
                    img(art.backdrop.clone())
                        .absolute()
                        .size_full()
                        .object_fit(bd_gui::ui::ObjectFit::Cover),
                )
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .bg(bd_gui::ui::rgba(0x00000066)),
                )
                .child(
                    img(art.image.clone())
                        .absolute()
                        .size_full()
                        .object_fit(bd_gui::ui::ObjectFit::Contain),
                )
            })
            .when(self.ready && self.art.is_none(), |root| {
                root.flex()
                    .items_center()
                    .justify_center()
                    .text_color(color(Role::Accent))
                    .text_size(px(38.))
                    .child("Baby Dragon")
            })
    }
}

/// Open a passive Baby Dragon wallpaper layer on the explicitly selected
/// cooperating display. No application window or host wallpaper fallback.
pub fn open_wallpaper(cx: &mut App) {
    if !crate::live_tasks::nested_display_selected() {
        return;
    }
    let options = DesktopSurface::try_new("org.babydragon.wallpaper", DesktopRole::Background)
        .unwrap()
        .options(None)
        .unwrap();
    let opening = cx.open_window(options, |window, cx| {
        bd_gui::runtime::set_pass_through(window, true);
        cx.new(Background::new)
    });
    cx.spawn(async move |_cx| {
        if opening.await.is_err() {
            eprintln!("Baby Dragon wallpaper unavailable");
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_review_reload_revocation_and_reset() {
        use bd_theme::settings::WallpaperCandidate;
        let folder = tempfile::tempdir().unwrap();
        let image = folder.path().join("fixture.png");
        let store = ThemeStore::at(folder.path().join("settings.json"));
        DynamicImage::new_rgba8(32, 16).save(&image).unwrap();
        let (candidate, _) = WallpaperCandidate::read(&image).unwrap();
        let choice = Wallpaper::Image(candidate.with_dimensions(32, 16).unwrap());
        let mut poller = Poller::default();
        assert!(poller.poll(&store));
        let builtin = poller.art.as_ref().unwrap().image.size(0);
        assert_eq!((builtin.width.0, builtin.height.0), (3840, 2160));
        assert!(!poller.custom_active);
        assert!(!poller.poll(&store));
        assert!(!store.path().exists());
        store.write_wallpaper(None, &choice).unwrap();
        assert!(poller.poll(&store));
        let custom = poller.art.as_ref().unwrap().image.size(0);
        assert_eq!((custom.width.0, custom.height.0), (32, 16));
        assert!(poller.custom_active);
        assert!(!poller.poll(&store));
        std::fs::write(&image, b"changed without explicit approval").unwrap();
        assert!(poller.poll(&store));
        assert_eq!(poller.art.as_ref().unwrap().image.size(0), builtin);
        assert!(!poller.custom_active);
        assert!(!poller.poll(&store));
        store
            .write_wallpaper(Some(&choice), &Wallpaper::Default)
            .unwrap();
        assert!(poller.poll(&store));
        assert_eq!(poller.art.as_ref().unwrap().image.size(0), builtin);
        assert!(!poller.custom_active);
    }
    #[test]
    fn bounded_decode_rejects_unknown_and_mismatched_dimensions() {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(64, 32)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        assert!(decode(bytes.get_ref(), (64, 32)).is_some());
        assert!(decode(bytes.get_ref(), (32, 64)).is_none());
        assert!(decode(bytes.get_ref(), (8192, 8192)).is_none());
        assert!(decode(b"not an image", (64, 32)).is_none());
    }
}
