use crate::config::WindowConfig;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Position, Size, WebviewWindow};

static RESIZE_GUARD: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "macos")]
extern "C" {
    fn macos_configure_overlay_window(
        ns_window_ptr: *mut std::ffi::c_void,
        click_through: bool,
        always_on_top: bool,
    );
}

pub fn apply_window_config(app: &AppHandle, cfg: &WindowConfig, restore_geometry: bool) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };

    let _ = win.set_always_on_top(cfg.always_on_top);
    let _ = win.set_ignore_cursor_events(cfg.click_through);

    #[cfg(target_os = "macos")]
    {
        if let Ok(ns_win) = win.ns_window() {
            unsafe {
                macos_configure_overlay_window(ns_win, cfg.click_through, cfg.always_on_top);
            }
        }
    }

    if restore_geometry {
        let w = cfg.width.clamp(240, 7680);
        let h = cfg.height.clamp(80, 4320);
        RESIZE_GUARD.store(true, Ordering::SeqCst);
        let _ = win.set_size(Size::Logical(tauri::LogicalSize::new(w as f64, h as f64)));
        RESIZE_GUARD.store(false, Ordering::SeqCst);

        if let (Some(x), Some(y)) = (cfg.x, cfg.y) {
            if is_position_on_any_monitor(&win, x, y, w as i32, h as i32) {
                let _ = win.set_position(PhysicalPosition::new(x, y));
            } else {
                let _ = win.center();
            }
        }
    }
}

/// Ensures a saved window coordinate still intersects at least one connected display
/// so unplugging an external strip screen never leaves the window stranded off-screen.
fn is_position_on_any_monitor(win: &WebviewWindow, x: i32, y: i32, w: i32, h: i32) -> bool {
    let Ok(monitors) = win.available_monitors() else {
        return false;
    };
    if monitors.is_empty() {
        return false;
    }
    let min_visible = 48;
    for m in monitors {
        let pos = m.position();
        let size = m.size();
        let mx0 = pos.x;
        let my0 = pos.y;
        let mx1 = mx0 + size.width as i32;
        let my1 = my0 + size.height as i32;

        let overlap_x = (x + w).min(mx1) - x.max(mx0);
        let overlap_y = (y + h).min(my1) - y.max(my0);
        if overlap_x >= min_visible && overlap_y >= min_visible {
            return true;
        }
    }
    false
}

/// Enforces aspect-ratio lock during interactive window resizing without causing feedback loops.
pub fn enforce_aspect_ratio(win: &WebviewWindow, new_size: PhysicalSize<u32>, ratio: f64) {
    if RESIZE_GUARD.load(Ordering::SeqCst) || !ratio.is_finite() || ratio <= 0.2 {
        return;
    }
    let w = new_size.width as f64;
    let h = new_size.height as f64;
    if w < 10.0 || h < 10.0 {
        return;
    }

    let expected_h = (w / ratio).round();
    if (h - expected_h).abs() <= 2.5 {
        return;
    }

    let scale = win.scale_factor().unwrap_or(1.0);
    let min_w = (240.0 * scale).round();
    let min_h = (80.0 * scale).round();

    let target_w = w.max(min_w);
    let mut target_h = (target_w / ratio).round();
    let mut final_w = target_w;
    if target_h < min_h {
        target_h = min_h;
        final_w = (target_h * ratio).round().max(min_w);
    }

    RESIZE_GUARD.store(true, Ordering::SeqCst);
    let _ = win.set_size(Size::Physical(PhysicalSize::new(
        final_w as u32,
        target_h as u32,
    )));
    RESIZE_GUARD.store(false, Ordering::SeqCst);
}

pub fn set_size_logical(win: &WebviewWindow, width: u32, height: u32) {
    let w = width.clamp(240, 7680);
    let h = height.clamp(80, 4320);
    RESIZE_GUARD.store(true, Ordering::SeqCst);
    let _ = win.set_size(Size::Logical(LogicalSize::new(w as f64, h as f64)));
    RESIZE_GUARD.store(false, Ordering::SeqCst);
}

pub fn resize_and_position_logical(
    win: &WebviewWindow,
    x: Option<f64>,
    y: Option<f64>,
    width: f64,
    height: f64,
) {
    let w = width.clamp(240.0, 7680.0);
    let h = height.clamp(80.0, 4320.0);
    RESIZE_GUARD.store(true, Ordering::SeqCst);
    let _ = win.set_size(Size::Logical(LogicalSize::new(w, h)));
    if let (Some(nx), Some(ny)) = (x, y) {
        let _ = win.set_position(Position::Logical(LogicalPosition::new(nx, ny)));
    }
    RESIZE_GUARD.store(false, Ordering::SeqCst);
}

pub fn open_audio_permission_settings(kind: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let url = match kind {
            "microphone" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
            "screen" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            _ => "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture",
        };
        Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("打开系统设置失败: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let uri = if kind == "microphone" {
            "ms-settings:privacy-microphone"
        } else {
            "ms-settings:sound"
        };
        Command::new("cmd")
            .args(["/C", "start", "", uri])
            .spawn()
            .map_err(|e| format!("打开 Windows 设置失败: {e}"))?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = kind;
        Ok(())
    }
}
