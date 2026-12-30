//! Disposable wallpaper settings and captured pixels; never use real images.
use bd_theme::settings::{ThemeStore, Wallpaper, WallpaperCandidate};
use image::{Rgb, RgbImage};
use std::path::{Path, PathBuf};
fn main() {
    let root = PathBuf::from(std::env::var_os("TMPROOT").unwrap());
    assert!(
        root.to_string_lossy()
            .starts_with("/tmp/bd-appearance-smoke.")
            || root
                .to_string_lossy()
                .starts_with("/tmp/bd-daily-driver-smoke.")
    );
    assert_eq!(
        std::env::var("BD_APPEARANCE_SMOKE").as_deref(),
        Ok("private")
    );
    assert_eq!(
        PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").unwrap()),
        root.join("config")
    );
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [action, file] if action == "set-file" => {
            let path = PathBuf::from(file);
            assert!(path.starts_with(&root));
            let dims = image::image_dimensions(&path).unwrap();
            let (candidate, _) = WallpaperCandidate::read(&path).unwrap();
            let wallpaper = Wallpaper::Image(candidate.with_dimensions(dims.0, dims.1).unwrap());
            let store = ThemeStore::user().unwrap();
            store
                .write_wallpaper(store.read_wallpaper().unwrap().as_ref(), &wallpaper)
                .unwrap();
        }
        [action, choice] if action == "set" && matches!(choice.as_str(), "first" | "second") => {
            let path = root.join(format!("{choice}.png"));
            let raster = RgbImage::from_fn(640, 480, |x, y| {
                let band = ((x / 80 + y / 80) % 2) as u8 * 24;
                if choice == "first" {
                    Rgb([210 + band, 48 + band, 55])
                } else {
                    Rgb([38, 185 + band, 192 + band])
                }
            });
            raster.save(&path).unwrap();
            let (candidate, _) = WallpaperCandidate::read(&path).unwrap();
            let wallpaper = Wallpaper::Image(candidate.with_dimensions(640, 480).unwrap());
            let store = ThemeStore::user().unwrap();
            store
                .write_wallpaper(store.read_wallpaper().unwrap().as_ref(), &wallpaper)
                .unwrap();
        }
        [action, choice, file] if action == "check" => {
            assert!(Path::new(file).is_absolute());
            let image = image::open(file).unwrap().to_rgb8();
            let p = image.get_pixel(image.width() / 2, image.height() / 3).0;
            let ok = match choice.as_str() {
                "first" => p[0] > 150 && p[1] < 110 && p[2] < 110,
                "second" => p[0] < 100 && p[1] > 140 && p[2] > 140,
                "fallback" => p.iter().all(|v| *v < 90),
                "osd" => {
                    // Verify real layer geometry, not only that a surface mapped.
                    // On this test's top panel, the lower-center overlay covers
                    // the bright fixture background and leaves the top-left clear.
                    let dark = [image.width() / 2 - 120, image.width() / 2 + 120]
                        .into_iter()
                        .flat_map(|x| {
                            [image.height() - 105, image.height() - 45]
                                .into_iter()
                                .map(move |y| (x, y))
                        })
                        .filter(|&(x, y)| image.get_pixel(x, y).0.iter().all(|v| *v < 100))
                        .count();
                    let top_left = image.get_pixel(image.width() / 5, image.height() / 6).0;
                    dark >= 3 && top_left[0] > 140
                }
                _ => false,
            };
            if !ok {
                eprintln!("Wallpaper pixel did not match expected fixture");
                std::process::exit(1);
            }
        }
        _ => std::process::exit(2),
    }
}
