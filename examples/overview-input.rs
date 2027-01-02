//! Input only to the new, disposable virtual KWin used by overview-smoke.
//! Never select an ordinary host display or arbitrary key.
use std::{
    os::unix::fs::{FileTypeExt, PermissionsExt},
    time::Duration,
};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, protocol::wl_registry};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;

#[derive(Default)]
struct State {
    input: Option<OrgKdeKwinFakeInput>,
}
impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
            && interface == "org_kde_kwin_fake_input"
            && version >= 5
        {
            state.input = Some(registry.bind(name, 5, q, ()));
        }
    }
}
delegate_noop!(State:ignore OrgKdeKwinFakeInput);
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let layout_fixture = std::env::var("BD_LAYOUT_SMOKE").as_deref() == Ok("private");
    let daily_fixture = std::env::var("BD_DAILY_SMOKE").as_deref() == Ok("private");
    assert!(
        layout_fixture
            || daily_fixture
            || std::env::var("BD_OVERVIEW_SMOKE").as_deref() == Ok("private")
    );
    assert_eq!(std::env::var("WAYLAND_DISPLAY").as_deref(), Ok("bd-host"));
    assert!(std::env::var_os("WAYLAND_SOCKET").is_none() && std::env::var_os("DISPLAY").is_none());
    let runtime = std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR")?);
    assert!(
        runtime.to_string_lossy().starts_with(if layout_fixture {
            "/tmp/bd-panel-layout-smoke."
        } else if daily_fixture {
            "/tmp/bd-daily-driver-smoke."
        } else {
            "/tmp/bd-overview-smoke."
        }) && runtime.canonicalize()? == runtime
    );
    assert_eq!(runtime.metadata()?.permissions().mode() & 0o777, 0o700);
    assert!(
        runtime
            .join("bd-host")
            .symlink_metadata()?
            .file_type()
            .is_socket()
    );
    assert!(
        std::fs::read_to_string("/proc/self/mountinfo")?
            .lines()
            .any(|line| {
                let Some((mount, filesystem)) = line.split_once(" - ") else {
                    return false;
                };
                mount.split_whitespace().nth(4) == Some("/tmp") && filesystem.starts_with("tmpfs ")
            })
    );
    let command = std::env::args().nth(1).ok_or("fixture input command")?;
    let c = Connection::connect_to_env()?;
    let mut q = c.new_event_queue::<State>();
    let h = q.handle();
    let mut state = State::default();
    let _registry = c.display().get_registry(&h, ());
    q.roundtrip(&mut state)?;
    let input = state
        .input
        .clone()
        .ok_or("Virtual KWin fake input not available")?;
    input.authenticate(
        "Baby Dragon isolated overview test".into(),
        "Synthetic fixture input only".into(),
    );
    q.roundtrip(&mut state)?;
    match command.as_str() {
        "overview" | "tiling" | "escape" | "tab" | "backtab" | "enter" | "terminal"
        | "launcher" | "close" => {
            let keys: &[u32] = match command.as_str() {
                "overview" => &[125, 42, 17],
                "launcher" => &[125, 57],
                "close" => &[56, 62],
                "tiling" => &[125, 42, 20],
                "escape" => &[1],
                "tab" => &[15],
                "backtab" => &[42, 15],
                "enter" => &[28],
                "terminal" => &[29, 56, 20],
                _ => unreachable!(),
            };
            for key in keys {
                input.keyboard_key(*key, 1);
                q.roundtrip(&mut state)?;
                std::thread::sleep(Duration::from_millis(35));
            }
            for key in keys.iter().rev() {
                input.keyboard_key(*key, 0);
                q.roundtrip(&mut state)?;
                std::thread::sleep(Duration::from_millis(35));
            }
        }
        "files" if daily_fixture => {
            for key in [33, 23, 38, 18, 31] {
                input.keyboard_key(key, 1);
                q.roundtrip(&mut state)?;
                input.keyboard_key(key, 0);
                q.roundtrip(&mut state)?;
                std::thread::sleep(Duration::from_millis(45));
            }
        }
        "drag" if daily_fixture => {
            let coordinates: Vec<f64> = std::env::args()
                .skip(2)
                .map(|v| v.parse::<f64>().unwrap())
                .collect();
            assert_eq!(coordinates.len(), 4);
            let (x, y, ex, ey) = (
                coordinates[0],
                coordinates[1],
                coordinates[2],
                coordinates[3],
            );
            for (x, y) in [(x, y), (ex, ey)] {
                assert!((0.0..1440.).contains(&x) && (0.0..900.).contains(&y));
            }
            input.pointer_motion_absolute(x, y);
            q.roundtrip(&mut state)?;
            std::thread::sleep(Duration::from_millis(70));
            input.button(272, 1);
            q.roundtrip(&mut state)?;
            std::thread::sleep(Duration::from_millis(100));
            for i in 1..=12 {
                let t = f64::from(i) / 12.;
                input.pointer_motion_absolute(x + (ex - x) * t, y + (ey - y) * t);
                q.roundtrip(&mut state)?;
                std::thread::sleep(Duration::from_millis(30));
            }
            input.button(272, 0);
            q.roundtrip(&mut state)?;
        }
        "scroll" if daily_fixture => {
            let x = std::env::args().nth(2).ok_or("x")?.parse::<f64>()?;
            let y = std::env::args().nth(3).ok_or("y")?.parse::<f64>()?;
            let delta = std::env::args().nth(4).ok_or("delta")?.parse::<f64>()?;
            assert!((0.0..1440.).contains(&x) && (0.0..900.).contains(&y));
            assert!(delta.abs() <= 120.);
            input.pointer_motion_absolute(x, y);
            q.roundtrip(&mut state)?;
            std::thread::sleep(Duration::from_millis(60));
            input.axis(0, delta);
            q.roundtrip(&mut state)?;
        }
        "click" | "right_click" | "motion" if layout_fixture || daily_fixture => {
            let x = std::env::args().nth(2).ok_or("x")?.parse::<f64>()?;
            let y = std::env::args().nth(3).ok_or("y")?.parse::<f64>()?;
            assert!((0.0..1440.).contains(&x) && (0.0..900.).contains(&y));
            input.pointer_motion_absolute(x, y);
            q.roundtrip(&mut state)?;
            std::thread::sleep(Duration::from_millis(60));
            if command == "click" || command == "right_click" {
                let button = if command == "right_click" { 273 } else { 272 };
                input.button(button, 1);
                q.roundtrip(&mut state)?;
                std::thread::sleep(Duration::from_millis(35));
                input.button(button, 0);
                q.roundtrip(&mut state)?;
            }
        }
        _ => return Err("Unknown fixture key".into()),
    }
    input.destroy();
    q.roundtrip(&mut state)?;
    Ok(())
}
