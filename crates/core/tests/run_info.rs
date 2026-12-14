use vsplit_core::{
    BandLimit, EnsembleInfo, Error, ModelId, OutputFormat, Registry, RunInfo, Stem, VERSION,
    check_wiener_iterations,
};

#[test]
fn sidecar_records_model_parameters_and_source_hash() {
    let dir = std::env::temp_dir().join("vsplit-run-info");
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("song.wav");
    std::fs::write(&input, b"abc").unwrap();
    let registry = Registry::builtin();
    let model = registry
        .get(&ModelId::new("spleeter-2stems").unwrap())
        .unwrap();
    let stems = [Stem::Vocals, Stem::Residual];

    let info = RunInfo::new(&input, model, &stems, OutputFormat::Wav24).unwrap();
    let path = info.write(&input, &dir, true).unwrap();
    let again = info.write(&input, &dir, false);

    assert_eq!(path, dir.join("song.vsplit.json"));
    let back: RunInfo = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(back, info);
    assert_eq!(info.vsplit_version, VERSION);
    assert_eq!(info.model, model.id);
    assert_eq!(info.model_sha256, model.sha256);
    assert_eq!(info.stems, stems);
    assert_eq!(info.format, OutputFormat::Wav24);
    assert_eq!(
        info.source_sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(again.err(), Some(Error::OutputExists(path)));
    assert_eq!(info.shifts, 0);
}

#[test]
fn sidecar_records_shifts_and_overlap_and_reads_older_files_without_them() {
    let registry = Registry::builtin();
    let mut info = serde_json::from_value::<RunInfo>(serde_json::json!({
        "vsplit_version": VERSION,
        "model": "spleeter-2stems",
        "model_sha256": registry.default_model().sha256,
        "stems": ["vocals"],
        "format": "wav16",
        "source_sha256": "00",
    }))
    .unwrap();
    assert_eq!(info.shifts, 0);
    assert_eq!(info.overlap, 0.25);
    assert_eq!(info.wiener_iterations, 0);

    info.shifts = 2;
    info.overlap = 0.5;
    info.wiener_iterations = 1;
    let json = serde_json::to_value(&info).unwrap();

    assert_eq!(json["shifts"], 2);
    assert_eq!(json["overlap"], 0.5);
    assert_eq!(json["wiener_iterations"], 1);
}

#[test]
fn wiener_iterations_only_up_to_three_and_only_for_spectral_models() {
    for id in ["umx-hq", "spleeter-2stems"] {
        for n in 0..=3 {
            assert_eq!(check_wiener_iterations(n, &builtin(id)), Ok(()), "{id} {n}");
        }
        assert!(matches!(
            check_wiener_iterations(4, &builtin(id)),
            Err(Error::InvalidParameter(_))
        ));
    }
    assert_eq!(check_wiener_iterations(0, &builtin("htdemucs")), Ok(()));
    let Err(Error::InvalidParameter(hint)) = check_wiener_iterations(1, &builtin("htdemucs"))
    else {
        panic!("waveform model accepted wiener_iterations");
    };
    assert!(hint.contains("htdemucs separates waveforms"), "{hint}");
}

#[test]
fn sidecar_names_the_band_limits() {
    let registry = Registry::builtin();
    let mut info = serde_json::from_value::<RunInfo>(serde_json::json!({
        "vsplit_version": VERSION,
        "model": "spleeter-2stems",
        "model_sha256": registry.default_model().sha256,
        "stems": ["vocals"],
        "format": "wav16",
        "source_sha256": "00",
    }))
    .unwrap();
    assert!(info.band_limits.is_empty());

    info.band_limits = vec![BandLimit {
        stem: Stem::Vocals,
        highpass_hz: Some(120.0),
        lowpass_hz: None,
    }];
    let json = serde_json::to_value(&info).unwrap();

    assert_eq!(
        json["band_limits"],
        serde_json::json!([{ "stem": "vocals", "highpass_hz": 120.0 }])
    );
}

fn builtin(id: &str) -> vsplit_core::ModelInfo {
    Registry::builtin()
        .get(&ModelId::new(id).unwrap())
        .unwrap()
        .clone()
}

#[test]
fn sidecar_records_the_license_of_the_model() {
    let dir = std::env::temp_dir().join("vsplit-run-info-license");
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("song.wav");
    std::fs::write(&input, b"abc").unwrap();
    let htdemucs = builtin("htdemucs");

    let info = RunInfo::new(&input, &htdemucs, &[Stem::Vocals], OutputFormat::Wav24).unwrap();
    let json = serde_json::to_value(&info).unwrap();

    assert_eq!(json["license"], htdemucs.license);
    assert_eq!(json["commercial_use"], false);
    assert!(
        json["license_note"]
            .as_str()
            .unwrap()
            .contains("facebookresearch/demucs#327")
    );
}

#[test]
fn ensemble_entries_record_the_license_of_their_model() {
    let umx = builtin("umx-hq");

    let json = serde_json::to_value(EnsembleInfo::new(&umx, 0.5)).unwrap();

    assert_eq!(json["license"], "MIT");
    assert_eq!(json["commercial_use"], true);
    assert_eq!(json["license_note"], umx.license_note.unwrap());
}

#[test]
fn older_sidecars_without_license_stay_readable() {
    let old = serde_json::json!({
        "vsplit_version": VERSION,
        "model": "spleeter-2stems",
        "model_sha256": "00",
        "stems": ["vocals"],
        "format": "wav16",
        "source_sha256": "00",
        "ensemble": [{ "model": "umx-hq", "model_sha256": "00", "weight": 1.0 }],
    });

    let info = serde_json::from_value::<RunInfo>(old.clone()).unwrap();

    assert_eq!(info.licensing.commercial_use, None);
    assert_eq!(
        serde_json::to_value(&info).unwrap()["ensemble"],
        old["ensemble"]
    );
    assert!(
        serde_json::to_value(&info)
            .unwrap()
            .get("commercial_use")
            .is_none()
    );
}
