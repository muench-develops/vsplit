use std::path::{Path, PathBuf};

use assert_cmd::Command;

const MODEL: &str = "spleeter-2stems";

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vsplit-cli-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `vsplit` with an empty model cache and downloads switched off.
fn vsplit(cache: &Path) -> Command {
    let mut cmd = Command::cargo_bin("vsplit").unwrap();
    cmd.env("VSPLIT_CACHE_DIR", cache)
        .env("VSPLIT_OFFLINE", "1");
    cmd
}

fn stdout(cmd: &mut Command) -> String {
    let out = cmd.assert().success().get_output().stdout.clone();
    String::from_utf8(out).unwrap()
}

fn stderr_of_failure(cmd: &mut Command, code: i32) -> String {
    let out = cmd.assert().code(code).get_output().stderr.clone();
    String::from_utf8(out).unwrap()
}

fn write_tone(path: &Path, seconds: u32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..44_100 * seconds {
        let x = (std::f32::consts::TAU * 220.0 * i as f32 / 44_100.0).sin();
        writer.write_sample((x * 8000.0) as i16).unwrap();
        writer.write_sample((x * 8000.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn help_lists_commands_and_exit_codes() {
    let help = stdout(vsplit(&temp_dir("help")).arg("--help"));
    for word in ["separate", "models", "formats", "Exit codes"] {
        assert!(help.contains(word), "{word} missing in:\n{help}");
    }
}

#[test]
fn models_list_shows_license_install_state_and_default() {
    let out = stdout(vsplit(&temp_dir("models-list")).args(["models", "list"]));
    let line = out.lines().find(|l| l.contains(MODEL)).expect(&out);
    for word in ["MIT", "vocals", "not installed", "(default)"] {
        assert!(line.contains(word), "{word} missing in: {line}");
    }
}

#[test]
fn models_list_names_the_instrumental_alias() {
    let out = stdout(vsplit(&temp_dir("models-alias")).args(["models", "list"]));
    let line = out
        .lines()
        .find(|l| l.starts_with("htdemucs\t"))
        .expect(&out);
    assert!(line.contains("vocals,instrumental=residual\t"), "{line}");
}

#[test]
fn models_list_marks_installed_htdemucs_as_default() {
    let cache = temp_dir("htdemucs-default");
    let htdemucs =
        vsplit_core::model_info(&vsplit_core::ModelId::new("htdemucs").unwrap()).unwrap();
    std::fs::create_dir_all(cache.join("htdemucs")).unwrap();
    std::fs::write(cache.join("htdemucs").join(".sha256"), htdemucs.sha256).unwrap();
    let out = stdout(vsplit(&cache).args(["models", "list"]));
    let default: Vec<_> = out.lines().filter(|l| l.contains("(default)")).collect();
    assert_eq!(default.len(), 1, "{out}");
    assert!(default[0].starts_with("htdemucs (default)"), "{out}");
}

#[test]
fn analyze_prints_tempo_and_key_as_json() {
    let dir = temp_dir("analyze");
    let input = dir.join("tone.wav");
    write_tone(&input, 6);
    let out = stdout(vsplit(&dir).arg("analyze").arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    for field in ["bpm", "bpm_confidence", "key", "key_confidence"] {
        assert!(json.get(field).is_some(), "{field} missing in {out}");
    }
}

#[test]
fn stereo_prints_correlation_and_mono_loss_as_json() {
    let dir = temp_dir("stereo");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("stereo").arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["correlation"], 1.0, "{out}");
    assert_eq!(json["mono_loss_db"], 0.0, "{out}");
}

#[test]
fn levels_prints_peak_and_loudness_as_json() {
    let dir = temp_dir("levels");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("levels").arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["channels"], 2, "{out}");
    assert!(json["loudness_lufs"].is_f64(), "{out}");
}

#[test]
fn mix_writes_the_files_with_their_gain_into_one_file() {
    let dir = temp_dir("mix");
    let (vocals, music) = (dir.join("vocals.wav"), dir.join("music.wav"));
    write_tone(&vocals, 1);
    write_tone(&music, 1);
    let out = dir.join("karaoke.wav");
    let mut vocals_arg = vocals.into_os_string();
    vocals_arg.push(":-15");

    let printed = stdout(
        vsplit(&dir)
            .arg("mix")
            .arg(vocals_arg)
            .arg(&music)
            .arg("-o")
            .arg(&out),
    );

    assert_eq!(printed.trim(), out.display().to_string());
    assert!(out.is_file());
}

#[test]
fn dc_writes_the_centered_copy() {
    let dir = temp_dir("dc");
    let (song, out) = (dir.join("song.wav"), dir.join("song_dc.wav"));
    write_tone(&song, 1);

    let printed = stdout(vsplit(&dir).arg("dc").arg(&song).arg("-o").arg(&out));

    assert_eq!(printed.trim(), out.display().to_string());
    assert!(out.is_file());
}

#[test]
fn convert_writes_the_resampled_copy() {
    let dir = temp_dir("convert");
    let (song, out) = (dir.join("song.wav"), dir.join("song_48000.wav"));
    write_tone(&song, 1);

    let printed = stdout(vsplit(&dir).args([
        "convert".as_ref(),
        song.as_os_str(),
        "--rate".as_ref(),
        "48000".as_ref(),
        "--format".as_ref(),
        "wav24".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]));

    assert_eq!(printed.trim(), out.display().to_string());
    let spec = hound::WavReader::open(&out).unwrap().spec();
    assert_eq!((spec.sample_rate, spec.bits_per_sample), (48_000, 24));
}
#[test]
fn fade_writes_the_faded_copy() {
    let dir = temp_dir("fade");
    let (song, out) = (dir.join("song.wav"), dir.join("song_faded.wav"));
    write_tone(&song, 2);

    let printed = stdout(vsplit(&dir).args([
        "fade".as_ref(),
        song.as_os_str(),
        "--in".as_ref(),
        "5".as_ref(),
        "--out-ms".as_ref(),
        "20".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]));

    assert_eq!(printed.trim(), out.display().to_string());
    assert!(out.is_file());
}

#[test]
fn normalize_writes_the_copy_at_the_peak_target() {
    let dir = temp_dir("normalize");
    let (song, out) = (dir.join("song.wav"), dir.join("song_normalized.wav"));
    write_tone(&song, 2);

    let printed = stdout(vsplit(&dir).args([
        "normalize".as_ref(),
        song.as_os_str(),
        "--peak".as_ref(),
        "-1".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]));

    assert_eq!(printed.trim(), out.display().to_string());
    assert!(out.is_file());
}

#[test]
fn invert_writes_the_inverted_copy_of_one_channel() {
    let dir = temp_dir("invert");
    let (song, out) = (dir.join("song.wav"), dir.join("song_inverted.wav"));
    write_tone(&song, 2);

    let printed = stdout(vsplit(&dir).args([
        "invert".as_ref(),
        song.as_os_str(),
        "--channel".as_ref(),
        "1".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]));

    assert_eq!(printed.trim(), out.display().to_string());
    assert!(out.is_file());
}

#[test]
fn channels_writes_the_remapped_copy() {
    let dir = temp_dir("channels");
    let (song, out) = (dir.join("song.wav"), dir.join("song_swap.wav"));
    write_tone(&song, 2);

    let printed = stdout(vsplit(&dir).args([
        "channels".as_ref(),
        song.as_os_str(),
        "swap".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]));

    assert_eq!(printed.trim(), out.display().to_string());
    assert!(out.is_file());
}

#[test]
fn shift_writes_the_shifted_copy_also_for_negative_offsets() {
    let dir = temp_dir("shift");
    let (song, out) = (dir.join("song.wav"), dir.join("song_shifted.wav"));
    write_tone(&song, 1);

    let printed = stdout(vsplit(&dir).args([
        "shift".as_ref(),
        song.as_os_str(),
        "-10".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]));

    assert_eq!(printed.trim(), out.display().to_string());
    assert!(out.is_file());
}

#[test]
fn trim_writes_the_trimmed_copy() {
    let dir = temp_dir("trim");
    let (song, out) = (dir.join("song.wav"), dir.join("song_trimmed.wav"));
    write_tone(&song, 1);

    let printed = stdout(vsplit(&dir).args([
        "trim".as_ref(),
        song.as_os_str(),
        "--threshold-dbfs".as_ref(),
        "-50".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]));

    assert_eq!(printed.trim(), out.display().to_string());
    assert!(out.is_file());
}

#[test]
fn midside_writes_mid_and_side_next_to_the_input() {
    let dir = temp_dir("midside");
    let song = dir.join("song.wav");
    write_tone(&song, 1);

    let printed = stdout(vsplit(&dir).arg("midside").arg(&song));

    let expected = [dir.join("song_mid.wav"), dir.join("song_side.wav")];
    let lines: Vec<_> = printed.lines().map(PathBuf::from).collect();
    assert_eq!(lines, expected);
    assert!(expected.iter().all(|f| f.is_file()));
}

#[test]
fn clicks_prints_the_click_report_as_json() {
    let dir = temp_dir("clicks");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("clicks").arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["count"], 0, "{out}");
}

#[test]
fn bands_prints_the_octave_band_energy_as_json() {
    let dir = temp_dir("bands");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("bands").arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(json["bands"].is_array(), "{out}");
}

#[test]
fn cutoff_prints_the_effective_bandwidth_as_json() {
    let dir = temp_dir("cutoff");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("cutoff").arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(json["nyquist_hz"].as_f64().unwrap() > 0.0, "{out}");
}

#[test]
fn bleed_prints_the_correlation_of_two_files_as_json() {
    let dir = temp_dir("bleed");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("bleed").arg(&input).arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["correlation"], 1.0, "{out}");
}

#[test]
fn nulltest_prints_the_residual_as_json() {
    let dir = temp_dir("nulltest");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("nulltest").arg(&input).arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["residual_db"], serde_json::Value::Null, "{out}");
}

#[test]
fn compare_prints_sdr_against_the_reference_as_json() {
    let dir = temp_dir("compare");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("compare").arg(&input).arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(json["sdr_db"].as_f64().unwrap() >= 100.0, "{out}");
}

#[test]
fn align_prints_the_offset_of_two_files_as_json() {
    let dir = temp_dir("align");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("align").arg(&input).arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["offset_frames"], 0, "{out}");
}

#[test]
fn waveform_prints_min_max_buckets_as_json() {
    let dir = temp_dir("waveform");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(
        vsplit(&dir)
            .args(["waveform", "--buckets", "4"])
            .arg(&input),
    );
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["buckets"].as_array().map(Vec::len), Some(4), "{out}");
}

#[test]
fn loudness_prints_the_timeline_as_json() {
    let dir = temp_dir("loudness");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).args(["loudness", "--step", "0.5"]).arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["points"].as_array().map(Vec::len), Some(2), "{out}");
}

#[test]
fn regions_prints_audible_ranges_as_json() {
    let dir = temp_dir("regions");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(vsplit(&dir).arg("regions").arg(&input));
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        json["regions"],
        serde_json::json!([{ "start_s": 0.0, "end_s": 1.0 }]),
        "{out}"
    );
}

#[test]
fn regions_export_writes_one_file_per_region() {
    let dir = temp_dir("regions-export");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = stdout(
        vsplit(&dir)
            .arg("regions")
            .arg(&input)
            .arg("--export")
            .arg(&dir),
    );
    let expected = dir.join("tone_region_001.wav");
    assert_eq!(
        out.lines().map(PathBuf::from).collect::<Vec<_>>(),
        std::slice::from_ref(&expected)
    );
    assert!(expected.is_file());
}

#[test]
fn formats_lists_every_output_format() {
    let out = stdout(vsplit(&temp_dir("formats")).arg("formats"));
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        ["wav16", "wav24", "wav32f", "flac"]
    );
}

#[test]
fn usage_errors_exit_with_2() {
    let cache = temp_dir("usage");
    stderr_of_failure(vsplit(&cache).arg("explode"), 2);
    let err = stderr_of_failure(
        vsplit(&cache).args(["separate", "a.wav", "--stems", "kazoo"]),
        2,
    );
    assert!(err.contains("kazoo"), "{err}");
    let err = stderr_of_failure(
        vsplit(&cache).args(["separate", "a.wav", "--format", "mp3"]),
        2,
    );
    assert!(err.contains("mp3"), "{err}");
}

#[test]
fn missing_input_exits_with_1_and_names_the_file() {
    let dir = temp_dir("missing-input");
    let err = stderr_of_failure(
        vsplit(&dir)
            .args(["separate", "no-such-song.wav", "--out"])
            .arg(&dir),
        1,
    );
    assert!(err.contains("no-such-song.wav"), "{err}");
}

#[test]
fn unknown_model_exits_with_1() {
    let dir = temp_dir("unknown-model");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let err = stderr_of_failure(
        vsplit(&dir)
            .arg("separate")
            .arg(&input)
            .args(["--model", "no-such-model", "--out"])
            .arg(&dir),
        1,
    );
    assert!(err.contains("no-such-model"), "{err}");
}

#[test]
fn more_than_eight_shifts_exit_with_1_before_any_download() {
    let dir = temp_dir("shifts");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let err = stderr_of_failure(
        vsplit(&dir)
            .arg("separate")
            .arg(&input)
            .args(["--shifts", "9", "--out"])
            .arg(&dir),
        1,
    );
    assert!(err.contains("shifts must be at most 8"), "{err}");
}

#[test]
fn overlap_above_nine_tenths_exits_with_1_before_any_download() {
    let dir = temp_dir("overlap");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let err = stderr_of_failure(
        vsplit(&dir)
            .arg("separate")
            .arg(&input)
            .args(["--overlap", "0.95", "--out"])
            .arg(&dir),
        1,
    );
    assert!(err.contains("overlap must be from 0 to 0.9"), "{err}");
}

#[test]
fn wiener_iterations_on_a_waveform_model_exit_with_1_before_any_download() {
    let dir = temp_dir("wiener");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let err = stderr_of_failure(
        vsplit(&dir)
            .arg("separate")
            .arg(&input)
            .args(["--model", "htdemucs", "--wiener-iterations", "1", "--out"])
            .arg(&dir),
        1,
    );
    assert!(err.contains("htdemucs separates waveforms"), "{err}");
}

#[test]
fn target_lufs_out_of_range_exits_with_1_before_any_download() {
    let dir = temp_dir("target-lufs");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let err = stderr_of_failure(
        vsplit(&dir)
            .arg("separate")
            .arg(&input)
            .args(["--target-lufs", "-50", "--out"])
            .arg(&dir),
        1,
    );
    assert!(err.contains("target_lufs must be from -40 to 0"), "{err}");
}

#[test]
fn highpass_above_the_lowpass_of_a_stem_exits_with_1_before_any_download() {
    let dir = temp_dir("band-limits");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let err = stderr_of_failure(
        vsplit(&dir)
            .arg("separate")
            .arg(&input)
            .args([
                "--highpass",
                "vocals=500",
                "--lowpass",
                "vocals=300",
                "--out",
            ])
            .arg(&dir),
        1,
    );
    assert!(err.contains("highpass_hz of vocals must be below"), "{err}");
}

#[test]
fn ensemble_weights_that_do_not_add_up_exit_with_1_before_any_download() {
    let dir = temp_dir("ensemble-weights");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let err = stderr_of_failure(
        vsplit(&dir)
            .arg("separate")
            .arg(&input)
            .args(["--model", MODEL, "--model", MODEL, "--weights", "0.5,0.6"])
            .arg("--out")
            .arg(&dir),
        1,
    );
    assert!(err.contains("add up to 1"), "{err}");
}

#[test]
#[ignore = "needs network and the Spleeter model"]
fn separate_with_two_models_writes_the_averaged_stems_and_lists_both() {
    let dir = temp_dir("ensemble-e2e");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let out = dir.join("stems");

    let printed = stdout(
        Command::cargo_bin("vsplit")
            .unwrap()
            .arg("separate")
            .arg(&input)
            .args(["--model", MODEL, "--model", MODEL, "--stems", "vocals"])
            .arg("--out")
            .arg(&out),
    );

    let sidecar = printed.lines().last().unwrap();
    let info: serde_json::Value = serde_json::from_slice(&std::fs::read(sidecar).unwrap()).unwrap();
    assert_eq!(info["ensemble"].as_array().unwrap().len(), 2);
    assert_eq!(info["ensemble"][0]["weight"], 0.5);
}

#[test]
#[ignore = "needs network and the Spleeter model"]
fn separate_with_reuse_keeps_the_stems_of_the_same_run() {
    let dir = temp_dir("reuse-e2e");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let run = || {
        let mut cmd = Command::cargo_bin("vsplit").unwrap();
        cmd.arg("separate")
            .arg(&input)
            .args(["--model", MODEL, "--reuse", "--out"])
            .arg(dir.join("stems"));
        let out = cmd.assert().success().get_output().clone();
        (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    };

    let (first, first_err) = run();
    let (second, second_err) = run();

    assert!(!first_err.contains("reused existing stems"), "{first_err}");
    assert!(second_err.contains("reused existing stems"), "{second_err}");
    assert_eq!(first, second);
}

#[test]
fn download_fails_offline_with_1() {
    let err = stderr_of_failure(
        vsplit(&temp_dir("offline")).args(["models", "download", MODEL]),
        1,
    );
    assert!(err.contains(MODEL), "{err}");
}

#[test]
fn models_import_checks_the_checksum_and_installs_nothing_on_mismatch() {
    let dir = temp_dir("import");
    let file = dir.join("umx-hq.onnx");
    std::fs::write(&file, b"not the export").unwrap();

    let err = stderr_of_failure(
        vsplit(&dir).args(["models", "import", "umx-hq"]).arg(&file),
        1,
    );

    assert!(err.contains("checksum mismatch"), "{err}");
    assert!(!dir.join("umx-hq").exists());
}

#[test]
fn models_import_of_research_only_weights_needs_accept_license() {
    let dir = temp_dir("import-license");
    let file = dir.join("htdemucs.onnx");
    std::fs::write(&file, b"not the export").unwrap();

    let refused = stderr_of_failure(
        vsplit(&dir)
            .args(["models", "import", "htdemucs"])
            .arg(&file),
        1,
    );
    let accepted = stderr_of_failure(
        vsplit(&dir)
            .args(["models", "import", "htdemucs", "--accept-license"])
            .arg(&file),
        1,
    );

    assert!(refused.contains("--accept-license"), "{refused}");
    assert!(accepted.contains("checksum mismatch"), "{accepted}");
}

/// Downloads the real model (about 40 MB) into the user cache.
#[test]
#[ignore = "needs network and the Spleeter model"]
#[cfg(not(feature = "cuda"))]
fn separate_on_an_unavailable_device_runs_on_the_cpu_and_says_so() {
    let dir = temp_dir("separate-device");
    let input = dir.join("tone.wav");
    write_tone(&input, 1);
    let mut cmd = Command::cargo_bin("vsplit").unwrap();

    let out = cmd
        .arg("separate")
        .arg(&input)
        .args(["--model", MODEL, "--device", "cuda", "--out"])
        .arg(dir.join("stems"))
        .assert()
        .success()
        .get_output()
        .stderr
        .clone();

    let err = String::from_utf8(out).unwrap();
    assert!(
        err.contains("note: cuda unavailable (not compiled in), running on the CPU"),
        "{err}"
    );
    assert!(
        err.contains("instrumental: ") && err.contains(" LUFS, ") && err.contains(" dBTP"),
        "{err}"
    );
}

#[test]
#[ignore = "needs network and the Spleeter model"]
fn separate_writes_requested_stems_as_flac() {
    let dir = temp_dir("separate-e2e");
    let input = dir.join("tone.wav");
    write_tone(&input, 3);
    let out_dir = dir.join("stems");
    let mut cmd = Command::cargo_bin("vsplit").unwrap();
    let out = stdout(
        cmd.arg("separate")
            .arg(&input)
            .args([
                "--model",
                MODEL,
                "--stems",
                "vocals,instrumental",
                "--format",
                "flac",
            ])
            .arg("--out")
            .arg(&out_dir),
    );
    for stem in ["vocals", "instrumental"] {
        let file = out_dir.join(format!("tone_{stem}.flac"));
        assert!(file.is_file(), "{} missing, stdout:\n{out}", file.display());
        assert!(out.contains(&*file.to_string_lossy()), "{out}");
    }
}

/// Downloads the real model (about 40 MB) into the user cache.
#[test]
#[ignore = "needs network and the Spleeter model"]
fn separate_combine_of_all_stems_is_close_to_the_original() {
    let dir = temp_dir("combine-e2e");
    let input = dir.join("tone.wav");
    write_tone(&input, 3);
    let mut cmd = Command::cargo_bin("vsplit").unwrap();
    stdout(
        cmd.arg("separate")
            .arg(&input)
            .args(["--model", MODEL, "--stems", "vocals,instrumental"])
            .args(["--combine", "--format", "wav32f", "--out"])
            .arg(&dir),
    );

    let read = |path: PathBuf, scale: f32| -> Vec<f32> {
        let mut reader = hound::WavReader::open(path).unwrap();
        match reader.spec().sample_format {
            hound::SampleFormat::Float => reader.samples::<f32>().map(Result::unwrap).collect(),
            hound::SampleFormat::Int => reader
                .samples::<i32>()
                .map(|s| s.unwrap() as f32 / scale)
                .collect(),
        }
    };
    let original = read(input, 32_768.0);
    let sum = read(dir.join("tone_vocals+instrumental.wav"), 1.0);
    assert_eq!(sum.len(), original.len());
    let peak = original
        .iter()
        .zip(&sum)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(peak < 1e-3, "peak difference {peak}");
}

#[test]
fn separate_help_offers_combine() {
    let help = stdout(vsplit(&temp_dir("separate-help")).args(["separate", "--help"]));
    assert!(help.contains("--combine"), "{help}");
}

#[test]
fn separate_and_batch_help_offer_reuse() {
    for command in ["separate", "batch"] {
        let help = stdout(vsplit(&temp_dir("reuse-help")).args([command, "--help"]));
        assert!(help.contains("--reuse"), "{help}");
    }
}

#[test]
fn batch_help_names_parallelism_naming_and_queue_file() {
    let help = stdout(vsplit(&temp_dir("batch-help")).args(["batch", "--help"]));
    for word in [
        "--jobs",
        "[default: 1]",
        "{title}/{stem}.{ext}",
        "vsplit-batch.json",
    ] {
        assert!(help.contains(word), "{word} missing in:\n{help}");
    }
}

#[test]
fn batch_prints_a_json_report_and_keeps_going_after_failures() {
    let dir = temp_dir("batch");
    let songs = dir.join("songs");
    std::fs::create_dir_all(&songs).unwrap();
    write_tone(&songs.join("a.wav"), 1);
    write_tone(&songs.join("b.wav"), 1);
    let out = dir.join("out");

    let output = vsplit(&dir.join("cache"))
        .arg("batch")
        .arg(&songs)
        .arg("--out")
        .arg(&out)
        .assert()
        .code(1)
        .get_output()
        .stdout
        .clone();

    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(report["counts"], serde_json::json!({ "failed": 2 }));
    assert!(
        report["entries"][1]["error"]
            .as_str()
            .unwrap()
            .contains("offline")
    );
    assert!(out.join("vsplit-batch.json").is_file());
}

#[test]
fn doctor_prints_a_readable_check_or_json() {
    let dir = temp_dir("doctor");
    let cache = dir.join("cache");
    let text = stdout(vsplit(&cache).args(["doctor", "--out"]).arg(&dir));
    assert!(text.contains("cpu"), "{text}");
    assert!(text.contains("not installed"), "{text}");
    assert!(text.contains("models download"), "{text}");

    let json = stdout(vsplit(&cache).args(["doctor", "--json", "--out"]).arg(&dir));
    let report: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["models"][0]["state"], "missing");
    assert_eq!(report["dirs"][1]["path"], dir.to_str().unwrap());
    assert_eq!(report["dirs"][1]["writable"], true);
}

#[test]
fn errors_name_a_fix() {
    let dir = temp_dir("hint");
    let empty = dir.join("empty.wav");
    std::fs::write(&empty, b"").unwrap();
    let err = stderr_of_failure(vsplit(&dir).arg("separate").arg(&empty), 1);
    assert!(err.contains("empty"), "{err}");
    assert!(err.contains("hint: "), "{err}");
}

#[test]
fn models_bench_rejects_a_bad_signal_length_before_any_download() {
    let cache = temp_dir("bench-args");

    let err = stderr_of_failure(
        vsplit(&cache).args(["models", "bench", MODEL, "--seconds", "0"]),
        1,
    );

    assert!(err.contains("seconds"), "{err}");
    assert!(!cache.join(MODEL).exists());
}

#[test]
#[ignore = "needs network and the Spleeter model"]
fn models_bench_measures_the_real_model_and_stores_the_result() {
    // Kept between runs so the model is downloaded only once.
    let cache = std::env::temp_dir().join("vsplit-cli-bench-cache");
    let _ = std::fs::remove_file(cache.join("benchmarks.json"));

    let printed = stdout(
        Command::cargo_bin("vsplit")
            .unwrap()
            .env("VSPLIT_CACHE_DIR", &cache)
            .args(["models", "bench", MODEL, "--seconds", "5"]),
    );

    let result: serde_json::Value = serde_json::from_str(&printed).unwrap();
    assert_eq!(result["model"], MODEL);
    assert_eq!(result["device"], "cpu");
    assert!(
        result["realtime_factor"].as_f64().unwrap() > 0.0,
        "{result}"
    );
    let stored = std::fs::read_to_string(cache.join("benchmarks.json")).unwrap();
    assert!(stored.contains(MODEL));
}

#[test]
fn runs_prints_one_row_per_recorded_run() {
    let dir = temp_dir("runs");
    std::fs::write(dir.join("song_vocals.wav"), b"").unwrap();
    let sidecar = dir.join("song.vsplit.json");
    let files = [("vocals", "song_vocals.wav"), ("drums", "song_drums.wav")]
        .map(|(stem, path)| serde_json::json!({ "stem": stem, "sha256": "00", "path": path }));
    let info = serde_json::json!({
        "vsplit_version": "0.1.0", "model": "spleeter-2stems", "model_sha256": "00",
        "stems": ["vocals"], "format": "wav16", "source_sha256": "00", "files": files
    });
    std::fs::write(&sidecar, info.to_string()).unwrap();
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_767_323_040);
    std::fs::File::options()
        .write(true)
        .open(&sidecar)
        .unwrap()
        .set_modified(modified)
        .unwrap();

    let out = stdout(vsplit(&dir).arg("runs").arg(&dir));

    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [format!(
            "2026-01-02 03:04 UTC\tsong\tspleeter-2stems\twav16\tvocals,drums (missing)\t{}",
            sidecar.display()
        )]
    );
}
