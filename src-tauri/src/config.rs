use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AudioSourceType {
    System,
    Microphone,
    TestSignal,
}

impl Default for AudioSourceType {
    fn default() -> Self {
        Self::System
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub source: AudioSourceType,
    pub device_id: Option<String>,
    pub gain: f32,
    pub smoothing: f32,
    pub noise_floor: f32,
    pub soft_clip: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            source: AudioSourceType::System,
            device_id: None,
            gain: 1.2,
            smoothing: 0.72,
            noise_floor: 0.02,
            soft_clip: true,
        }
    }
}

impl AudioConfig {
    pub fn sanitize(&mut self) {
        self.gain = self.gain.clamp(0.2, 4.0);
        self.smoothing = self.smoothing.clamp(0.0, 0.95);
        self.noise_floor = self.noise_floor.clamp(0.0, 0.25);
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ParticleColorMode {
    Solid,
    Gradient,
}

impl Default for ParticleColorMode {
    fn default() -> Self {
        Self::Gradient
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ParticleGradientAxis {
    Lifetime,
    Spectrum,
}

impl Default for ParticleGradientAxis {
    fn default() -> Self {
        Self::Lifetime
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundMode {
    Solid,
    Transparent,
}

impl Default for BackgroundMode {
    fn default() -> Self {
        Self::Solid
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BarStyle {
    Smooth,
    Segmented,
    Pill,
}

impl Default for BarStyle {
    fn default() -> Self {
        Self::Smooth
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorConfig {
    pub bar_primary: String,
    pub bar_secondary: String,
    pub bar_use_gradient: bool,
    pub bar_peak_highlight: String,
    pub particle_color_mode: ParticleColorMode,
    pub particle_color: String,
    pub particle_gradient_start: String,
    pub particle_gradient_end: String,
    pub particle_gradient_axis: ParticleGradientAxis,
    pub background_mode: BackgroundMode,
    pub background_color: String,
    pub background_opacity: f32,
}

impl Default for ColorConfig {
    fn default() -> Self {
        Self {
            bar_primary: "#22d3ee".to_string(),
            bar_secondary: "#3b82f6".to_string(),
            bar_use_gradient: true,
            bar_peak_highlight: "#f8fafc".to_string(),
            particle_color_mode: ParticleColorMode::Gradient,
            particle_color: "#67e8f9".to_string(),
            particle_gradient_start: "#67e8f9".to_string(),
            particle_gradient_end: "#a855f7".to_string(),
            particle_gradient_axis: ParticleGradientAxis::Lifetime,
            background_mode: BackgroundMode::Solid,
            background_color: "#090c12".to_string(),
            background_opacity: 0.88,
        }
    }
}

impl ColorConfig {
    pub fn sanitize(&mut self) {
        self.background_opacity = self.background_opacity.clamp(0.05, 1.0);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectConfig {
    pub bar_style: BarStyle,
    pub bar_count: usize,
    pub bar_width_ratio: f32,
    pub decay_speed: f32,
    pub particle_count: usize,
    pub particle_speed: f32,
    pub particle_lifetime: f32,
    pub glow_intensity: f32,
}

impl Default for EffectConfig {
    fn default() -> Self {
        Self {
            bar_style: BarStyle::Smooth,
            bar_count: 48,
            bar_width_ratio: 0.68,
            decay_speed: 1.0,
            particle_count: 140,
            particle_speed: 1.0,
            particle_lifetime: 1.4,
            glow_intensity: 0.55,
        }
    }
}

impl EffectConfig {
    pub fn sanitize(&mut self) {
        self.bar_count = self.bar_count.clamp(16, 128);
        self.bar_width_ratio = self.bar_width_ratio.clamp(0.25, 0.95);
        self.decay_speed = self.decay_speed.clamp(0.15, 3.0);
        self.particle_count = self.particle_count.clamp(0, 400);
        self.particle_speed = self.particle_speed.clamp(0.2, 3.0);
        self.particle_lifetime = self.particle_lifetime.clamp(0.3, 3.5);
        self.glow_intensity = self.glow_intensity.clamp(0.0, 1.0);
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClockPosition {
    TopLeft,
    TopCenter,
    TopRight,
    Center,
}

impl Default for ClockPosition {
    fn default() -> Self {
        Self::TopRight
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockConfig {
    pub enabled: bool,
    pub show_seconds: bool,
    pub show_date: bool,
    pub position: ClockPosition,
    pub scale: f32,
    pub opacity: f32,
    pub color: String,
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            show_seconds: false,
            show_date: false,
            position: ClockPosition::TopRight,
            scale: 1.0,
            opacity: 0.85,
            color: "#e2e8f0".to_string(),
        }
    }
}

impl ClockConfig {
    pub fn sanitize(&mut self) {
        self.scale = self.scale.clamp(0.6, 2.0);
        self.opacity = self.opacity.clamp(0.15, 1.0);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub always_on_top: bool,
    pub lock_aspect_ratio: bool,
    pub aspect_ratio: f64,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub rotate_180: bool,
    pub click_through: bool,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: u32,
    pub height: u32,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            always_on_top: true,
            lock_aspect_ratio: false,
            aspect_ratio: 4.0,
            mirror_x: false,
            mirror_y: false,
            rotate_180: false,
            click_through: false,
            x: None,
            y: None,
            width: 960,
            height: 240,
        }
    }
}

impl WindowConfig {
    pub fn sanitize(&mut self) {
        if !self.aspect_ratio.is_finite() || self.aspect_ratio < 0.5 {
            self.aspect_ratio = 4.0;
        }
        self.aspect_ratio = self.aspect_ratio.clamp(0.5, 12.0);
        self.width = self.width.clamp(240, 7680);
        self.height = self.height.clamp(80, 4320);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutConfig {
    pub toggle_visibility: String,
    pub switch_source: String,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            toggle_visibility: "CommandOrControl+Shift+V".to_string(),
            switch_source: "CommandOrControl+Shift+A".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub audio: AudioConfig,
    pub colors: ColorConfig,
    pub effects: EffectConfig,
    pub clock: ClockConfig,
    pub window: WindowConfig,
    pub shortcuts: ShortcutConfig,
    pub active_preset_id: Option<String>,
    pub autostart: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            audio: AudioConfig::default(),
            colors: ColorConfig::default(),
            effects: EffectConfig::default(),
            clock: ClockConfig::default(),
            window: WindowConfig::default(),
            shortcuts: ShortcutConfig::default(),
            active_preset_id: Some("star-aurora".to_string()),
            autostart: false,
        }
    }
}

impl AppConfig {
    pub fn sanitize(&mut self) {
        self.audio.sanitize();
        self.colors.sanitize();
        self.effects.sanitize();
        self.clock.sanitize();
        self.window.sanitize();
    }

    pub fn apply_preset(&mut self, preset: &Preset) {
        self.audio = preset.audio.clone();
        self.colors = preset.colors.clone();
        self.effects = preset.effects.clone();
        self.clock = preset.clock.clone();
        self.window.mirror_x = preset.mirror_x;
        self.window.mirror_y = preset.mirror_y;
        self.window.rotate_180 = preset.rotate_180;
        self.active_preset_id = Some(preset.id.clone());
        self.sanitize();
    }

    pub fn to_preset(&self, id: String, name: String) -> Preset {
        Preset {
            id,
            name,
            builtin: false,
            audio: self.audio.clone(),
            colors: self.colors.clone(),
            effects: self.effects.clone(),
            clock: self.clock.clone(),
            mirror_x: self.window.mirror_x,
            mirror_y: self.window.mirror_y,
            rotate_180: self.window.rotate_180,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    pub audio: AudioConfig,
    pub colors: ColorConfig,
    pub effects: EffectConfig,
    pub clock: ClockConfig,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub rotate_180: bool,
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            id: "custom".to_string(),
            name: "自定义预设".to_string(),
            builtin: false,
            audio: AudioConfig::default(),
            colors: ColorConfig::default(),
            effects: EffectConfig::default(),
            clock: ClockConfig::default(),
            mirror_x: false,
            mirror_y: false,
            rotate_180: false,
        }
    }
}

pub fn builtin_presets() -> Vec<Preset> {
    vec![
        Preset {
            id: "star-aurora".to_string(),
            name: "星光极光".to_string(),
            builtin: true,
            audio: AudioConfig::default(),
            colors: ColorConfig {
                bar_primary: "#22d3ee".to_string(),
                bar_secondary: "#3b82f6".to_string(),
                bar_use_gradient: true,
                bar_peak_highlight: "#f8fafc".to_string(),
                particle_color_mode: ParticleColorMode::Gradient,
                particle_color: "#67e8f9".to_string(),
                particle_gradient_start: "#67e8f9".to_string(),
                particle_gradient_end: "#a855f7".to_string(),
                particle_gradient_axis: ParticleGradientAxis::Lifetime,
                background_mode: BackgroundMode::Solid,
                background_color: "#090c12".to_string(),
                background_opacity: 0.88,
            },
            effects: EffectConfig::default(),
            clock: ClockConfig::default(),
            mirror_x: false,
            mirror_y: false,
            rotate_180: false,
        },
        Preset {
            id: "cyber-neon".to_string(),
            name: "赛博霓虹".to_string(),
            builtin: true,
            audio: AudioConfig {
                gain: 1.35,
                smoothing: 0.65,
                ..AudioConfig::default()
            },
            colors: ColorConfig {
                bar_primary: "#ec4899".to_string(),
                bar_secondary: "#06b6d4".to_string(),
                bar_use_gradient: true,
                bar_peak_highlight: "#fde047".to_string(),
                particle_color_mode: ParticleColorMode::Gradient,
                particle_color: "#f472b6".to_string(),
                particle_gradient_start: "#f472b6".to_string(),
                particle_gradient_end: "#22d3ee".to_string(),
                particle_gradient_axis: ParticleGradientAxis::Spectrum,
                background_mode: BackgroundMode::Solid,
                background_color: "#090714".to_string(),
                background_opacity: 0.92,
            },
            effects: EffectConfig {
                bar_style: BarStyle::Segmented,
                bar_count: 56,
                bar_width_ratio: 0.72,
                decay_speed: 1.25,
                particle_count: 190,
                particle_speed: 1.2,
                particle_lifetime: 1.3,
                glow_intensity: 0.75,
            },
            clock: ClockConfig::default(),
            mirror_x: false,
            mirror_y: false,
            rotate_180: false,
        },
        Preset {
            id: "ember-glow".to_string(),
            name: "余烬琥珀".to_string(),
            builtin: true,
            audio: AudioConfig {
                gain: 1.25,
                smoothing: 0.76,
                ..AudioConfig::default()
            },
            colors: ColorConfig {
                bar_primary: "#f97316".to_string(),
                bar_secondary: "#facc15".to_string(),
                bar_use_gradient: true,
                bar_peak_highlight: "#fff7ed".to_string(),
                particle_color_mode: ParticleColorMode::Gradient,
                particle_color: "#fb923c".to_string(),
                particle_gradient_start: "#fef08a".to_string(),
                particle_gradient_end: "#ef4444".to_string(),
                particle_gradient_axis: ParticleGradientAxis::Lifetime,
                background_mode: BackgroundMode::Solid,
                background_color: "#120c09".to_string(),
                background_opacity: 0.90,
            },
            effects: EffectConfig {
                bar_style: BarStyle::Smooth,
                bar_count: 44,
                bar_width_ratio: 0.66,
                decay_speed: 0.85,
                particle_count: 220,
                particle_speed: 0.9,
                particle_lifetime: 1.9,
                glow_intensity: 0.68,
            },
            clock: ClockConfig {
                enabled: true,
                color: "#fed7aa".to_string(),
                ..ClockConfig::default()
            },
            mirror_x: false,
            mirror_y: false,
            rotate_180: false,
        },
        Preset {
            id: "emerald-pulse".to_string(),
            name: "翡翠律动".to_string(),
            builtin: true,
            audio: AudioConfig {
                gain: 1.2,
                smoothing: 0.74,
                ..AudioConfig::default()
            },
            colors: ColorConfig {
                bar_primary: "#10b981".to_string(),
                bar_secondary: "#84cc16".to_string(),
                bar_use_gradient: true,
                bar_peak_highlight: "#ecfdf5".to_string(),
                particle_color_mode: ParticleColorMode::Solid,
                particle_color: "#6ee7b7".to_string(),
                particle_gradient_start: "#6ee7b7".to_string(),
                particle_gradient_end: "#bef264".to_string(),
                particle_gradient_axis: ParticleGradientAxis::Lifetime,
                background_mode: BackgroundMode::Solid,
                background_color: "#07110e".to_string(),
                background_opacity: 0.88,
            },
            effects: EffectConfig {
                bar_style: BarStyle::Pill,
                bar_count: 48,
                bar_width_ratio: 0.62,
                decay_speed: 0.95,
                particle_count: 150,
                particle_speed: 0.85,
                particle_lifetime: 1.6,
                glow_intensity: 0.55,
            },
            clock: ClockConfig::default(),
            mirror_x: false,
            mirror_y: false,
            rotate_180: false,
        },
        Preset {
            id: "mono-studio".to_string(),
            name: "极简银灰".to_string(),
            builtin: true,
            audio: AudioConfig {
                gain: 1.15,
                smoothing: 0.78,
                ..AudioConfig::default()
            },
            colors: ColorConfig {
                bar_primary: "#e2e8f0".to_string(),
                bar_secondary: "#64748b".to_string(),
                bar_use_gradient: true,
                bar_peak_highlight: "#38bdf8".to_string(),
                particle_color_mode: ParticleColorMode::Solid,
                particle_color: "#cbd5e1".to_string(),
                particle_gradient_start: "#f8fafc".to_string(),
                particle_gradient_end: "#64748b".to_string(),
                particle_gradient_axis: ParticleGradientAxis::Lifetime,
                background_mode: BackgroundMode::Solid,
                background_color: "#0d0f12".to_string(),
                background_opacity: 0.94,
            },
            effects: EffectConfig {
                bar_style: BarStyle::Segmented,
                bar_count: 64,
                bar_width_ratio: 0.74,
                decay_speed: 1.1,
                particle_count: 80,
                particle_speed: 0.65,
                particle_lifetime: 1.2,
                glow_intensity: 0.25,
            },
            clock: ClockConfig {
                enabled: true,
                show_seconds: true,
                position: ClockPosition::TopRight,
                color: "#cbd5e1".to_string(),
                ..ClockConfig::default()
            },
            mirror_x: false,
            mirror_y: false,
            rotate_180: false,
        },
        Preset {
            id: "floating-glass".to_string(),
            name: "透明悬浮".to_string(),
            builtin: true,
            audio: AudioConfig::default(),
            colors: ColorConfig {
                bar_primary: "#38bdf8".to_string(),
                bar_secondary: "#818cf8".to_string(),
                bar_use_gradient: true,
                bar_peak_highlight: "#ffffff".to_string(),
                particle_color_mode: ParticleColorMode::Gradient,
                particle_color: "#bae6fd".to_string(),
                particle_gradient_start: "#e0f2fe".to_string(),
                particle_gradient_end: "#38bdf8".to_string(),
                particle_gradient_axis: ParticleGradientAxis::Lifetime,
                background_mode: BackgroundMode::Transparent,
                background_color: "#090c12".to_string(),
                background_opacity: 0.05,
            },
            effects: EffectConfig {
                bar_style: BarStyle::Pill,
                bar_count: 48,
                bar_width_ratio: 0.64,
                decay_speed: 1.0,
                particle_count: 160,
                particle_speed: 1.05,
                particle_lifetime: 1.5,
                glow_intensity: 0.7,
            },
            clock: ClockConfig {
                enabled: true,
                color: "#f8fafc".to_string(),
                ..ClockConfig::default()
            },
            mirror_x: false,
            mirror_y: false,
            rotate_180: false,
        },
    ]
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.starspectrum.visualizer")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn presets_path() -> PathBuf {
    config_dir().join("presets.json")
}

fn write_atomic_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("无法创建配置目录: {e}"))?;
    }
    let json = serde_json::to_string_pretty(value).map_err(|e| format!("序列化失败: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("写入临时文件失败: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("原子保存失败: {e}"))?;
    Ok(())
}

pub fn load_config_from(path: &Path) -> AppConfig {
    let mut cfg: AppConfig = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    cfg.sanitize();
    cfg
}

pub fn save_config_to(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    write_atomic_json(path, cfg)
}

pub fn load_user_presets_from(path: &Path) -> Vec<Preset> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<Preset>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|mut p| {
            p.builtin = false;
            p.audio.sanitize();
            p.colors.sanitize();
            p.effects.sanitize();
            p.clock.sanitize();
            p
        })
        .collect()
}

pub fn save_user_presets_to(path: &Path, presets: &[Preset]) -> Result<(), String> {
    write_atomic_json(path, &presets)
}

pub fn all_presets_from(path: &Path) -> Vec<Preset> {
    let mut list = builtin_presets();
    list.extend(load_user_presets_from(path));
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("star_spectrum_{name}_{nanos}.json"))
    }

    #[test]
    fn default_config_and_roundtrip() {
        let path = temp_file("config");
        let mut cfg = AppConfig::default();
        cfg.colors.bar_primary = "#ff00aa".to_string();
        cfg.effects.bar_count = 72;
        cfg.window.mirror_x = true;
        save_config_to(&path, &cfg).unwrap();

        let loaded = load_config_from(&path);
        assert_eq!(loaded.colors.bar_primary, "#ff00aa");
        assert_eq!(loaded.effects.bar_count, 72);
        assert!(loaded.window.mirror_x);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn sanitize_clamps_out_of_range_values() {
        let mut cfg = AppConfig::default();
        cfg.audio.gain = 99.0;
        cfg.audio.smoothing = -1.0;
        cfg.effects.bar_count = 500;
        cfg.effects.particle_count = 9999;
        cfg.effects.bar_width_ratio = 0.01;
        cfg.window.aspect_ratio = f64::NAN;
        cfg.sanitize();
        assert_eq!(cfg.audio.gain, 4.0);
        assert_eq!(cfg.audio.smoothing, 0.0);
        assert_eq!(cfg.effects.bar_count, 128);
        assert_eq!(cfg.effects.particle_count, 400);
        assert_eq!(cfg.effects.bar_width_ratio, 0.25);
        assert_eq!(cfg.window.aspect_ratio, 4.0);
    }

    #[test]
    fn preset_save_apply_restore() {
        let path = temp_file("presets");
        let mut cfg = AppConfig::default();
        cfg.colors.bar_primary = "#112233".to_string();
        cfg.colors.particle_color_mode = ParticleColorMode::Solid;
        cfg.colors.particle_color = "#445566".to_string();
        cfg.colors.background_mode = BackgroundMode::Transparent;
        cfg.effects.decay_speed = 2.1;
        cfg.clock.enabled = true;
        cfg.window.rotate_180 = true;

        let preset = cfg.to_preset("user-test".to_string(), "我的测试配色".to_string());
        save_user_presets_to(&path, &[preset]).unwrap();

        let all = all_presets_from(&path);
        assert!(all.len() >= 7);
        let loaded = all.iter().find(|p| p.id == "user-test").unwrap();

        let mut fresh = AppConfig::default();
        fresh.apply_preset(loaded);
        assert_eq!(fresh.colors.bar_primary, "#112233");
        assert_eq!(fresh.colors.particle_color_mode, ParticleColorMode::Solid);
        assert_eq!(fresh.colors.particle_color, "#445566");
        assert_eq!(fresh.colors.background_mode, BackgroundMode::Transparent);
        assert!((fresh.effects.decay_speed - 2.1).abs() < 1e-5);
        assert!(fresh.clock.enabled);
        assert!(fresh.window.rotate_180);
        let _ = fs::remove_file(&path);
    }
}
