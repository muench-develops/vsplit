use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use vsplit_core::{
    AudioBuffer, CancellationToken, Headroom, OutputFormat, Priority, Registry, SeparateRequest,
    Stem, list_runs, separate_file_recorded,
};

const RATE: u32 = 8_000;

fn fresh(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-runs").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_input(path: &Path) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..8_000 {
        let x = ((i % 100) * 100) as i16;
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
}

/// Separates `<out_dir>/<title>.wav` into vocals and instrumental with a fake model and
/// returns the sidecar path, its modification time set `age_secs` into the past.
fn run(out_dir: &Path, title: &str, naming: Option<&str>, age_secs: u64) -> PathBuf {
    let input = out_dir.join(format!("{title}.wav"));
    write_input(&input);
    let model = Registry::builtin().default_model().clone();
    let request = SeparateRequest {
        input,
        model: model.id.clone(),
        stems: vec![Stem::Vocals, Stem::Instrumental],
        format: Some(OutputFormat::Wav16),
        out_dir: out_dir.to_owned(),
        overwrite: true,
        max_memory_mb: Some(64),
        priority: Priority::default(),
        threads: None,
        naming: naming.map(str::to_owned),
        combine: false,
        device: Default::default(),
        headroom: Headroom::Off,
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        ensemble: Vec::new(),
        skip_silent: false,
        band_limits: Vec::new(),
        reuse: false,
        target_lufs: None,
    };
    let outcome = separate_file_recorded(
        &request,
        &[(model, 1.0)],
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![
                (Stem::Vocals, block.clone()),
                (Stem::Instrumental, block.clone()),
            ])
        },
        &Default::default(),
        &mut |_| {},
    )
    .unwrap();
    let sidecar = outcome.outputs.last().unwrap().clone();
    std::fs::File::options()
        .write(true)
        .open(&sidecar)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(age_secs))
        .unwrap();
    sidecar
}

#[test]
fn two_runs_are_listed_newest_first_with_their_stem_files() {
    let dir = fresh("two");
    let older = dir.join("older");
    std::fs::create_dir_all(&older).unwrap();
    run(&older, "first", None, 600);
    run(&dir, "second", Some("{title}/{stem}.{ext}"), 10);

    let list = list_runs(&dir).unwrap();

    assert_eq!(list.skipped, 0);
    let sources: Vec<&str> = list.runs.iter().map(|r| r.source.as_str()).collect();
    assert_eq!(sources, ["second", "first"]);
    let newest = &list.runs[0];
    assert_eq!(newest.format, OutputFormat::Wav16);
    assert_eq!(newest.models.len(), 1);
    assert!(newest.modified > list.runs[1].modified);
    let files: Vec<(&str, &Path, bool)> = newest
        .stems
        .iter()
        .map(|s| (s.stem.as_str(), s.path.as_path(), s.missing))
        .collect();
    let second = dir.join("second");
    assert_eq!(
        files,
        [
            ("vocals", second.join("vocals.wav").as_path(), false),
            (
                "instrumental",
                second.join("instrumental.wav").as_path(),
                false
            ),
        ]
    );
    assert_eq!(list.runs[1].stems[0].path, older.join("first_vocals.wav"));
}

#[test]
fn a_deleted_stem_is_marked_missing() {
    let dir = fresh("missing");
    run(&dir, "song", None, 0);
    std::fs::remove_file(dir.join("song_vocals.wav")).unwrap();

    let list = list_runs(&dir).unwrap();

    let missing: Vec<(&str, bool)> = list.runs[0]
        .stems
        .iter()
        .map(|s| (s.stem.as_str(), s.missing))
        .collect();
    assert_eq!(missing, [("vocals", true), ("instrumental", false)]);
}

#[test]
fn broken_sidecars_are_skipped_and_counted_other_json_is_ignored() {
    let dir = fresh("broken");
    run(&dir, "song", None, 0);
    std::fs::write(dir.join("broken.vsplit.json"), b"{ not json").unwrap();
    std::fs::write(dir.join("settings.json"), b"{}").unwrap();

    let list = list_runs(&dir).unwrap();

    assert_eq!(list.runs.len(), 1);
    assert_eq!(list.skipped, 1);
}

#[test]
fn a_missing_folder_is_an_error() {
    assert!(list_runs(&std::env::temp_dir().join("vsplit-runs-nowhere")).is_err());
}

#[test]
fn sidecars_without_stem_paths_use_the_default_names() {
    let dir = fresh("old");
    let sidecar = run(&dir, "song", None, 0);
    let mut json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    for file in json["files"].as_array_mut().unwrap() {
        file.as_object_mut().unwrap().remove("path");
    }
    std::fs::write(&sidecar, json.to_string()).unwrap();

    let list = list_runs(&dir).unwrap();

    let stems = &list.runs[0].stems;
    assert_eq!(stems[0].path, dir.join("song_vocals.wav"));
    assert!(stems.iter().all(|s| !s.missing));
}

#[cfg(windows)]
#[test]
fn linked_sub_folders_are_not_followed() {
    let dir = fresh("linked");
    let elsewhere = fresh("linked-target");
    run(&elsewhere, "secret", None, 0);
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(dir.join("link"))
        .arg(&elsewhere)
        .output()
        .unwrap()
        .status;
    assert!(status.success());

    let list = list_runs(&dir).unwrap();

    assert_eq!((list.runs.len(), list.skipped), (0, 0));
}
