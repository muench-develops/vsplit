use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, Error, OutputFormat, SampleRate, Stem, Tags, peak_dbfs, residual, verify_stems,
    write_stem,
};

fn buffer(rate: u32, channels: Vec<Vec<f32>>) -> AudioBuffer {
    AudioBuffer::new(SampleRate::new(rate).unwrap(), channels).unwrap()
}

fn stereo(left: Vec<f32>, right: Vec<f32>) -> AudioBuffer {
    buffer(44_100, vec![left, right])
}

#[test]
fn residual_makes_the_stems_add_up_to_the_original() {
    let original = stereo(vec![0.5, -0.25, 0.1], vec![0.0, 0.3, -0.7]);
    let vocals = stereo(vec![0.2, 0.1, 0.0], vec![0.1, 0.1, 0.1]);
    let drums = stereo(vec![0.1, -0.4, 0.3], vec![0.0, 0.0, -0.2]);

    let rest = residual(&original, &[&vocals, &drums]).unwrap();

    assert_eq!(rest.sample_rate(), original.sample_rate());
    for ch in 0..2 {
        for i in 0..3 {
            let sum = vocals.channels()[ch][i] + drums.channels()[ch][i] + rest.channels()[ch][i];
            assert!((sum - original.channels()[ch][i]).abs() < 1e-6);
        }
    }
}

#[test]
fn residual_rejects_stems_that_do_not_line_up() {
    let original = stereo(vec![0.0; 4], vec![0.0; 4]);
    let shorter = stereo(vec![0.0; 3], vec![0.0; 3]);
    let mono = buffer(44_100, vec![vec![0.0; 4]]);
    let other_rate = buffer(48_000, vec![vec![0.0; 4], vec![0.0; 4]]);

    assert_eq!(
        residual(&original, &[&original, &shorter]).err(),
        Some(Error::StemMismatch(1))
    );
    assert_eq!(
        residual(&original, &[&mono]).err(),
        Some(Error::StemMismatch(0))
    );
    assert_eq!(
        residual(&original, &[&other_rate]).err(),
        Some(Error::StemMismatch(0))
    );
}

#[test]
fn peak_level_is_in_dbfs() {
    let half = stereo(vec![0.1, -0.5], vec![0.25, 0.0]);

    assert!((peak_dbfs(&half) - -6.0206).abs() < 1e-3);
    assert_eq!(
        peak_dbfs(&stereo(vec![0.0; 2], vec![0.0; 2])),
        f64::NEG_INFINITY
    );
}

fn write(dir: &Path, buf: &AudioBuffer, stem: Stem) -> PathBuf {
    write_stem(
        buf,
        Path::new("song.wav"),
        stem,
        OutputFormat::Wav32Float,
        &Tags::default(),
        dir,
        true,
    )
    .unwrap()
}

#[test]
fn verify_stems_reports_the_residual_level_of_written_files() {
    let dir = std::env::temp_dir().join("vsplit-verify-stems");
    std::fs::create_dir_all(&dir).unwrap();
    let original = write(
        &dir,
        &stereo(vec![0.5, -0.5, 0.25], vec![0.1, 0.2, 0.3]),
        Stem::Other,
    );
    let vocals = write(
        &dir,
        &stereo(vec![0.25, -0.25, 0.0], vec![0.1, 0.0, 0.3]),
        Stem::Vocals,
    );
    // Off by 0.01 in one sample: the residual peaks at -40 dBFS.
    let rest = write(
        &dir,
        &stereo(vec![0.25, -0.25, 0.25], vec![0.0, 0.21, 0.0]),
        Stem::Instrumental,
    );

    let level = verify_stems(&original, &[vocals.clone(), rest]).unwrap();
    let missing = verify_stems(&original, &[vocals, dir.join("missing.wav")]);

    assert!((level - -40.0).abs() < 0.01, "{level}");
    assert!(missing.is_err());
}
