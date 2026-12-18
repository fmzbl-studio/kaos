//! Select a native backend before creating any windows.
//!
//! The window watchdog captured a seconds-long Mesa/Wayland swap_buffers wait
//! with vsync disabled. Prefer XWayland when
//! both transports exist. Pure Wayland desktops and an explicit preference
//! keep using Wayland; child processes retain their original environment.

#[cfg(target_os = "linux")]
pub(crate) fn configure(options: &mut eframe::NativeOptions) -> Result<(), String> {
    use winit::platform::{wayland::EventLoopBuilderExtWayland, x11::EventLoopBuilderExtX11};
    let explicit = std::env::var("KAOS_VISUAL_BACKEND").unwrap_or_else(|_| "auto".into());
    let present = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let backend = select(
        &explicit,
        present("DISPLAY"),
        present("WAYLAND_DISPLAY") || present("WAYLAND_SOCKET"),
    )?;
    options.event_loop_builder = Some(Box::new(move |builder| match backend {
        Some("x11") => {
            builder.with_x11();
        }
        Some("wayland") => {
            builder.with_wayland();
        }
        _ => {}
    }));
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn configure(_options: &mut eframe::NativeOptions) -> Result<(), String> {
    Ok(())
}

#[cfg(any(test, target_os = "linux"))]
fn select(explicit: &str, x11: bool, wayland: bool) -> Result<Option<&'static str>, String> {
    match explicit {
        "" | "auto" if x11 && wayland => Ok(Some("x11")),
        "" | "auto" => Ok(None),
        "x11" => Ok(Some("x11")),
        "wayland" => Ok(Some("wayland")),
        _ => Err("KAOS_VISUAL_BACKEND must be auto, x11, or wayland".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_selection_preserves_explicit_and_wayland_only_desktops() {
        assert_eq!(select("auto", true, true).unwrap(), Some("x11"));
        assert_eq!(select("auto", false, true).unwrap(), None);
        assert_eq!(select("auto", true, false).unwrap(), None);
        assert_eq!(select("auto", false, false).unwrap(), None);
        assert_eq!(select("wayland", true, true).unwrap(), Some("wayland"));
        assert_eq!(select("x11", true, true).unwrap(), Some("x11"));
        assert!(select("invalid", true, true).is_err());
    }
}
