use std::cell::Cell;
use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, CancellationToken, DEFAULT_OVERLAP, Error, Estimate, Headroom, ModelId, ModelInfo,
    Outcome, OutputFormat, Priority, Registry, SeparateRequest, Stem, estimate_job, find_reusable,
    separate_file_recorded,
};

const RATE: u32 = 8_000;

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-reuse").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_input(dir: &Path) -> PathBuf {
    let path = dir.join("song.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..40_000 {
        let x = (i as f32 * 0.25).sin() * 0.5;
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
    path
}

fn model() -> ModelInfo {
    Registry::builtin().default_model().clone()
}

fn request(name: &str) -> SeparateRequest {
    let dir = out_dir(name);
    SeparateRequest {
        input: write_input(&dir),
        model: model().id,
        stems: vec![Stem::Vocals, Stem::Instrumental],
        format: Some(OutputFormat::Wav32Float),
        out_dir: dir,
        overwrite: true,
        max_memory_mb: Some(64),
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
        band_limits: Vec::new(),
        reuse: true,
        target_lufs: None,
    }
}

/// Runs `request` with a fake model that halves the mix per stem; `calls` counts its blocks.
fn run(request: &SeparateRequest, model: &ModelInfo, calls: &Cell<usize>) -> Outcome {
    separate_file_recorded(
        request,
        &[(model.clone(), 1.0)],
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            calls.set(calls.get() + 1);
            let half: Vec<Vec<f32>> = block
                .channels()
                .iter()
                .map(|c| c.iter().map(|x| x * 0.5).collect())
                .collect();
            let half = AudioBuffer::new(block.sample_rate(), half)?;
            Ok(vec![
                (Stem::Vocals, half.clone()),
                (Stem::Instrumental, half),
            ])
        },
        &Default::default(),
        &mut |_| {},
    )
    .unwrap()
}

const REUSED: &str = "reused existing stems";

#[test]
fn second_run_with_same_settings_reuses_the_stems() {
    let request = request("same");
    let calls = Cell::new(0);
    let first = run(&request, &model(), &calls);
    let computed = calls.replace(0);

    let second = run(&request, &model(), &calls);

    assert!(computed > 0);
    assert_eq!(calls.get(), 0);
    assert_eq!(second.outputs, first.outputs);
    assert_eq!(second.notes, vec![REUSED.to_owned()]);
    assert!(!first.notes.iter().any(|n| n == REUSED));
}

#[test]
fn reused_stems_come_with_their_levels() {
    let request = request("levels");
    let calls = Cell::new(0);
    let first = run(&request, &model(), &calls);

    let second = run(&request, &model(), &calls);

    let stems = |o: &Outcome| o.levels.iter().map(|l| l.stem.clone()).collect::<Vec<_>>();
    assert_eq!(stems(&second), stems(&first));
    for (old, new) in first.levels.iter().zip(&second.levels) {
        let close = |a: Option<f64>, b: Option<f64>| (a.unwrap() - b.unwrap()).abs() < 0.01;
        assert!(close(old.peak_dbfs, new.peak_dbfs), "{old:?} {new:?}");
        assert!(
            close(old.true_peak_dbtp, new.true_peak_dbtp),
            "{old:?} {new:?}"
        );
        assert!(
            close(old.loudness_lufs, new.loudness_lufs),
            "{old:?} {new:?}"
        );
    }
}

#[test]
fn without_reuse_the_stems_are_computed_again() {
    let mut request = request("off");
    let calls = Cell::new(0);
    run(&request, &model(), &calls);
    calls.set(0);

    request.reuse = false;
    run(&request, &model(), &calls);

    assert!(calls.get() > 0);
}

type Change = fn(&mut SeparateRequest, &mut ModelInfo);

#[test]
fn any_difference_computes_the_stems_again() {
    let changes: [(&str, Change); 8] = [
        ("shifts", |r, _| r.shifts = 1),
        ("overlap", |r, _| r.overlap = Some(0.5)),
        ("stems", |r, _| r.stems = vec![Stem::Vocals]),
        ("format", |r, _| r.format = Some(OutputFormat::Wav16)),
        ("combine", |r, _| r.combine = true),
        ("headroom", |r, _| r.headroom = Headroom::Normalize),
        ("skip-silent", |r, _| r.skip_silent = true),
        ("model-sha", |_, m| m.sha256 = "0".repeat(64)),
    ];
    for (name, change) in changes {
        let mut request = request(name);
        let mut model = model();
        let calls = Cell::new(0);
        run(&request, &model, &calls);
        calls.set(0);

        change(&mut request, &mut model);
        let outcome = run(&request, &model, &calls);

        assert!(calls.get() > 0, "{name}");
        assert!(!outcome.notes.iter().any(|n| n == REUSED), "{name}");
    }
}

#[test]
fn missing_or_changed_stem_file_computes_the_stems_again() {
    for edit in ["delete", "change"] {
        let request = request(edit);
        let calls = Cell::new(0);
        let first = run(&request, &model(), &calls);
        calls.set(0);
        let stem = &first.outputs[0];
        if edit == "delete" {
            std::fs::remove_file(stem).unwrap();
        } else {
            let mut bytes = std::fs::read(stem).unwrap();
            *bytes.last_mut().unwrap() ^= 1;
            std::fs::write(stem, bytes).unwrap();
        }

        run(&request, &model(), &calls);

        assert!(calls.get() > 0, "{edit}");
    }
}

#[test]
fn estimate_costs_nothing_when_the_stems_would_be_reused() {
    let request = request("estimate");
    let registry = Registry::builtin();
    assert_eq!(find_reusable(&request, &registry).unwrap(), None);
    run(&request, &model(), &Cell::new(0));

    let reused = find_reusable(&request, &registry).unwrap().unwrap();
    let estimate = estimate_job(
        &request.input,
        &model(),
        None,
        0,
        DEFAULT_OVERLAP,
        Some(1.0),
    )
    .unwrap()
    .reusing();

    assert_eq!(reused.notes, vec![REUSED.to_owned()]);
    assert_eq!(estimate.compute_seconds, Estimate::Known(0.0));
    assert!(estimate.note.contains("reuse"));
}

fn htdemucs_request(name: &str, stems: Vec<Stem>) -> (SeparateRequest, ModelInfo) {
    let htdemucs = Registry::builtin()
        .get(&ModelId::new("htdemucs").unwrap())
        .unwrap()
        .clone();
    let request = SeparateRequest {
        model: htdemucs.id.clone(),
        stems,
        ..request(name)
    };
    (request, htdemucs)
}

fn sidecar(outcome: &Outcome) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(outcome.outputs.last().unwrap()).unwrap()).unwrap()
}

#[test]
fn sidecar_notes_an_instrumental_that_is_the_residual() {
    let (aliased, htdemucs) = htdemucs_request("alias", vec![Stem::Vocals, Stem::Instrumental]);
    let aliased = run(&aliased, &htdemucs, &Cell::new(0));
    assert_eq!(
        sidecar(&aliased)["stem_aliases"],
        serde_json::json!({ "instrumental": "residual" })
    );

    let native = run(&request("native"), &model(), &Cell::new(0));
    assert!(sidecar(&native).get("stem_aliases").is_none());
}

#[test]
fn residual_next_to_an_aliased_instrumental_is_rejected() {
    let stems = vec![Stem::Vocals, Stem::Instrumental, Stem::Residual];
    let (request, htdemucs) = htdemucs_request("alias-twice", stems);
    let err = separate_file_recorded(
        &request,
        &[(htdemucs, 1.0)],
        &mut |_: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            unreachable!("rejected before the model runs")
        },
        &Default::default(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        matches!(&err, Error::InvalidParameter(m) if m.contains("residual")),
        "{err:?}"
    );
}

#[test]
fn outcome_tells_whether_the_models_allow_commercial_use() {
    let request = request("commercial");
    let calls = Cell::new(0);
    let free = ModelInfo {
        commercial_use: true,
        ..model()
    };
    let restricted = ModelInfo {
        commercial_use: false,
        ..model()
    };

    let computed = run(&request, &free, &calls);
    let reused = run(&request, &restricted, &calls);

    assert_eq!(computed.commercial_use, Some(true));
    assert_eq!(reused.notes, vec![REUSED.to_owned()]);
    assert_eq!(reused.commercial_use, Some(false));
}

#[test]
fn sidecar_without_license_from_an_older_version_is_reused() {
    let request = request("old-sidecar");
    let calls = Cell::new(0);
    let first = run(&request, &model(), &calls);
    let path = first.outputs.last().unwrap();
    let mut old = sidecar(&first);
    assert!(old.get("commercial_use").is_some());
    for key in ["license", "commercial_use", "license_note"] {
        old.as_object_mut().unwrap().remove(key);
    }
    std::fs::write(path, serde_json::to_vec(&old).unwrap()).unwrap();
    calls.set(0);

    let second = run(&request, &model(), &calls);

    assert_eq!(calls.get(), 0);
    assert_eq!(second.notes, vec![REUSED.to_owned()]);
}
