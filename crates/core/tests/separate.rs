use std::f32::consts::TAU;

use vsplit_core::{
    AudioBuffer, CancellationToken, DEFAULT_OVERLAP, Device, Error, ModelCache, ModelId, Priority,
    Registry, SampleRate, Separator, Stem, separate,
};

fn spleeter() -> vsplit_core::ModelInfo {
    Registry::builtin()
        .get(&ModelId::new("spleeter-2stems").unwrap())
        .unwrap()
        .clone()
}

#[test]
fn loading_a_model_without_stft_is_unsupported() {
    let mut model = spleeter();
    model.stft = None;

    let err = Separator::load(&model, std::path::Path::new("missing")).err();

    assert_eq!(err, Some(Error::UnsupportedModel(model.id)));
}

#[test]
fn loading_from_an_empty_directory_fails_with_inference_error() {
    let dir = std::env::temp_dir().join("vsplit-separate-empty");
    std::fs::create_dir_all(&dir).unwrap();

    let err = Separator::load(&spleeter(), &dir).err();

    assert!(matches!(err, Some(Error::Inference(_))), "{err:?}");
}

#[test]
fn a_waveform_model_loads_without_stft() {
    let dir = std::env::temp_dir().join("vsplit-separate-empty-demucs");
    std::fs::create_dir_all(&dir).unwrap();

    let err = Separator::load(&builtin("htdemucs"), &dir).err();

    assert!(matches!(err, Some(Error::Inference(_))), "{err:?}");
}

#[test]
fn every_load_in_a_process_reaches_the_model_files() {
    let dir = std::env::temp_dir().join("vsplit-separate-reload");
    std::fs::create_dir_all(&dir).unwrap();

    for _ in 0..2 {
        let err = Separator::load(&spleeter(), &dir).err().unwrap();
        assert!(!err.to_string().contains("environment"), "{err}");
    }
}

#[test]
fn device_defaults_to_cpu_and_parses_lowercase_names() {
    assert_eq!(Device::default(), Device::Cpu);
    for (name, device) in [
        ("cpu", Device::Cpu),
        ("directml", Device::Directml),
        ("cuda", Device::Cuda),
    ] {
        assert_eq!(
            serde_json::from_value::<Device>(name.into()).unwrap(),
            device
        );
    }
}

/// The default build has no GPU provider compiled in, so a GPU request must still load.
#[test]
#[ignore = "needs network and the Spleeter model"]
#[cfg(not(feature = "cuda"))]
fn unavailable_device_falls_back_to_cpu_and_says_so() {
    let model = spleeter();
    let cache = ModelCache::new(ModelCache::default_root().unwrap());
    let dir = cache.install(&model, |_, _| {}).unwrap();

    let separator =
        Separator::load_with(&model, &dir, Priority::default(), None, Device::Cuda).unwrap();

    let note = separator.fallback().expect("fallback note");
    assert!(note.contains("cuda") && note.contains("CPU"), "{note}");
    let cpu = Separator::load_with(&model, &dir, Priority::default(), None, Device::Cpu).unwrap();
    assert_eq!(cpu.fallback(), None);
}

/// Downloads the real model (about 40 MB) into the user cache.
/// Tolerance: the stems must add up to the input within 1e-3 (float rounding of STFT/iSTFT).
#[test]
#[ignore = "needs network and the Spleeter model"]
fn spleeter_separates_a_short_stereo_mix() {
    let model = spleeter();
    let cache = ModelCache::new(ModelCache::default_root().unwrap());
    let dir = cache.install(&model, |_, _| {}).unwrap();
    let mut separator = Separator::load(&model, &dir).unwrap();
    let rate = 44_100;
    // Longer than one segment, so the seams are part of the check.
    let len = 15 * rate;
    let tone = |freq: f32, i: usize| (TAU * freq * i as f32 / rate as f32).sin();
    // Harmonic "voice" with vibrato over a low bass line.
    let mix: Vec<f32> = (0..len)
        .map(|i| {
            let vibrato = 220.0 + 5.0 * (TAU * 5.0 * i as f32 / rate as f32).sin();
            0.3 * (1..6)
                .map(|h| tone(vibrato * h as f32, i) / h as f32)
                .sum::<f32>()
                + 0.3 * tone(55.0, i)
        })
        .collect();
    let input = AudioBuffer::new(
        SampleRate::new(rate as u32).unwrap(),
        vec![mix.clone(), mix.clone()],
    )
    .unwrap();

    let mut last_progress = 0.0;
    let stems = separate(
        &input,
        &mut separator,
        &[Stem::Vocals, Stem::Instrumental],
        DEFAULT_OVERLAP,
        &CancellationToken::new(),
        |p| last_progress = p,
    )
    .unwrap();

    assert_eq!(last_progress, 1.0);
    let (vocals, instrumental) = (&stems[0].1, &stems[1].1);
    assert_eq!(vocals.frames(), len);
    for (ch, original) in input.channels().iter().enumerate() {
        let worst = (0..len)
            .map(|i| {
                (vocals.channels()[ch][i] + instrumental.channels()[ch][i] - original[i]).abs()
            })
            .fold(0.0, f32::max);
        assert!(
            worst < 1e-3,
            "channel {ch}: stems differ from input by {worst}"
        );
    }
    let energy = |b: &AudioBuffer| b.channels()[0].iter().map(|x| x * x).sum::<f32>();
    assert!(energy(vocals) > 1.0, "vocals are silent");
    assert!(energy(instrumental) > 1.0, "instrumental is silent");

    let err = separate(
        &input,
        &mut separator,
        &[Stem::Drums],
        DEFAULT_OVERLAP,
        &CancellationToken::new(),
        |_| {},
    )
    .unwrap_err();
    assert_eq!(
        err,
        Error::UnsupportedStem {
            model: model.id,
            stem: Stem::Drums
        }
    );
}

const RATE: usize = 44_100;

/// Stereo test signal: a harmonic "voice", a bass line and a decaying click every half second.
fn synthetic_mix(len: usize) -> AudioBuffer {
    let tone = |freq: f32, i: usize| (TAU * freq * i as f32 / RATE as f32).sin();
    let mix: Vec<f32> = (0..len)
        .map(|i| {
            let click = (-((i % (RATE / 2)) as f32) / 400.0).exp() * tone(3_000.0, i);
            0.2 * (1..6)
                .map(|h| tone(220.0 * h as f32, i) / h as f32)
                .sum::<f32>()
                + 0.3 * tone(55.0, i)
                + 0.3 * click
        })
        .collect();
    AudioBuffer::new(
        SampleRate::new(RATE as u32).unwrap(),
        vec![mix.clone(), mix],
    )
    .unwrap()
}

fn builtin(name: &str) -> vsplit_core::ModelInfo {
    Registry::builtin()
        .get(&ModelId::new(name).unwrap())
        .unwrap()
        .clone()
}

/// Needs UMX-HQ exported with tools/export and imported into the user cache
/// (`vsplit models import umx-hq <file>`). Same tolerance as the Spleeter test.
#[test]
#[ignore = "needs the exported UMX-HQ model, see tools/export"]
fn umx_hq_separates_a_mix_into_four_stems_that_add_up() {
    let model = builtin("umx-hq");
    let cache = ModelCache::new(ModelCache::default_root().unwrap()).offline();
    let mut separator =
        Separator::load(&model, &cache.install(&model, |_, _| {}).unwrap()).unwrap();
    let len = 15 * RATE;
    let input = synthetic_mix(len);
    let all = [Stem::Vocals, Stem::Drums, Stem::Bass, Stem::Other];

    let stems = separate(
        &input,
        &mut separator,
        &all,
        DEFAULT_OVERLAP,
        &CancellationToken::new(),
        |_| {},
    )
    .unwrap();

    assert_eq!(stems.iter().map(|s| s.0).collect::<Vec<_>>(), all);
    for (ch, original) in input.channels().iter().enumerate() {
        let worst = (0..len)
            .map(|i| (stems.iter().map(|s| s.1.channels()[ch][i]).sum::<f32>() - original[i]).abs())
            .fold(0.0, f32::max);
        assert!(
            worst < 1e-3,
            "channel {ch}: stems differ from input by {worst}"
        );
    }
    let energy = |b: &AudioBuffer| b.channels()[0].iter().map(|x| x * x).sum::<f32>();
    let audible = stems.iter().filter(|s| energy(&s.1) > 1.0).count();
    assert!(audible >= 2, "the model put everything into one stem");
}

/// Needs HT-Demucs exported with tools/export (`--accept-license`) and imported into the
/// user cache (`vsplit models import htdemucs <file> --accept-license`).
#[test]
#[ignore = "needs the exported HT-Demucs model, see tools/export"]
fn htdemucs_separates_a_mix_into_four_stems() {
    demucs_separates_a_mix("htdemucs");
}

/// Like [`htdemucs_separates_a_mix_into_four_stems`] with `htdemucs-6s`.
#[test]
#[ignore = "needs the exported HT-Demucs 6-stems model, see tools/export"]
fn htdemucs_6s_separates_a_mix_into_six_stems_with_guitar_and_piano() {
    demucs_separates_a_mix("htdemucs-6s");
}

fn demucs_separates_a_mix(name: &str) {
    let model = builtin(name);
    let cache = ModelCache::new(ModelCache::default_root().unwrap()).offline();
    let mut separator =
        Separator::load(&model, &cache.install(&model, |_, _| {}).unwrap()).unwrap();
    // Longer than one 7.8 s model segment, so the output crosses a seam.
    let len = 10 * RATE;
    let input = synthetic_mix(len);

    let stems = separate(
        &input,
        &mut separator,
        &model.stems,
        DEFAULT_OVERLAP,
        &CancellationToken::new(),
        |_| {},
    )
    .unwrap();

    assert_eq!(stems.iter().map(|s| s.0).collect::<Vec<_>>(), model.stems);
    // Demucs predicts each waveform on its own, so the stems add up only roughly.
    for (ch, original) in input.channels().iter().enumerate() {
        let (mut error, mut energy) = (0.0, 0.0);
        for (i, x) in original.iter().enumerate() {
            let sum: f32 = stems.iter().map(|s| s.1.channels()[ch][i]).sum();
            error += (sum - x).powi(2);
            energy += x * x;
        }
        assert!(
            error < 0.1 * energy,
            "channel {ch}: error {error}, energy {energy}"
        );
    }
    let energy = |b: &AudioBuffer| b.channels()[0].iter().map(|x| x * x).sum::<f32>();
    let audible = stems.iter().filter(|s| energy(&s.1) > 1.0).count();
    assert!(audible >= 2, "the model put everything into one stem");
}
