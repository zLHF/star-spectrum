mod audio;
mod config;
mod window;

use audio::{AudioDeviceInfo, AudioEngine, AudioStatus};
use config::{
    all_presets_from, config_path, load_config_from, load_user_presets_from, presets_path,
    save_config_to, save_user_presets_to, AppConfig, AudioSourceType, BackgroundMode, Preset,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as AutostartExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

struct AppState {
    config: Mutex<AppConfig>,
    audio: Mutex<Option<Arc<AudioEngine>>>,
    last_save: Mutex<Option<Instant>>,
    save_pending: Arc<std::sync::atomic::AtomicBool>,
}

impl AppState {
    fn schedule_save(&self, app: AppHandle) {
        if self
            .save_pending
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            )
            .is_ok()
        {
            let pending = Arc::clone(&self.save_pending);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(320));
                let state = app.state::<AppState>();
                let cfg = state.config.lock().unwrap().clone();
                let _ = save_config_to(&config_path(), &cfg);
                if let Ok(mut guard) = state.last_save.lock() {
                    *guard = Some(Instant::now());
                }
                pending.store(false, std::sync::atomic::Ordering::SeqCst);
            });
        }
    }

    fn save_now(&self) -> Result<(), String> {
        let cfg = self.config.lock().unwrap().clone();
        save_config_to(&config_path(), &cfg)
    }
}

fn emit_config(app: &AppHandle, cfg: &AppConfig) {
    let _ = app.emit("config-updated", cfg);
}

fn toggle_visibility_impl(app: &AppHandle) {
    let Some(main_win) = app.get_webview_window("main") else {
        return;
    };
    let is_vis = main_win.is_visible().unwrap_or(false);
    let state = app.state::<AppState>();
    if is_vis {
        let _ = main_win.hide();
        if let Some(engine) = state.audio.lock().unwrap().as_ref() {
            engine.set_visible(false);
        }
    } else {
        let win_cfg = state.config.lock().unwrap().window.clone();
        let _ = main_win.show();
        if !win_cfg.click_through {
            let _ = main_win.set_focus();
        }
        window::apply_window_config(app, &win_cfg, false);
        if let Some(engine) = state.audio.lock().unwrap().as_ref() {
            engine.set_visible(true);
        }
    }
}

fn switch_source_impl(app: &AppHandle, target: Option<AudioSourceType>) -> AudioStatus {
    let state = app.state::<AppState>();
    let (new_source, device_id, bar_count, new_cfg) = {
        let mut cfg = state.config.lock().unwrap();
        let next = target.unwrap_or(match cfg.audio.source {
            AudioSourceType::System => AudioSourceType::Microphone,
            AudioSourceType::Microphone => AudioSourceType::System,
            AudioSourceType::TestSignal => AudioSourceType::System,
        });
        cfg.audio.source = next;
        cfg.audio.device_id = None;
        cfg.sanitize();
        (
            cfg.audio.source,
            cfg.audio.device_id.clone(),
            cfg.effects.bar_count,
            cfg.clone(),
        )
    };

    let status = if let Some(engine) = state.audio.lock().unwrap().as_ref() {
        engine.update_dsp_params(&new_cfg.audio, bar_count);
        let _ = engine.start_source(new_source, device_id.as_deref());
        engine.get_status()
    } else {
        AudioStatus {
            source: new_source,
            active_device: String::new(),
            sample_rate: 48000,
            running: false,
            silent: true,
            permission_required: false,
            error: None,
        }
    };

    emit_config(app, &new_cfg);
    let _ = app.emit("audio-status-updated", &status);
    state.schedule_save(app.clone());
    status
}

fn open_settings_impl(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

fn register_shortcuts(app: &AppHandle, toggle_key: &str, switch_key: &str) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    let mut errors = Vec::new();
    let toggle_trimmed = toggle_key.trim();
    if !toggle_trimmed.is_empty() {
        match toggle_trimmed.parse::<Shortcut>() {
            Ok(sc) => {
                let app_handle = app.clone();
                if let Err(e) = gs.on_shortcut(sc, move |_app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        toggle_visibility_impl(&app_handle);
                    }
                }) {
                    errors.push(format!("显示/隐藏快捷键注册失败 ({toggle_trimmed}): {e}"));
                }
            }
            Err(e) => errors.push(format!("显示/隐藏快捷键格式无效 ({toggle_trimmed}): {e}")),
        }
    }

    let switch_trimmed = switch_key.trim();
    if !switch_trimmed.is_empty() {
        match switch_trimmed.parse::<Shortcut>() {
            Ok(sc) => {
                let app_handle = app.clone();
                if let Err(e) = gs.on_shortcut(sc, move |_app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let _ = switch_source_impl(&app_handle, None);
                    }
                }) {
                    errors.push(format!("切换音源快捷键注册失败 ({switch_trimmed}): {e}"));
                }
            }
            Err(e) => errors.push(format!("切换音源快捷键格式无效 ({switch_trimmed}): {e}")),
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("；"))
    }
}

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> AppConfig {
    state.config.lock().unwrap().clone()
}

#[tauri::command]
fn update_config(
    app: AppHandle,
    state: State<'_, AppState>,
    mut new_config: AppConfig,
) -> Result<AppConfig, String> {
    new_config.sanitize();

    let (source_changed, window_changed, audio_cfg, bar_count, win_cfg) = {
        let mut guard = state.config.lock().unwrap();
        let src_changed = guard.audio.source != new_config.audio.source
            || guard.audio.device_id != new_config.audio.device_id;
        let win_changed = guard.window.always_on_top != new_config.window.always_on_top
            || guard.window.click_through != new_config.window.click_through;
        *guard = new_config.clone();
        (
            src_changed,
            win_changed,
            guard.audio.clone(),
            guard.effects.bar_count,
            guard.window.clone(),
        )
    };

    if let Some(engine) = state.audio.lock().unwrap().as_ref() {
        engine.update_dsp_params(&audio_cfg, bar_count);
        if source_changed {
            let _ = engine.start_source(audio_cfg.source, audio_cfg.device_id.as_deref());
            let _ = app.emit("audio-status-updated", engine.get_status());
        }
    }

    if window_changed {
        window::apply_window_config(&app, &win_cfg, false);
    }

    emit_config(&app, &new_config);
    state.schedule_save(app);
    Ok(new_config)
}

#[tauri::command]
fn list_audio_devices() -> Vec<AudioDeviceInfo> {
    AudioEngine::list_devices()
}

#[tauri::command]
fn get_audio_status(state: State<'_, AppState>) -> AudioStatus {
    if let Some(engine) = state.audio.lock().unwrap().as_ref() {
        engine.get_status()
    } else {
        AudioStatus {
            source: AudioSourceType::System,
            active_device: String::new(),
            sample_rate: 48000,
            running: false,
            silent: true,
            permission_required: false,
            error: Some("音频引擎尚未初始化".to_string()),
        }
    }
}

#[tauri::command]
fn restart_audio(app: AppHandle, state: State<'_, AppState>) -> AudioStatus {
    let audio_cfg = state.config.lock().unwrap().audio.clone();
    if let Some(engine) = state.audio.lock().unwrap().as_ref() {
        let _ = engine.start_source(audio_cfg.source, audio_cfg.device_id.as_deref());
        let st = engine.get_status();
        let _ = app.emit("audio-status-updated", &st);
        return st;
    }
    get_audio_status(state)
}

#[tauri::command]
fn list_presets() -> Vec<Preset> {
    all_presets_from(&presets_path())
}

#[tauri::command]
fn save_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    preset_id: Option<String>,
) -> Result<Vec<Preset>, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("预设名称不能为空".to_string());
    }

    let id = preset_id.unwrap_or_else(|| {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("user-{ts}")
    });

    let new_preset = {
        let mut cfg = state.config.lock().unwrap();
        cfg.active_preset_id = Some(id.clone());
        cfg.to_preset(id.clone(), trimmed.to_string())
    };

    let p_path = presets_path();
    let mut user_presets = load_user_presets_from(&p_path);
    if let Some(existing) = user_presets.iter_mut().find(|p| p.id == id && !p.builtin) {
        *existing = new_preset;
    } else {
        user_presets.push(new_preset);
    }
    save_user_presets_to(&p_path, &user_presets)?;
    state.schedule_save(app.clone());
    let cfg = state.config.lock().unwrap().clone();
    emit_config(&app, &cfg);
    Ok(all_presets_from(&p_path))
}

#[tauri::command]
fn delete_preset(preset_id: String) -> Result<Vec<Preset>, String> {
    let p_path = presets_path();
    let mut user_presets = load_user_presets_from(&p_path);
    let before = user_presets.len();
    user_presets.retain(|p| p.id != preset_id);
    if user_presets.len() == before {
        return Err("内置预设不能删除，或目标预设不存在".to_string());
    }
    save_user_presets_to(&p_path, &user_presets)?;
    Ok(all_presets_from(&p_path))
}

#[tauri::command]
fn import_preset_json(app: AppHandle, raw_json: String) -> Result<Vec<Preset>, String> {
    let mut preset: Preset =
        serde_json::from_str(&raw_json).map_err(|e| format!("预设 JSON 解析失败: {e}"))?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    preset.id = format!("import-{ts}");
    preset.builtin = false;
    preset.audio.sanitize();
    preset.colors.sanitize();
    preset.effects.sanitize();
    preset.clock.sanitize();

    let p_path = presets_path();
    let mut user_presets = load_user_presets_from(&p_path);
    user_presets.push(preset);
    save_user_presets_to(&p_path, &user_presets)?;
    let _ = app.emit("presets-updated", all_presets_from(&p_path));
    Ok(all_presets_from(&p_path))
}

#[tauri::command]
fn apply_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    preset_id: String,
) -> Result<AppConfig, String> {
    let all = all_presets_from(&presets_path());
    let target = all
        .iter()
        .find(|p| p.id == preset_id)
        .ok_or_else(|| "未找到指定预设".to_string())?;

    let (cfg, src_changed) = {
        let mut guard = state.config.lock().unwrap();
        let old_src = guard.audio.source;
        let old_dev = guard.audio.device_id.clone();
        guard.apply_preset(target);
        let changed = guard.audio.source != old_src || guard.audio.device_id != old_dev;
        (guard.clone(), changed)
    };

    if let Some(engine) = state.audio.lock().unwrap().as_ref() {
        engine.update_dsp_params(&cfg.audio, cfg.effects.bar_count);
        if src_changed {
            let _ = engine.start_source(cfg.audio.source, cfg.audio.device_id.as_deref());
            let _ = app.emit("audio-status-updated", engine.get_status());
        }
    }

    emit_config(&app, &cfg);
    state.schedule_save(app);
    Ok(cfg)
}

#[tauri::command]
fn toggle_window_visibility(app: AppHandle) {
    toggle_visibility_impl(&app);
}

#[tauri::command]
fn switch_audio_source(app: AppHandle, source: Option<AudioSourceType>) -> AudioStatus {
    switch_source_impl(&app, source)
}

#[tauri::command]
fn open_settings_window(app: AppHandle) {
    open_settings_impl(&app);
}

#[tauri::command]
fn set_click_through(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AppConfig, String> {
    let cfg = {
        let mut guard = state.config.lock().unwrap();
        guard.window.click_through = enabled;
        guard.clone()
    };
    window::apply_window_config(&app, &cfg.window, false);
    emit_config(&app, &cfg);
    state.schedule_save(app);
    Ok(cfg)
}

#[tauri::command]
fn set_window_size_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    width: u32,
    height: u32,
) -> Result<AppConfig, String> {
    let Some(main_win) = app.get_webview_window("main") else {
        return Err("主窗口不存在".to_string());
    };
    window::set_size_logical(&main_win, width, height);
    let cfg = {
        let mut guard = state.config.lock().unwrap();
        guard.window.width = width;
        guard.window.height = height;
        if guard.window.lock_aspect_ratio && height > 0 {
            guard.window.aspect_ratio = width as f64 / height as f64;
        }
        guard.clone()
    };
    emit_config(&app, &cfg);
    state.schedule_save(app);
    Ok(cfg)
}

#[tauri::command]
fn resize_main_window(
    app: AppHandle,
    state: State<'_, AppState>,
    x: Option<f64>,
    y: Option<f64>,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let Some(main_win) = app.get_webview_window("main") else {
        return Err("主窗口不存在".to_string());
    };
    window::resize_and_position_logical(&main_win, x, y, width, height);
    if let Ok(mut guard) = state.config.lock() {
        guard.window.width = width.clamp(240.0, 7680.0).round() as u32;
        guard.window.height = height.clamp(80.0, 4320.0).round() as u32;
    }
    state.schedule_save(app);
    Ok(())
}

#[tauri::command]
fn lock_current_aspect_ratio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppConfig, String> {
    let Some(main_win) = app.get_webview_window("main") else {
        return Err("主窗口不存在".to_string());
    };
    let size = main_win
        .inner_size()
        .map_err(|e| format!("读取窗口尺寸失败: {e}"))?;
    let ratio = (size.width as f64 / size.height.max(1) as f64).clamp(0.5, 12.0);
    let cfg = {
        let mut guard = state.config.lock().unwrap();
        guard.window.lock_aspect_ratio = true;
        guard.window.aspect_ratio = (ratio * 100.0).round() / 100.0;
        guard.clone()
    };
    emit_config(&app, &cfg);
    state.schedule_save(app);
    Ok(cfg)
}

#[tauri::command]
fn open_audio_permission_settings(kind: Option<String>) -> Result<(), String> {
    window::open_audio_permission_settings(kind.as_deref().unwrap_or("system"))
}

#[tauri::command]
fn get_autostart_enabled(app: AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
fn set_autostart_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, String> {
    let manager = app.autolaunch();
    if enabled {
        manager
            .enable()
            .map_err(|e| format!("开启开机自启失败: {e}"))?;
    } else {
        let _ = manager.disable();
    }
    let actual = manager.is_enabled().unwrap_or(enabled);
    {
        let mut guard = state.config.lock().unwrap();
        guard.autostart = actual;
    }
    state.schedule_save(app);
    Ok(actual)
}

#[tauri::command]
fn update_shortcuts(
    app: AppHandle,
    state: State<'_, AppState>,
    toggle_visibility: String,
    switch_source: String,
) -> Result<AppConfig, String> {
    register_shortcuts(&app, &toggle_visibility, &switch_source)?;
    let cfg = {
        let mut guard = state.config.lock().unwrap();
        guard.shortcuts.toggle_visibility = toggle_visibility.trim().to_string();
        guard.shortcuts.switch_source = switch_source.trim().to_string();
        guard.clone()
    };
    emit_config(&app, &cfg);
    state.schedule_save(app);
    Ok(cfg)
}

fn build_tray(app: &AppHandle) -> Result<(), String> {
    let show_item = MenuItem::with_id(app, "toggle_show", "显示 / 隐藏窗口", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let switch_item = MenuItem::with_id(app, "switch_source", "切换音源 (系统/麦克风)", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep1 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let top_item = MenuItem::with_id(app, "toggle_top", "切换置顶显示", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let trans_item = MenuItem::with_id(app, "toggle_transparent", "切换透明悬浮模式", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let click_item = MenuItem::with_id(app, "toggle_click_through", "切换鼠标穿透 (开启/关闭)", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep2 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let settings_item = MenuItem::with_id(app, "open_settings", "打开调色与设置...", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let quit_item = MenuItem::with_id(app, "quit", "退出 StarSpectrum", true, None::<&str>)
        .map_err(|e| e.to_string())?;

    let menu = Menu::with_items(
        app,
        &[
            &show_item,
            &switch_item,
            &sep1,
            &top_item,
            &trans_item,
            &click_item,
            &sep2,
            &settings_item,
            &quit_item,
        ],
    )
    .map_err(|e| e.to_string())?;

    let mut builder = TrayIconBuilder::with_id("star-spectrum-tray")
        .menu(&menu)
        .tooltip("StarSpectrum 音乐频谱可视化")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "toggle_show" => toggle_visibility_impl(app),
            "switch_source" => {
                let _ = switch_source_impl(app, None);
            }
            "toggle_top" => {
                let state = app.state::<AppState>();
                let cfg = {
                    let mut g = state.config.lock().unwrap();
                    g.window.always_on_top = !g.window.always_on_top;
                    g.clone()
                };
                window::apply_window_config(app, &cfg.window, false);
                emit_config(app, &cfg);
                state.schedule_save(app.clone());
            }
            "toggle_transparent" => {
                let state = app.state::<AppState>();
                let cfg = {
                    let mut g = state.config.lock().unwrap();
                    g.colors.background_mode = match g.colors.background_mode {
                        BackgroundMode::Solid => BackgroundMode::Transparent,
                        BackgroundMode::Transparent => BackgroundMode::Solid,
                    };
                    g.clone()
                };
                emit_config(app, &cfg);
                state.schedule_save(app.clone());
            }
            "toggle_click_through" => {
                let state = app.state::<AppState>();
                let cfg = {
                    let mut g = state.config.lock().unwrap();
                    g.window.click_through = !g.window.click_through;
                    g.clone()
                };
                window::apply_window_config(app, &cfg.window, false);
                emit_config(app, &cfg);
                state.schedule_save(app.clone());
            }
            "open_settings" => open_settings_impl(app),
            "quit" => {
                let state = app.state::<AppState>();
                let _ = state.save_now();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_visibility_impl(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let initial_cfg = load_config_from(&config_path());

    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .manage(AppState {
            config: Mutex::new(initial_cfg.clone()),
            audio: Mutex::new(None),
            last_save: Mutex::new(None),
            save_pending: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            let state = app.state::<AppState>();

            // Restore window geometry, always-on-top, click-through (never trap on startup if no tray).
            let mut cfg = state.config.lock().unwrap().clone();
            let tray_ok = build_tray(&handle).is_ok();
            if !tray_ok && cfg.window.click_through {
                cfg.window.click_through = false;
                state.config.lock().unwrap().window.click_through = false;
            }
            window::apply_window_config(&handle, &cfg.window, true);

            // Start local audio & DSP engine.
            let engine = Arc::new(AudioEngine::new(
                handle.clone(),
                &cfg.audio,
                cfg.effects.bar_count,
            ));
            *state.audio.lock().unwrap() = Some(engine);

            // Register global shortcuts (non-fatal if another app holds the key).
            let _ = register_shortcuts(
                &handle,
                &cfg.shortcuts.toggle_visibility,
                &cfg.shortcuts.switch_source,
            );

            Ok(())
        })
        .on_window_event(|win, event| {
            let label = win.label();
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    if label == "settings" {
                        // Hide settings panel instead of destroying it so reopening is instant.
                        api.prevent_close();
                        let _ = win.hide();
                    } else if label == "main" {
                        let state = win.app_handle().state::<AppState>();
                        let _ = state.save_now();
                    }
                }
                WindowEvent::Moved(pos) => {
                    if label == "main" {
                        let app = win.app_handle();
                        let state = app.state::<AppState>();
                        if let Ok(mut cfg) = state.config.lock() {
                            cfg.window.x = Some(pos.x);
                            cfg.window.y = Some(pos.y);
                        }
                        state.schedule_save(app.clone());
                    }
                }
                WindowEvent::Resized(phys_size) => {
                    if label == "main" {
                        if let Some(webview_win) = win.app_handle().get_webview_window("main") {
                            let app = win.app_handle();
                            let state = app.state::<AppState>();
                            let (lock, ratio) = {
                                let cfg = state.config.lock().unwrap();
                                (cfg.window.lock_aspect_ratio, cfg.window.aspect_ratio)
                            };
                            if lock {
                                window::enforce_aspect_ratio(&webview_win, *phys_size, ratio);
                            }
                            let scale = webview_win.scale_factor().unwrap_or(1.0);
                            if let Ok(mut cfg) = state.config.lock() {
                                cfg.window.width = (phys_size.width as f64 / scale).round() as u32;
                                cfg.window.height =
                                    (phys_size.height as f64 / scale).round() as u32;
                            }
                            state.schedule_save(app.clone());
                        }
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            update_config,
            list_audio_devices,
            get_audio_status,
            restart_audio,
            list_presets,
            save_preset,
            delete_preset,
            import_preset_json,
            apply_preset,
            toggle_window_visibility,
            switch_audio_source,
            open_settings_window,
            set_click_through,
            set_window_size_preset,
            resize_main_window,
            lock_current_aspect_ratio,
            open_audio_permission_settings,
            get_autostart_enabled,
            set_autostart_enabled,
            update_shortcuts,
        ])
        .run(tauri::generate_context!())
        .expect("error while running StarSpectrum");
}
