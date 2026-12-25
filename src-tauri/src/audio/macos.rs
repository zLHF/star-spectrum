use super::{AudioDeviceInfo, SharedAudioState};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[repr(C)]
struct MacSystemAudioHandle {
    _private: [u8; 0],
}

type AudioSampleCallback =
    extern "C" fn(samples: *const f32, count: usize, sample_rate: u32, user_data: *mut c_void);

extern "C" {
    fn macos_system_audio_start(
        callback: AudioSampleCallback,
        user_data: *mut c_void,
        out_sample_rate: *mut u32,
        out_backend: *mut i32,
        err_buf: *mut c_char,
        err_len: usize,
    ) -> *mut MacSystemAudioHandle;

    fn macos_system_audio_stop(handle: *mut MacSystemAudioHandle);
}

extern "C" fn tap_sample_cb(
    samples: *const f32,
    count: usize,
    sample_rate: u32,
    user_data: *mut c_void,
) {
    if samples.is_null() || count == 0 || user_data.is_null() {
        return;
    }
    let state = unsafe { &*(user_data as *const SharedAudioState) };
    let slice = unsafe { std::slice::from_raw_parts(samples, count) };
    state.push_mono(slice, sample_rate);
}

pub struct TapHandle {
    ptr: *mut MacSystemAudioHandle,
    _state_arc: Arc<SharedAudioState>,
}

unsafe impl Send for TapHandle {}

impl Drop for TapHandle {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { macos_system_audio_stop(self.ptr) };
            self.ptr = std::ptr::null_mut();
        }
    }
}

#[allow(dead_code)]
pub enum CaptureHandle {
    SystemTap(TapHandle),
    Microphone(Stream),
}

// `cpal::Stream` on macOS wraps CoreAudio handles; we only keep it alive and drop on stop.
unsafe impl Send for CaptureHandle {}

pub fn list_devices() -> Vec<AudioDeviceInfo> {
    let mut devices = vec![AudioDeviceInfo {
        id: "system:default".to_string(),
        name: "系统音频输出 (CoreAudio Process Tap)".to_string(),
        is_default: true,
        is_loopback: true,
    }];

    let host = cpal::default_host();
    let default_name = host
        .default_input_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();

    if let Ok(inputs) = host.input_devices() {
        for (idx, dev) in inputs.enumerate() {
            let name = dev.name().unwrap_or_else(|_| format!("麦克风 {}", idx + 1));
            let is_default = !default_name.is_empty() && name == default_name;
            devices.push(AudioDeviceInfo {
                id: format!("mic:{name}"),
                name,
                is_default,
                is_loopback: false,
            });
        }
    }
    devices
}

pub fn start_system_capture(state: Arc<SharedAudioState>) -> Result<(CaptureHandle, String), String> {
    let mut sr: u32 = 48000;
    let mut backend: i32 = 0;
    let mut err_buf = [0 as c_char; 512];
    let user_data = Arc::as_ptr(&state) as *mut c_void;

    let ptr = unsafe {
        macos_system_audio_start(
            tap_sample_cb,
            user_data,
            &mut sr,
            &mut backend,
            err_buf.as_mut_ptr(),
            err_buf.len(),
        )
    };

    if ptr.is_null() {
        let msg = unsafe { CStr::from_ptr(err_buf.as_ptr()) }
            .to_string_lossy()
            .trim()
            .to_string();
        return Err(if msg.is_empty() {
            "启动 macOS 系统音频内录失败，请检查“系统音频录音”权限".to_string()
        } else {
            msg
        });
    }

    state.sample_rate.store(sr.max(8000), Ordering::Relaxed);
    let backend_name = match backend {
        1 => "CoreAudio Process Tap".to_string(),
        2 => "ScreenCaptureKit".to_string(),
        _ => "macOS System Audio".to_string(),
    };

    Ok((
        CaptureHandle::SystemTap(TapHandle {
            ptr,
            _state_arc: state,
        }),
        backend_name,
    ))
}

pub fn start_mic_capture(
    device_id: Option<&str>,
    state: Arc<SharedAudioState>,
) -> Result<(CaptureHandle, String), String> {
    let host = cpal::default_host();
    let target_name = device_id.and_then(|s| s.strip_prefix("mic:")).unwrap_or("");

    let device = if !target_name.is_empty() {
        host.input_devices()
            .map_err(|e| format!("枚举麦克风失败: {e}"))?
            .find(|d| d.name().ok().as_deref() == Some(target_name))
            .or_else(|| host.default_input_device())
    } else {
        host.default_input_device()
    }
    .ok_or_else(|| "未找到可用的麦克风设备".to_string())?;

    let dev_name = device.name().unwrap_or_else(|_| "默认麦克风".to_string());
    let supported = device
        .default_input_config()
        .map_err(|e| format!("读取麦克风配置失败（请确认麦克风权限）: {e}"))?;

    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    state.sample_rate.store(sample_rate, Ordering::Relaxed);

    let err_state = Arc::clone(&state);
    let err_fn = move |err: cpal::StreamError| {
        let mut guard = err_state.last_error.lock().unwrap();
        *guard = Some(format!("麦克风流错误: {err}"));
    };

    let data_state = Arc::clone(&state);
    let stream = match sample_format {
        SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _| {
                push_interleaved_f32(data, channels, sample_rate, &data_state);
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            &config,
            move |data: &[i16], _| {
                let mut mono = [0.0f32; 1024];
                push_interleaved_i16(data, channels, sample_rate, &data_state, &mut mono);
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            &config,
            move |data: &[u16], _| {
                let mut mono = [0.0f32; 1024];
                push_interleaved_u16(data, channels, sample_rate, &data_state, &mut mono);
            },
            err_fn,
            None,
        ),
        other => return Err(format!("不支持的音频采样格式: {other:?}")),
    }
    .map_err(|e| format!("打开麦克风失败: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("启动麦克风采集失败: {e}"))?;

    Ok((CaptureHandle::Microphone(stream), dev_name))
}

fn push_interleaved_f32(data: &[f32], channels: usize, sr: u32, state: &SharedAudioState) {
    if channels <= 1 {
        state.push_mono(data, sr);
        return;
    }
    let frames = data.len() / channels;
    let inv = 1.0 / channels as f32;
    let mut mono = [0.0f32; 1024];
    let mut idx = 0;
    while idx < frames {
        let chunk = (frames - idx).min(mono.len());
        for i in 0..chunk {
            let base = (idx + i) * channels;
            let mut sum = 0.0;
            for c in 0..channels {
                sum += data[base + c];
            }
            mono[i] = sum * inv;
        }
        state.push_mono(&mono[..chunk], sr);
        idx += chunk;
    }
}

fn push_interleaved_i16(
    data: &[i16],
    channels: usize,
    sr: u32,
    state: &SharedAudioState,
    mono: &mut [f32; 1024],
) {
    let ch = channels.max(1);
    let frames = data.len() / ch;
    let inv = 1.0 / (ch as f32 * 32768.0);
    let mut idx = 0;
    while idx < frames {
        let chunk = (frames - idx).min(mono.len());
        for i in 0..chunk {
            let base = (idx + i) * ch;
            let mut sum = 0.0f32;
            for c in 0..ch {
                sum += data[base + c] as f32;
            }
            mono[i] = sum * inv;
        }
        state.push_mono(&mono[..chunk], sr);
        idx += chunk;
    }
}

fn push_interleaved_u16(
    data: &[u16],
    channels: usize,
    sr: u32,
    state: &SharedAudioState,
    mono: &mut [f32; 1024],
) {
    let ch = channels.max(1);
    let frames = data.len() / ch;
    let inv = 1.0 / (ch as f32 * 32768.0);
    let mut idx = 0;
    while idx < frames {
        let chunk = (frames - idx).min(mono.len());
        for i in 0..chunk {
            let base = (idx + i) * ch;
            let mut sum = 0.0f32;
            for c in 0..ch {
                sum += data[base + c] as f32 - 32768.0;
            }
            mono[i] = sum * inv;
        }
        state.push_mono(&mono[..chunk], sr);
        idx += chunk;
    }
}
