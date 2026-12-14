use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, Error, OutputFormat, SampleRate, Stem, Tags, decode, list_output_formats,
    write_stem,
};

fn out_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo test signal whose values are exact multiples of 2^-15, so every format stores them losslessly.
fn signal() -> AudioBuffer {
    let ramp = |c: i32| (0..1000).map(move |i| ((i * 37 + c * 11) % 2001 - 1000) as f32 / 32768.0);
    AudioBuffer::new(
        SampleRate::new(44_100).unwrap(),
        vec![ramp(0).collect(), ramp(1).collect()],
    )
    .unwrap()
}

fn assert_close(a: &AudioBuffer, b: &AudioBuffer, tolerance: f32) {
    assert_eq!(a.sample_rate(), b.sample_rate());
    assert_eq!(a.num_channels(), b.num_channels());
    assert_eq!(a.frames(), b.frames());
    for (ca, cb) in a.channels().iter().zip(b.channels()) {
        for (x, y) in ca.iter().zip(cb) {
            assert!((x - y).abs() <= tolerance, "{x} vs {y}");
        }
    }
}

fn round_trip(tag: &str, format: OutputFormat, input: &AudioBuffer) -> AudioBuffer {
    let dir = out_dir(&format!("rt-{tag}-{format:?}"));
    let path = write_stem(
        input,
        Path::new("song.mp3"),
        Stem::Vocals,
        format,
        &Tags::default(),
        &dir,
        false,
    )
    .unwrap();
    decode(&path).unwrap()
}

#[test]
fn every_format_round_trips_exact_samples() {
    for format in list_output_formats() {
        assert_close(&round_trip("exact", *format, &signal()), &signal(), 0.0);
    }
}

#[test]
fn wav16_quantizes_within_one_step_and_clips() {
    let input = AudioBuffer::new(
        SampleRate::new(8_000).unwrap(),
        vec![vec![0.123_456, -0.987_654, 1.5, -1.5]],
    )
    .unwrap();
    let out = round_trip("clip", OutputFormat::Wav16, &input);

    assert_close(
        &out,
        &AudioBuffer::new(
            SampleRate::new(8_000).unwrap(),
            vec![vec![0.123_456, -0.987_654, 1.0, -1.0]],
        )
        .unwrap(),
        1.0 / 32768.0,
    );
}

#[test]
fn flac_is_lossless_at_24_bit_across_blocks() {
    let input = AudioBuffer::new(
        SampleRate::new(48_000).unwrap(),
        vec![
            (-2500..2500)
                .map(|i| i as f32 * 1677.0 / 8_388_608.0)
                .collect(),
        ],
    )
    .unwrap();

    assert_eq!(round_trip("lossless", OutputFormat::Flac, &input), input);
}

#[test]
fn file_name_is_input_stem_and_extension() {
    let dir = out_dir("naming");
    let input = Path::new("C:/music/My Song.m4a");

    let wav = write_stem(
        &signal(),
        input,
        Stem::Instrumental,
        OutputFormat::Wav24,
        &Tags::default(),
        &dir,
        false,
    );
    let flac = write_stem(
        &signal(),
        input,
        Stem::Drums,
        OutputFormat::Flac,
        &Tags::default(),
        &dir,
        false,
    );

    assert_eq!(wav.unwrap(), dir.join("My Song_instrumental.wav"));
    assert_eq!(flac.unwrap(), dir.join("My Song_drums.flac"));
}

#[test]
fn existing_file_is_kept_unless_overwrite() {
    let dir = out_dir("overwrite");
    let target = dir.join("a_vocals.wav");
    std::fs::write(&target, b"keep me").unwrap();
    let write = |overwrite| {
        write_stem(
            &signal(),
            Path::new("a.wav"),
            Stem::Vocals,
            OutputFormat::Wav16,
            &Tags::default(),
            &dir,
            overwrite,
        )
    };

    assert!(matches!(write(false), Err(Error::OutputExists(p)) if p == target));
    assert_eq!(std::fs::read(&target).unwrap(), b"keep me");
    assert_eq!(write(true).unwrap(), target);
    assert_close(&decode(&target).unwrap(), &signal(), 0.0);
}

#[test]
fn output_dir_must_be_an_existing_directory() {
    let dir = out_dir("validation");
    let file = dir.join("not-a-dir");
    std::fs::write(&file, b"x").unwrap();

    for bad in [dir.join("missing"), file] {
        let err = write_stem(
            &signal(),
            Path::new("a.wav"),
            Stem::Vocals,
            OutputFormat::Flac,
            &Tags::default(),
            &bad,
            false,
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::InvalidOutputDir(ref p) if *p == bad),
            "{err:?}"
        );
    }
}

#[test]
fn input_without_file_name_is_rejected() {
    let err = write_stem(
        &signal(),
        Path::new(".."),
        Stem::Vocals,
        OutputFormat::Flac,
        &Tags::default(),
        &out_dir("noname"),
        false,
    )
    .unwrap_err();

    assert!(matches!(err, Error::InvalidInputName(_)), "{err:?}");
}

#[test]
fn output_formats_are_listed_with_serde_names() {
    let names = serde_json::to_string(list_output_formats()).unwrap();

    assert_eq!(names, r#"["wav16","wav24","wav32f","flac"]"#);
}
