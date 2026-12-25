use super::{AudioDeviceInfo, SharedAudioState};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[allow(dead_code)]
pub struct CaptureHandle(Stream);

// Kept alive on AudioEngine's Mutex and dropped cleanly when switching sources.
unsafe impl Send for CaptureHandle {}

pub fn list_devices() -> Vec<AudioDeviceInfo> {
    let mut devices = Vec::new();
    let host = cpal::default_host();

    let default_out_name = host
        .default_output_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();

    if let Ok(outputs) = host.output_devices() {
        for (idx, dev) in outputs.enumerate() {
            let name = dev.name().unwrap_or_else(|_| format!("输出设备 {}", idx + 1));
            let is_default = !default_out_name.is_empty() && name == default_out_name;
            devices.push(AudioDeviceInfo {
                id: format!("loopback:{name}"),
                name: format!("{name} (内录)"),
                is_default,
                is_loopback: true,
            });
        }
    }

    let default_in_name = host
        .default_input_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();

    if let Ok(inputs) = host.input_devices() {
        for (idx, dev) in inputs.enumerate() {
            let name = dev.name().unwrap_or_else(|_| format!("麦克风 {}", idx + 1));
            let is_default = !default_in_name.is_empty() && name == default_in_name;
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

/// Captures Windows system audio via WASAPI loopback (input stream opened on an output device).
pub fn start_system_capture(
    device_id: Option<&str>,
    state: Arc<SharedAudioState>,
) -> Result<(CaptureHandle, String), String> {
    let host = cpal::default_host();
    let target_name = device_id
        .and_then(|s| s.strip_prefix("loopback:"))
        .unwrap_or("");

    let device = if !target_name.is_empty() {
        host.output_devices()
            .map_err(|e| format!("枚举输出设备失败: {e}"))?
            .find(|d| d.name().ok().as_deref() == Some(target_name))
            .or_else(|| host.default_output_device())
    } else {
        host.default_output_device()
    }
    .ok_or_else(|| "未找到可用的系统音频输出设备".to_string())?;

    let dev_name = device.name().unwrap_or_else(|_| "默认输出设备".to_string());
    let supported = device
        .default_output_config()
        .map_err(|e| format!("读取系统输出配置失败: {e}"))?;

    let stream = build_capture_stream(&device, supported, state, "系统音频")?;
    Ok((CaptureHandle(stream), format!("{dev_name} (WASAPI 内录)")))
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

    let stream = build_capture_stream(&device, supported, state, "麦克风")?;
    Ok((CaptureHandle(stream), dev_name))
}

fn build_capture_stream(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    state: Arc<SharedAudioState>,
    label: &str,
) -> Result<Stream, String> {
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    state.sample_rate.store(sample_rate, Ordering::Relaxed);

    let err_label = label.to_string();
    let err_state = Arc::clone(&state);
    let err_fn = move |err: cpal::StreamError| {
        if let Ok(mut guard) = err_state.last_error.lock() {
            *guard = Some(format!("{err_label}音频流错误: {err}"));
        }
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
                push_interleaved_i16(data, channels, sample_rate, &data_state);
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            &config,
            move |data: &[u16], _| {
                push_interleaved_u16(data, channels, sample_rate, &data_state);
            },
            err_fn,
            None,
        ),
        other => return Err(format!("不支持的音频采样格式: {other:?}")),
    }
    .map_err(|e| format!("打开{label}流失败: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("启动{label}采集失败: {e}"))?;
    Ok(stream)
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

fn push_interleaved_i16(data: &[i16], channels: usize, sr: u32, state: &SharedAudioState) {
    let ch = channels.max(1);
    let frames = data.len() / ch;
    let inv = 1.0 / (ch as f32 * 32768.0);
    let mut mono = [0.0f32; 1024];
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

fn push_interleaved_u16(data: &[u16], channels: usize, sr: u32, state: &SharedAudioState) {
    let ch = channels.max(1);
    let frames = data.len() / ch;
    let inv = 1.0 / (ch as f32 * 32768.0);
    let mut mono = [0.0f32; 1024];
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
