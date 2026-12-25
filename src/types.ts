export type AudioSourceType = "system" | "microphone" | "test_signal";

export interface AudioConfig {
  source: AudioSourceType;
  device_id: string | null;
  gain: number;
  smoothing: number;
  noise_floor: number;
  soft_clip: boolean;
}

export type ParticleColorMode = "solid" | "gradient";
export type ParticleGradientAxis = "lifetime" | "spectrum";
export type BackgroundMode = "solid" | "transparent";
export type BarStyle = "smooth" | "segmented" | "pill";

export interface ColorConfig {
  bar_primary: string;
  bar_secondary: string;
  bar_use_gradient: boolean;
  bar_peak_highlight: string;
  particle_color_mode: ParticleColorMode;
  particle_color: string;
  particle_gradient_start: string;
  particle_gradient_end: string;
  particle_gradient_axis: ParticleGradientAxis;
  background_mode: BackgroundMode;
  background_color: string;
  background_opacity: number;
}

export interface EffectConfig {
  bar_style: BarStyle;
  bar_count: number;
  bar_width_ratio: number;
  decay_speed: number;
  particle_count: number;
  particle_speed: number;
  particle_lifetime: number;
  glow_intensity: number;
}

export type ClockPosition = "top_left" | "top_center" | "top_right" | "center";

export interface ClockConfig {
  enabled: boolean;
  show_seconds: boolean;
  show_date: boolean;
  position: ClockPosition;
  scale: number;
  opacity: number;
  color: string;
}

export interface WindowConfig {
  always_on_top: boolean;
  lock_aspect_ratio: boolean;
  aspect_ratio: number;
  mirror_x: boolean;
  mirror_y: boolean;
  rotate_180: boolean;
  click_through: boolean;
  x: number | null;
  y: number | null;
  width: number;
  height: number;
}

export interface ShortcutConfig {
  toggle_visibility: string;
  switch_source: string;
}

export interface AppConfig {
  audio: AudioConfig;
  colors: ColorConfig;
  effects: EffectConfig;
  clock: ClockConfig;
  window: WindowConfig;
  shortcuts: ShortcutConfig;
  active_preset_id: string | null;
  autostart: boolean;
}

export interface Preset {
  id: string;
  name: string;
  builtin: boolean;
  audio: AudioConfig;
  colors: ColorConfig;
  effects: EffectConfig;
  clock: ClockConfig;
  mirror_x: boolean;
  mirror_y: boolean;
  rotate_180: boolean;
}

export interface AudioDeviceInfo {
  id: string;
  name: string;
  is_default: boolean;
  is_loopback: boolean;
}

export interface AudioStatus {
  source: AudioSourceType;
  active_device: string;
  sample_rate: number;
  running: boolean;
  silent: boolean;
  permission_required: boolean;
  error: string | null;
}

export interface SpectrumFrame {
  bars: number[];
  peak: number;
  silent: boolean;
}
