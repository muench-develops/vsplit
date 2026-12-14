use std::path::{Path, PathBuf};

use vsplit_core::{Error, ModelCache, ModelId, Registry, decode, doctor};

fn workspace(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("doctor-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// A valid WAV header without a single sample.
fn empty_wav(dir: &Path) -> PathBuf {
    let path = dir.join("silence.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    hound::WavWriter::create(&path, spec)
        .unwrap()
        .finalize()
        .unwrap();
    path
}

#[test]
fn errors_have_a_snake_case_code_and_a_hint() {
    let oom = Error::OutOfMemory;
    assert_eq!(oom.code(), "out_of_memory");
    assert!(oom.hint().contains("max_memory_mb"), "{}", oom.hint());
    assert_eq!(
        Error::UnknownModel(ModelId::new("nope").unwrap()).code(),
        "unknown_model"
    );
    let report = serde_json::to_value(oom.report()).unwrap();
    assert_eq!(report["code"], "out_of_memory");
    assert_eq!(report["message"], oom.to_string());
    assert_eq!(report["hint"], oom.hint());
}

#[test]
fn unreadable_short_and_protected_files_get_clear_errors() {
    let dir = workspace("files");
    let table = [
        (dir.join("missing.wav"), "open", "path"),
        (
            write(&dir, "noise.wav", b"not audio at all"),
            "unsupported_format",
            "convert",
        ),
        (write(&dir, "empty.mp3", b""), "empty_audio", "length"),
        (empty_wav(&dir), "empty_audio", "length"),
        (
            write(&dir, "song.m4p", b"\0\0\0\x20ftypM4P "),
            "unsupported_format",
            "copy-protected",
        ),
    ];
    for (path, code, hint) in table {
        let err = decode(&path).unwrap_err();
        assert_eq!(err.code(), code, "{}: {err}", path.display());
        assert!(
            err.hint().contains(hint),
            "{}: {}",
            path.display(),
            err.hint()
        );
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(err.to_string().contains(name), "{err}");
    }
}

#[test]
fn doctor_reports_hardware_providers_cache_and_write_access() {
    let dir = workspace("report");
    let cache_dir = dir.join("cache");
    let registry = Registry::builtin();
    let model = &registry.models()[0];
    let not_a_dir = write(&dir, "file.txt", b"");
    let run = || {
        doctor(
            &registry,
            &ModelCache::new(&cache_dir),
            &[dir.clone(), not_a_dir.clone()],
        )
    };
    let state = |report: &vsplit_core::DoctorReport| {
        let entry = report.models.iter().find(|m| m.id == model.id).unwrap();
        serde_json::to_value(entry.state).unwrap()
    };

    let report = run();

    assert!(report.cpu.cores >= 1);
    assert!(!report.cpu.arch.is_empty());
    assert!(report.memory_mb > 0);
    let cpu = report.providers.iter().find(|p| p.name == "cpu").unwrap();
    assert!(cpu.available && cpu.enabled);
    for (gpu, compiled_in) in [
        ("directml", cfg!(feature = "directml")),
        ("cuda", cfg!(feature = "cuda")),
    ] {
        let gpu = report.providers.iter().find(|p| p.name == gpu).unwrap();
        assert_eq!(gpu.enabled, compiled_in, "{gpu:?}");
    }
    assert_eq!(report.models.len(), registry.models().len());
    assert_eq!(state(&report), "missing");
    let writable: Vec<bool> = report.dirs.iter().map(|d| d.writable).collect();
    assert_eq!(writable, [true, true, false]);
    assert_eq!(report.dirs[0].path, cache_dir);
    assert!(report.dirs[2].problem.is_some());
    assert!(!report.advice.is_empty());
    // Only file.txt: the probe file is gone and the missing cache was not created.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

    let marker = cache_dir.join(model.id.as_str()).join(".sha256");
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, &model.sha256).unwrap();
    assert_eq!(state(&run()), "installed");
    std::fs::write(&marker, "0000").unwrap();
    assert_eq!(state(&run()), "checksum_mismatch");

    let json = serde_json::to_value(run()).unwrap();
    for key in [
        "vsplit_version",
        "cpu",
        "memory_mb",
        "providers",
        "models",
        "dirs",
        "advice",
    ] {
        assert!(json.get(key).is_some(), "{key}");
    }
}
