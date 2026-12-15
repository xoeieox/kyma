use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use log::{debug, error};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use super::SAMPLE_RATE;

/// Build and start a cpal input stream that pushes mono f32 samples at 16 kHz
/// into the provided ring buffer. Returns the stream handle (must be kept alive).
pub fn start_capture(buffer: Arc<Mutex<VecDeque<f32>>>) -> Result<Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or("No microphone found")?;

    let default_config = device
        .default_input_config()
        .map_err(|e| format!("Failed to get default input config: {}", e))?;

    let native_rate = default_config.sample_rate().0;
    let native_channels = default_config.channels() as usize;

    debug!(
        "[audio::capture] device={:?} native_rate={} channels={}",
        device.name().unwrap_or_default(),
        native_rate,
        native_channels
    );

    let config = StreamConfig {
        channels: default_config.channels(),
        sample_rate: default_config.sample_rate(),
        buffer_size: cpal::BufferSize::Default,
    };

    let resample_ratio = SAMPLE_RATE as f64 / native_rate as f64;
    let buf = buffer.clone();

    let stream = match default_config.sample_format() {
        SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                push_resampled(data, native_channels, resample_ratio, &buf);
            },
            |err| error!("[audio::capture] stream error: {}", err),
            None,
        ),
        SampleFormat::I16 => {
            let buf = buffer.clone();
            device.build_input_stream(
                &config,
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    let float_data: Vec<f32> =
                        data.iter().map(|&s| s as f32 / i16::MAX as f32).collect();
                    push_resampled(&float_data, native_channels, resample_ratio, &buf);
                },
                |err| error!("[audio::capture] stream error: {}", err),
                None,
            )
        }
        SampleFormat::U16 => {
            let buf = buffer.clone();
            device.build_input_stream(
                &config,
                move |data: &[u16], _: &cpal::InputCallbackInfo| {
                    let float_data: Vec<f32> = data
                        .iter()
                        .map(|&s| (s as f32 / u16::MAX as f32) * 2.0 - 1.0)
                        .collect();
                    push_resampled(&float_data, native_channels, resample_ratio, &buf);
                },
                |err| error!("[audio::capture] stream error: {}", err),
                None,
            )
        }
        fmt => return Err(format!("Unsupported sample format: {:?}", fmt)),
    }
    .map_err(|e| format!("Failed to build input stream: {}", e))?;

    stream
        .play()
        .map_err(|e| format!("Failed to start audio stream: {}", e))?;

    debug!("[audio::capture] stream started");
    Ok(stream)
}

/// Downmix to mono, then linearly resample to 16 kHz and push into the buffer.
fn push_resampled(
    data: &[f32],
    channels: usize,
    resample_ratio: f64,
    buffer: &Arc<Mutex<VecDeque<f32>>>,
) {
    // Downmix to mono by averaging channels
    let mono: Vec<f32> = data
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();

    if (resample_ratio - 1.0).abs() < 0.001 {
        // No resampling needed
        if let Ok(mut buf) = buffer.lock() {
            buf.extend(mono.iter());
        }
        return;
    }

    // Simple linear interpolation resampler.
    // TODO: Replace with rubato (sinc resampler) to eliminate aliasing at
    // large ratios (e.g. 44.1→16 kHz). Linear interp is good enough for
    // speech intelligibility but attenuates high frequencies non-uniformly.
    let input_len = mono.len();
    if input_len < 2 {
        return;
    }
    let output_len = (input_len as f64 * resample_ratio) as usize;
    let mut resampled = Vec::with_capacity(output_len);

    for i in 0..output_len {
        let src_pos = i as f64 / resample_ratio;
        let idx = src_pos as usize;
        let frac = (src_pos - idx as f64) as f32;
        let sample = if idx + 1 < input_len {
            mono[idx] * (1.0 - frac) + mono[idx + 1] * frac
        } else {
            mono[idx.min(input_len - 1)]
        };
        resampled.push(sample);
    }

    if let Ok(mut buf) = buffer.lock() {
        buf.extend(resampled.iter());
    }
}
