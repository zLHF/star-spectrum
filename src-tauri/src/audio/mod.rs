pub mod dsp;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

use crate::config::{AudioConfig, AudioSourceType};
use dsp::{DspParams, RingBuffer, SpectrumAnalyzer, FFT_SIZE, RING_CAPACITY};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_loopback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioStatus {
    pub source: AudioSourceType,
    pub active_device: String,
    pub sample_rate: u32,
    pub running: bool,
    pub silent: bool,
    pub permission_required: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpectrumFrame {
    pub bars: Vec<f32>,
    pub peak: f32,
    pub silent: bool,
}

pub struct SharedAudioState {
    pub ring: Mutex<RingBuffer>,
    pub sample_rate: AtomicU32,
    pub last_audio_ms: AtomicU64,
    pub last_error: Mutex<Option<String>>,
}

impl SharedAudioState {
    pub fn new() -> Self {
        Self {
            ring: Mutex::new(RingBuffer::new(RING_CAPACITY)),
            sample_rate: AtomicU32::new(48000),
            last_audio_ms: AtomicU64::new(0),
            last_error: Mutex::new(None),
        }
    }

    pub fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    #[inline]
    pub fn push_mono(&self, samples: &[f32], sample_rate: u32) {
        if samples.is_empty() {
            return;
        }
        if sample_rate >= 8000 {
            self.sample_rate.store(sample_rate, Ordering::Relaxed);
        }
        self.last_audio_ms
            .store(Self::now_ms(), Ordering::Relaxed);
        if let Ok(mut ring) = self.ring.try_lock() {
            ring.push_slice(samples);
        }
    }

    pub fn reset(&self) {
        if let Ok(mut ring) = self.ring.lock() {
            ring.clear();
        }
        self.last_audio_ms.store(0, Ordering::Relaxed);
        if let Ok(mut err) = self.last_error.lock() {
            *err = None;
        }
    }
}

#[cfg(target_os = "macos")]
type PlatformCapture = macos::CaptureHandle;

#[cfg(target_os = "windows")]
type PlatformCapture = windows::CaptureHandle;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
type PlatformCapture = ();

pub struct AudioEngine {
    shared: Arc<SharedAudioState>,
    capture: Mutex<Option<PlatformCapture>>,
    status: Arc<Mutex<AudioStatus>>,
    params: Arc<Mutex<DspParams>>,
    source_mode: Arc<Mutex<AudioSourceType>>,
    visible: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl AudioEngine {
    pub fn new(app: AppHandle, initial_audio: &AudioConfig, bar_count: usize) -> Self {
        let shared = Arc::new(SharedAudioState::new());
        let status = Arc::new(Mutex::new(AudioStatus {
            source: initial_audio.source,
            active_device: String::new(),
            sample_rate: 48000,
            running: false,
            silent: true,
            permission_required: false,
            error: None,
        }));
        let params = Arc::new(Mutex::new(DspParams {
            bar_count,
            gain: initial_audio.gain,
            smoothing: initial_audio.smoothing,
            noise_floor: initial_audio.noise_floor,
            soft_clip: initial_audio.soft_clip,
            sample_rate: 48000.0,
        }));
        let source_mode = Arc::new(Mutex::new(initial_audio.source));
        let visible = Arc::new(AtomicBool::new(true));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let worker_shared = Arc::clone(&shared);
        let worker_status = Arc::clone(&status);
        let worker_params = Arc::clone(&params);
        let worker_source = Arc::clone(&source_mode);
        let worker_visible = Arc::clone(&visible);
        let worker_stop = Arc::clone(&stop_flag);

        let worker = thread::Builder::new()
            .name("star-spectrum-dsp".to_string())
            .spawn(move || {
                let mut analyzer = SpectrumAnalyzer::new();
                let mut bars = Vec::with_capacity(128);
                let mut phase = 0.0_f32;
                let mut start_instant = Instant::now();
                let frame_interval = Duration::from_micros(16_667); // ~60 Hz
                let mut silent_frames = 0_u32;

                while !worker_stop.load(Ordering::Relaxed) {
                    let tick_start = Instant::now();

                    if !worker_visible.load(Ordering::Relaxed) {
                        // Pause FFT & IPC emission when window is hidden for near-zero idle CPU.
                        thread::sleep(Duration::from_millis(80));
                        start_instant = Instant::now();
                        continue;
                    }

                    let mut p = *worker_params.lock().unwrap();
                    let src = *worker_source.lock().unwrap();
                    let active_sr = worker_shared.sample_rate.load(Ordering::Relaxed);
                    p.sample_rate = active_sr.max(8000) as f32;

                    let (peak, is_silent) = if src == AudioSourceType::TestSignal {
                        // Synthesized multi-band beat for offline color tuning.
                        let t = start_instant.elapsed().as_secs_f32();
                        let sr = p.sample_rate;
                        let beat = ((t * 2.0).fract() * -5.5).exp();
                        let snare = (((t + 0.25) * 1.0).fract() * -9.0).exp();
                        let buf = analyzer.time_buffer_mut();
                        for (i, sample) in buf.iter_mut().enumerate() {
                            let tt = phase + i as f32 / sr;
                            let bass = (2.0 * PI * 68.0 * tt).sin() * (0.35 + 0.65 * beat);
                            let mid = (2.0 * PI * (380.0 + 140.0 * (t * 0.7).sin()) * tt).sin()
                                * (0.18 + 0.35 * snare);
                            let high = (2.0 * PI * (3200.0 + 1800.0 * (t * 1.3).cos()) * tt).sin()
                                * (0.12 + 0.28 * beat * (t * 3.0).sin().abs());
                            let shimmer = (2.0 * PI * 8600.0 * tt).sin()
                                * (0.06 + 0.16 * (t * 2.4).cos().abs());
                            *sample = (bass + mid + high + shimmer) * 0.52;
                        }
                        phase = (phase + (FFT_SIZE as f32 * 0.25) / sr) % 10.0;
                        let pk = analyzer.process(p, &mut bars);
                        (pk, false)
                    } else {
                        let last_ms = worker_shared.last_audio_ms.load(Ordering::Relaxed);
                        let elapsed_ms = SharedAudioState::now_ms().saturating_sub(last_ms);
                        if last_ms == 0 || elapsed_ms > 85 {
                            // Silence decay guard (crucial for WASAPI loopback silence).
                            let pk = analyzer.decay_silence(p, &mut bars);
                            (pk, pk < 0.005)
                        } else {
                            if let Ok(ring) = worker_shared.ring.lock() {
                                ring.copy_latest(analyzer.time_buffer_mut());
                            }
                            let pk = analyzer.process(p, &mut bars);
                            (pk, pk < 0.005)
                        }
                    };

                    if let Some(err_msg) = worker_shared
                        .last_error
                        .lock()
                        .ok()
                        .and_then(|mut g| g.take())
                    {
                        if let Ok(mut st) = worker_status.lock() {
                            st.error = Some(err_msg);
                        }
                    }

                    if let Ok(mut st) = worker_status.lock() {
                        st.silent = is_silent;
                        st.sample_rate = active_sr;
                    }

                    if is_silent {
                        silent_frames = silent_frames.saturating_add(1);
                    } else {
                        silent_frames = 0;
                    }

                    // Throttle IPC slightly once completely settled in silence.
                    if silent_frames <= 30 || silent_frames % 6 == 0 {
                        let _ = app.emit_to(
                            "main",
                            "spectrum-frame",
                            SpectrumFrame {
                                bars: bars.clone(),
                                peak,
                                silent: is_silent,
                            },
                        );
                    }

                    let elapsed = tick_start.elapsed();
                    if elapsed < frame_interval {
                        thread::sleep(frame_interval - elapsed);
                    }
                }
            })
            .expect("failed to spawn DSP thread");

        let engine = Self {
            shared,
            capture: Mutex::new(None),
            status,
            params,
            source_mode,
            visible,
            stop_flag,
            worker: Mutex::new(Some(worker)),
        };

        let _ = engine.start_source(initial_audio.source, initial_audio.device_id.as_deref());
        engine
    }

    pub fn update_dsp_params(&self, audio: &AudioConfig, bar_count: usize) {
        if let Ok(mut p) = self.params.lock() {
            p.bar_count = bar_count.clamp(16, 128);
            p.gain = audio.gain;
            p.smoothing = audio.smoothing;
            p.noise_floor = audio.noise_floor;
            p.soft_clip = audio.soft_clip;
        }
    }

    pub fn set_visible(&self, is_visible: bool) {
        self.visible.store(is_visible, Ordering::Relaxed);
    }

    pub fn get_status(&self) -> AudioStatus {
        self.status.lock().unwrap().clone()
    }

    pub fn list_devices() -> Vec<AudioDeviceInfo> {
        #[cfg(target_os = "macos")]
        {
            macos::list_devices()
        }
        #[cfg(target_os = "windows")]
        {
            windows::list_devices()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Vec::new()
        }
    }

    pub fn start_source(&self, source: AudioSourceType, device_id: Option<&str>) -> Result<(), String> {
        // Stop existing stream first so audio devices never leak or collide.
        if let Ok(mut cap) = self.capture.lock() {
            *cap = None;
        }
        self.shared.reset();
        *self.source_mode.lock().unwrap() = source;

        match source {
            AudioSourceType::TestSignal => {
                if let Ok(mut st) = self.status.lock() {
                    st.source = source;
                    st.active_device = "测试节拍 (调试用)".to_string();
                    st.running = true;
                    st.silent = false;
                    st.permission_required = false;
                    st.error = None;
                }
                Ok(())
            }
            AudioSourceType::System => {
                #[cfg(target_os = "macos")]
                let res = macos::start_system_capture(Arc::clone(&self.shared));
                #[cfg(target_os = "windows")]
                let res = windows::start_system_capture(device_id, Arc::clone(&self.shared));
                #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                let res: Result<(PlatformCapture, String), String> =
                    Err("当前平台暂不支持系统音频内录".to_string());

                self.apply_capture_result(source, res)
            }
            AudioSourceType::Microphone => {
                #[cfg(target_os = "macos")]
                let res = macos::start_mic_capture(device_id, Arc::clone(&self.shared));
                #[cfg(target_os = "windows")]
                let res = windows::start_mic_capture(device_id, Arc::clone(&self.shared));
                #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                let res: Result<(PlatformCapture, String), String> =
                    Err("当前平台暂不支持麦克风采集".to_string());

                self.apply_capture_result(source, res)
            }
        }
    }

    fn apply_capture_result(
        &self,
        source: AudioSourceType,
        res: Result<(PlatformCapture, String), String>,
    ) -> Result<(), String> {
        match res {
            Ok((handle, dev_name)) => {
                if let Ok(mut cap) = self.capture.lock() {
                    *cap = Some(handle);
                }
                if let Ok(mut st) = self.status.lock() {
                    st.source = source;
                    st.active_device = dev_name;
                    st.running = true;
                    st.permission_required = false;
                    st.error = None;
                }
                Ok(())
            }
            Err(err) => {
                let needs_perm = err.contains("权限") || err.to_lowercase().contains("permission");
                if let Ok(mut st) = self.status.lock() {
                    st.source = source;
                    st.active_device = String::new();
                    st.running = false;
                    st.permission_required = needs_perm;
                    st.error = Some(err.clone());
                }
                Err(err)
            }
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Ok(mut cap) = self.capture.lock() {
            *cap = None;
        }
        if let Ok(mut worker) = self.worker.lock() {
            if let Some(handle) = worker.take() {
                let _ = handle.join();
            }
        }
    }
}
