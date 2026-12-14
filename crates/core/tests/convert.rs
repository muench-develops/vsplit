use std::f32::consts::TAU;

use realfft::RealFftPlanner;
use vsplit_core::{AudioBuffer, Error, SampleRate, remix, resample};

fn rate(hz: u32) -> SampleRate {
    SampleRate::new(hz).unwrap()
}

fn sine(freq: f32, hz: u32, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| 0.5 * (TAU * freq * i as f32 / hz as f32).sin())
        .collect()
}

fn peak_hz(samples: &[f32], hz: u32) -> f32 {
    let mut input = samples.to_vec();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(input.len());
    let mut spectrum = fft.make_output_vec();
    fft.process(&mut input, &mut spectrum).unwrap();
    let bin = (0..spectrum.len())
        .max_by(|&a, &b| spectrum[a].norm().total_cmp(&spectrum[b].norm()))
        .unwrap();
    bin as f32 * hz as f32 / samples.len() as f32
}

#[test]
fn downsampling_keeps_frequency_and_length() {
    let input = AudioBuffer::new(rate(48_000), vec![sine(1_000.0, 48_000, 48_000); 2]).unwrap();

    let out = resample(&input, rate(44_100)).unwrap();

    assert_eq!(out.sample_rate(), rate(44_100));
    assert_eq!(out.num_channels(), 2);
    assert!(
        out.frames().abs_diff(44_100) <= 1,
        "frames {}",
        out.frames()
    );
    for ch in out.channels() {
        let peak = peak_hz(ch, 44_100);
        assert!((peak - 1_000.0).abs() <= 1.0, "peak at {peak} Hz");
    }
}

#[test]
fn round_trip_44k1_48k_44k1_has_small_error() {
    let original = sine(440.0, 44_100, 44_100);
    let input = AudioBuffer::new(rate(44_100), vec![original.clone()]).unwrap();

    let there = resample(&input, rate(48_000)).unwrap();
    let back = resample(&there, rate(44_100)).unwrap();

    assert!(back.frames().abs_diff(original.len()) <= 1);
    // Skip 1000 frames at each edge, where the band-limited filter has no full context.
    let core = 1_000..original.len() - 1_000;
    let rms = (core
        .clone()
        .map(|i| (back.channels()[0][i] - original[i]).powi(2))
        .sum::<f32>()
        / core.len() as f32)
        .sqrt();
    // Threshold: RMS error below -60 dBFS (1e-3) for a 0.5 amplitude 440 Hz sine.
    assert!(rms < 1e-3, "rms error {rms}");
}

#[test]
fn same_rate_returns_identical_buffer() {
    let input = AudioBuffer::new(rate(44_100), vec![sine(440.0, 44_100, 1_000)]).unwrap();
    assert_eq!(resample(&input, rate(44_100)).unwrap(), input);
}

#[test]
fn mono_to_stereo_duplicates_the_channel() {
    let mono = AudioBuffer::new(rate(44_100), vec![vec![0.1, -0.2, 0.3]]).unwrap();

    let stereo = remix(&mono, 2).unwrap();

    assert_eq!(
        stereo.channels(),
        &[vec![0.1, -0.2, 0.3], vec![0.1, -0.2, 0.3]]
    );
    assert_eq!(stereo.sample_rate(), rate(44_100));
}

#[test]
fn stereo_to_mono_averages_the_channels() {
    let stereo = AudioBuffer::new(
        rate(44_100),
        vec![vec![0.2, 0.4, -1.0], vec![0.0, 0.2, 1.0]],
    )
    .unwrap();

    let mono = remix(&stereo, 1).unwrap();

    assert_eq!(mono.channels(), &[vec![0.1, 0.3, 0.0]]);
}

#[test]
fn remix_to_same_channel_count_is_identity() {
    let stereo = AudioBuffer::new(rate(44_100), vec![vec![0.5], vec![-0.5]]).unwrap();
    assert_eq!(remix(&stereo, 2).unwrap(), stereo);
}

#[test]
fn unsupported_channel_layouts_are_rejected() {
    let stereo = AudioBuffer::new(rate(44_100), vec![vec![0.5], vec![-0.5]]).unwrap();
    assert_eq!(
        remix(&stereo, 6),
        Err(Error::UnsupportedRemix { from: 2, to: 6 })
    );
    assert_eq!(remix(&stereo, 0), Err(Error::NoChannels));
}

#[test]
fn empty_buffer_resamples_to_empty() {
    let input = AudioBuffer::new(rate(48_000), vec![vec![]; 2]).unwrap();
    let out = resample(&input, rate(44_100)).unwrap();
    assert_eq!((out.num_channels(), out.frames()), (2, 0));
}
