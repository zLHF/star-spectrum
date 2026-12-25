use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::f32::consts::PI;
use std::sync::Arc;

pub const FFT_SIZE: usize = 2048;
pub const RING_CAPACITY: usize = 16384;

/// Lock-free-friendly fixed-capacity circular sample buffer.
/// Protected by a lightweight Mutex only when accessed; zero allocations on push/read.
pub struct RingBuffer {
    buf: Vec<f32>,
    write_pos: usize,
    capacity: usize,
}

impl RingBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: vec![0.0; capacity],
            write_pos: 0,
            capacity,
        }
    }

    #[inline]
    pub fn push_slice(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let cap = self.capacity;
        for &s in samples {
            let clean = if s.is_finite() { s } else { 0.0 };
            self.buf[self.write_pos] = clean;
            self.write_pos += 1;
            if self.write_pos >= cap {
                self.write_pos = 0;
            }
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
        self.write_pos = 0;
    }

    /// Copies the most recent `dst.len()` samples in chronological order.
    pub fn copy_latest(&self, dst: &mut [f32]) {
        let n = dst.len().min(self.capacity);
        let start = (self.write_pos + self.capacity - n) % self.capacity;
        let first_len = (self.capacity - start).min(n);
        dst[..first_len].copy_from_slice(&self.buf[start..start + first_len]);
        if first_len < n {
            dst[first_len..n].copy_from_slice(&self.buf[..n - first_len]);
        }
        if n < dst.len() {
            dst[n..].fill(0.0);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DspParams {
    pub bar_count: usize,
    pub gain: f32,
    pub smoothing: f32,
    pub noise_floor: f32,
    pub soft_clip: bool,
    pub sample_rate: f32,
}

impl Default for DspParams {
    fn default() -> Self {
        Self {
            bar_count: 48,
            gain: 1.2,
            smoothing: 0.72,
            noise_floor: 0.02,
            soft_clip: true,
            sample_rate: 48000.0,
        }
    }
}

pub struct SpectrumAnalyzer {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    time_buf: Vec<f32>,
    fft_buf: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    magnitudes: Vec<f32>,
    smoothed: Vec<f32>,
    cached_bar_count: usize,
    cached_sample_rate: u32,
    bin_ranges: Vec<(usize, usize)>,
}

impl SpectrumAnalyzer {
    pub fn new() -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let scratch_len = fft.get_inplace_scratch_len();

        let window: Vec<f32> = (0..FFT_SIZE)
            .map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos()))
            .collect();

        let mut analyzer = Self {
            fft,
            window,
            time_buf: vec![0.0; FFT_SIZE],
            fft_buf: vec![Complex::new(0.0, 0.0); FFT_SIZE],
            scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            magnitudes: vec![0.0; FFT_SIZE / 2],
            smoothed: vec![0.0; 48],
            cached_bar_count: 0,
            cached_sample_rate: 0,
            bin_ranges: Vec::new(),
        };
        analyzer.ensure_layout(48, 48000.0);
        analyzer
    }

    pub fn time_buffer_mut(&mut self) -> &mut [f32] {
        &mut self.time_buf
    }

    fn ensure_layout(&mut self, bar_count: usize, sample_rate: f32) {
        let bars = bar_count.clamp(16, 128);
        let sr = sample_rate.clamp(8000.0, 192000.0) as u32;
        if self.cached_bar_count == bars && self.cached_sample_rate == sr {
            return;
        }
        self.cached_bar_count = bars;
        self.cached_sample_rate = sr;
        self.smoothed.resize(bars, 0.0);
        self.bin_ranges.clear();
        self.bin_ranges.reserve(bars);

        let min_freq = 32.0_f32;
        let max_freq = (sr as f32 * 0.45).min(16000.0_f32).max(2000.0);
        let log_min = min_freq.ln();
        let log_max = max_freq.ln();
        let freq_per_bin = sr as f32 / FFT_SIZE as f32;
        let half = FFT_SIZE / 2;

        for i in 0..bars {
            let t0 = i as f32 / bars as f32;
            let t1 = (i + 1) as f32 / bars as f32;
            let f0 = (log_min + (log_max - log_min) * t0).exp();
            let f1 = (log_min + (log_max - log_min) * t1).exp();
            let b0 = ((f0 / freq_per_bin).floor() as usize).clamp(1, half - 1);
            let b1 = ((f1 / freq_per_bin).ceil() as usize).clamp(b0 + 1, half);
            self.bin_ranges.push((b0, b1));
        }
    }

    /// Processes `self.time_buf` (filled prior to calling) and returns `(bars, peak)`.
    pub fn process(&mut self, params: DspParams, out_bars: &mut Vec<f32>) -> f32 {
        let bar_count = params.bar_count.clamp(16, 128);
        let sample_rate = if params.sample_rate.is_finite() && params.sample_rate > 1000.0 {
            params.sample_rate
        } else {
            48000.0
        };
        self.ensure_layout(bar_count, sample_rate);

        // Apply Hann window and populate complex FFT buffer.
        for i in 0..FFT_SIZE {
            let s = self.time_buf[i];
            let clean = if s.is_finite() { s } else { 0.0 };
            self.fft_buf[i] = Complex::new(clean * self.window[i], 0.0);
        }

        self.fft
            .process_with_scratch(&mut self.fft_buf, &mut self.scratch);

        // Window coherent gain compensation (Hann ~= 0.5)
        let norm = 2.0 / (FFT_SIZE as f32 * 0.5);
        for i in 0..(FFT_SIZE / 2) {
            let c = self.fft_buf[i];
            self.magnitudes[i] = (c.re * c.re + c.im * c.im).sqrt() * norm;
        }

        let gain = params.gain.clamp(0.2, 4.0);
        let smooth = params.smoothing.clamp(0.0, 0.95);
        let floor = params.noise_floor.clamp(0.0, 0.25);
        // Fast attack so beats feel snappy, controlled release to suppress jitter.
        let attack = 0.22 + (1.0 - smooth) * 0.65;
        let release = smooth;

        out_bars.resize(bar_count, 0.0);
        let mut frame_peak = 0.0_f32;

        for (i, &(b0, b1)) in self.bin_ranges.iter().enumerate() {
            let mut max_m = 0.0_f32;
            let mut sum_m = 0.0_f32;
            let count = (b1 - b0).max(1) as f32;
            for &m in &self.magnitudes[b0..b1] {
                if m > max_m {
                    max_m = m;
                }
                sum_m += m;
            }
            let avg_m = sum_m / count;
            // Blend peak and average energy for fuller musical feel across wide high bands.
            let raw = max_m * 0.62 + avg_m * 0.38;

            // Gentle perceptual tilt to keep highs lively while avoiding shrill clipping.
            let norm_idx = i as f32 / (bar_count.saturating_sub(1).max(1) as f32);
            let tilt = 0.85 + norm_idx * 0.95;

            // Compress dynamic range into visual 0..1 space.
            let db = 20.0 * (raw * tilt * gain + 1e-6).log10();
            let mut v = ((db + 52.0) / 50.0).max(0.0);

            // Noise gate suppresses ambient mic hiss / idle hum.
            if v < floor {
                v = 0.0;
            } else if floor > 0.0 {
                v = (v - floor) / (1.0 - floor).max(0.01);
            }

            // Soft-knee tanh anti-clipping limiter (防爆音).
            if params.soft_clip {
                v = (v * 1.15).tanh();
            } else {
                v = v.min(1.0);
            }

            if !v.is_finite() {
                v = 0.0;
            }

            let prev = self.smoothed[i];
            let next = if v > prev {
                prev + (v - prev) * attack
            } else {
                prev * release + v * (1.0 - release)
            };
            let clamped = if next < 0.002 { 0.0 } else { next.min(1.0) };
            self.smoothed[i] = clamped;
            out_bars[i] = clamped;
            if clamped > frame_peak {
                frame_peak = clamped;
            }
        }

        frame_peak
    }

    /// Feeds silence so bars smoothly decay to zero (used when audio callbacks pause on silence).
    pub fn decay_silence(&mut self, params: DspParams, out_bars: &mut Vec<f32>) -> f32 {
        self.time_buf.fill(0.0);
        self.process(params, out_bars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill_sine(buf: &mut [f32], freq: f32, sample_rate: f32, amp: f32) {
        for (i, s) in buf.iter_mut().enumerate() {
            *s = amp * (2.0 * PI * freq * i as f32 / sample_rate).sin();
        }
    }

    #[test]
    fn ring_buffer_preserves_order_on_wrap() {
        let mut rb = RingBuffer::new(6);
        rb.push_slice(&[1.0, 2.0, 3.0, 4.0]);
        rb.push_slice(&[5.0, 6.0, 7.0, 8.0]);
        let mut out = [0.0; 4];
        rb.copy_latest(&mut out);
        assert_eq!(out, [5.0, 6.0, 7.0, 8.0]);
    }

    #[test]
    fn sine_wave_peaks_in_expected_region() {
        let mut analyzer = SpectrumAnalyzer::new();
        let params = DspParams {
            bar_count: 48,
            gain: 1.0,
            smoothing: 0.0,
            noise_floor: 0.0,
            soft_clip: true,
            sample_rate: 48000.0,
        };
        let mut low_bars = Vec::new();
        fill_sine(analyzer.time_buffer_mut(), 120.0, 48000.0, 0.7);
        for _ in 0..8 {
            analyzer.process(params, &mut low_bars);
        }
        let low_peak = low_bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0;

        let mut high_bars = Vec::new();
        fill_sine(analyzer.time_buffer_mut(), 6000.0, 48000.0, 0.7);
        for _ in 0..12 {
            analyzer.process(params, &mut high_bars);
        }
        let high_peak = high_bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0;

        assert!(low_peak < 18, "expected low peak bin < 18, got {low_peak}");
        assert!(high_peak > 30, "expected high peak bin > 30, got {high_peak}");
    }

    #[test]
    fn soft_clip_prevents_overflow_and_nan() {
        let mut analyzer = SpectrumAnalyzer::new();
        let params = DspParams {
            bar_count: 32,
            gain: 4.0,
            smoothing: 0.1,
            noise_floor: 0.0,
            soft_clip: true,
            sample_rate: 48000.0,
        };
        let mut bars = Vec::new();
        fill_sine(analyzer.time_buffer_mut(), 440.0, 48000.0, 50.0);
        analyzer.time_buffer_mut()[10] = f32::NAN;
        analyzer.time_buffer_mut()[20] = f32::INFINITY;

        let peak = analyzer.process(params, &mut bars);
        assert!(peak.is_finite() && peak <= 1.0);
        for v in &bars {
            assert!(v.is_finite() && *v >= 0.0 && *v <= 1.0);
        }
    }

    #[test]
    fn silence_decays_to_zero() {
        let mut analyzer = SpectrumAnalyzer::new();
        let params = DspParams {
            bar_count: 32,
            gain: 1.5,
            smoothing: 0.7,
            noise_floor: 0.02,
            soft_clip: true,
            sample_rate: 48000.0,
        };
        let mut bars = Vec::new();
        fill_sine(analyzer.time_buffer_mut(), 1000.0, 48000.0, 0.8);
        for _ in 0..6 {
            analyzer.process(params, &mut bars);
        }
        let loud = bars.iter().copied().fold(0.0_f32, f32::max);
        assert!(loud > 0.3, "expected loud signal > 0.3, got {loud}");

        for _ in 0..45 {
            analyzer.decay_silence(params, &mut bars);
        }
        let quiet = bars.iter().copied().fold(0.0_f32, f32::max);
        assert!(quiet < 0.01, "expected decayed silence < 0.01, got {quiet}");
    }
}
