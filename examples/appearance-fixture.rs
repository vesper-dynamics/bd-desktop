//! Choose a wallpaper through the shared settings, inside a sealed test only.
use bd_theme::settings::{ThemeStore, Wallpaper, WallpaperCandidate};
use std::path::{Path, PathBuf};

fn main() {
    let sealed = Path::new("/tmp/bd-testkit");
    let path = PathBuf::from(std::env::args_os().nth(1).expect("name an image"));
    let config = PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").unwrap());
    assert!(path.starts_with(sealed) && config.starts_with(sealed));
    let (width, height) = image::image_dimensions(&path).unwrap();
    let (candidate, _) = WallpaperCandidate::read(&path).unwrap();
    let wallpaper = Wallpaper::Image(candidate.with_dimensions(width, height).unwrap());
    let store = ThemeStore::user().unwrap();
    store
        .write_wallpaper(store.read_wallpaper().unwrap().as_ref(), &wallpaper)
        .unwrap();
}
