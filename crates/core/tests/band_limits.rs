use std::f32::consts::TAU;
use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, BandLimit, CancellationToken, Error, Headroom, ModelId, Outcome, OutputFormat,
    Priority, Result, SeparateRequest, Stem, decode, separate_file_with,
};

const RATE: u32 = 16_000;
const FRAMES: usize = 80_000;

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-band").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tone(i: usize) -> f32 {
    let t = i as f32 / RATE as f32;
    0.4 * (TAU * 50.0 * t).sin() + 0.4 * (TAU * 2_000.0 * t).sin()
}

/// Stereo mix of a 50 Hz and a 2 kHz sine.
fn write_input(dir: &Path) -> PathBuf {
    let path = dir.join("song.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..FRAMES {
        writer.write_sample(tone(i)).unwrap();
        writer.write_sample(tone(i)).unwrap();
    }
    writer.finalize().unwrap();
    path
}

/// The fake model puts the whole mix into the vocals.
fn run(name: &str, band_limits: Vec<BandLimit>) -> Result<Outcome> {
    let dir = out_dir(name);
    let request = SeparateRequest {
        input: write_input(&dir),
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals, Stem::Residual],
        format: Some(OutputFormat::Wav32Float),
        out_dir: dir,
        overwrite: false,
        // Blocks of about 2.4 s, so the measured second spans a crossfade.
        max_memory_mb: Some(7),
        priority: Priority::default(),
        threads: None,
        naming: None,
        combine: false,
        device: Default::default(),
        headroom: Headroom::Off,
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        ensemble: Vec::new(),
        skip_silent: false,
        band_limits,
        reuse: false,
        target_lufs: None,
    };
    separate_file_with(
        &request,
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![(Stem::Vocals, block.clone())])
        },
        &Default::default(),
        &mut |_| {},
    )
}

/// Amplitude of the `hz` sine in one second of `samples` from frame 24 000 on.
fn amplitude(samples: &[f32], hz: f32) -> f32 {
    let window = &samples[24_000..24_000 + RATE as usize];
    let (mut re, mut im) = (0.0, 0.0);
    for (i, x) in window.iter().enumerate() {
        let phase = TAU * hz * i as f32 / RATE as f32;
        re += x * phase.cos();
        im += x * phase.sin();
    }
    2.0 * (re * re + im * im).sqrt() / window.len() as f32
}

fn db(ratio: f32) -> f32 {
    20.0 * ratio.log10()
}

fn highpass(stem: Stem, hz: f32) -> BandLimit {
    BandLimit {
        stem,
        highpass_hz: Some(hz),
        lowpass_hz: None,
    }
}

#[test]
fn highpass_removes_the_low_sine_from_the_stem_into_the_residual() {
    let outcome = run("highpass", vec![highpass(Stem::Vocals, 200.0)]).unwrap();

    let vocals = &decode(&outcome.outputs[0]).unwrap().channels()[0].clone();
    let residual = &decode(&outcome.outputs[1]).unwrap().channels()[0].clone();
    assert!(db(amplitude(vocals, 50.0) / 0.4) <= -20.0);
    assert!(db(amplitude(vocals, 2_000.0) / 0.4) > -1.0);
    for (i, (v, r)) in vocals.iter().zip(residual).enumerate() {
        assert!((v + r - tone(i)).abs() < 1e-4, "frame {i}");
    }
}

#[test]
fn invalid_band_limits_are_rejected() {
    let both = |hp, lp| BandLimit {
        stem: Stem::Vocals,
        highpass_hz: Some(hp),
        lowpass_hz: Some(lp),
    };
    let cases = [
        highpass(Stem::Vocals, 0.0),
        highpass(Stem::Vocals, -5.0),
        highpass(Stem::Vocals, f32::NAN),
        highpass(Stem::Vocals, 8_000.0),
        both(500.0, 300.0),
        both(300.0, 300.0),
        highpass(Stem::Bass, 100.0),
        highpass(Stem::Residual, 100.0),
        BandLimit {
            stem: Stem::Vocals,
            highpass_hz: None,
            lowpass_hz: None,
        },
    ];
    for (i, limit) in cases.into_iter().enumerate() {
        let result = run(&format!("invalid-{i}"), vec![limit]);
        assert!(
            matches!(result, Err(Error::InvalidParameter(_))),
            "{limit:?}: {result:?}"
        );
    }
    let twice = vec![highpass(Stem::Vocals, 100.0), highpass(Stem::Vocals, 200.0)];
    assert!(matches!(
        run("invalid-twice", twice),
        Err(Error::InvalidParameter(_))
    ));
}
