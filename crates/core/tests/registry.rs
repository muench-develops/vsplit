use std::collections::BTreeMap;

use vsplit_core::{
    Error, Estimate, ModelCache, ModelFilter, ModelId, Registry, Stem, list_models, model_info,
};

const VALID: &str = r#"
default = "a"

[[models]]
id = "a"
name = "Model A"
stems = ["vocals", "instrumental"]
sample_rate = 44100
bandwidth_hz = 22050
url = "https://example.org/a.tar.bz2"
sha256 = "d54561979bd2e08a51e7dbd99ac36bb47564e089eefd403636dbca93e811bba2"
license = "MIT"
commercial_use = true
strengths = "fast"
weaknesses = "low bandwidth"
sources = ["https://example.org/a-paper"]
realtime_factor = 0.05
memory_mb = 300
vram_mb = "unknown"

[[models]]
id = "b"
name = "Model B"
stems = ["drums"]
sample_rate = 44100
bandwidth_hz = 22050
url = "https://example.org/b.onnx"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
license = "CC BY-NC-SA 4.0"
commercial_use = false
license_note = "non-commercial only"
strengths = "drums"
weaknesses = "unknown"
sources = ["https://example.org/b"]
realtime_factor = "unknown"
memory_mb = 2000
vram_mb = 1000
"#;

fn id(s: &str) -> ModelId {
    ModelId::new(s).unwrap()
}

fn assert_manifest_error(toml: &str) {
    assert!(
        matches!(Registry::from_toml(toml), Err(Error::Manifest(_))),
        "must be rejected:\n{toml}"
    );
}

#[test]
fn parses_valid_manifest() {
    let registry = Registry::from_toml(VALID).unwrap();
    assert_eq!(registry.models().len(), 2);
    let a = registry.get(&id("a")).unwrap();
    assert_eq!(a.stems, [Stem::Vocals, Stem::Instrumental]);
    assert_eq!(a.sample_rate.get(), 44_100);
    assert_eq!(a.license, "MIT");
    assert!(a.commercial_use);
    let b = registry.get(&id("b")).unwrap();
    assert_eq!(b.license_note.as_deref(), Some("non-commercial only"));
    assert_eq!(registry.default_model().id, id("a"));
}

#[test]
fn rejects_missing_checksum() {
    let toml = VALID.replace(
        "sha256 = \"d54561979bd2e08a51e7dbd99ac36bb47564e089eefd403636dbca93e811bba2\"\n",
        "",
    );
    assert_manifest_error(&toml);
}

#[test]
fn rejects_malformed_checksum() {
    for bad in ["abc", &"g".repeat(64), &"A".repeat(64)] {
        assert_manifest_error(&VALID.replace(
            "d54561979bd2e08a51e7dbd99ac36bb47564e089eefd403636dbca93e811bba2",
            bad,
        ));
    }
}

#[test]
fn rejects_unknown_stem() {
    assert_manifest_error(&VALID.replace("[\"drums\"]", "[\"kazoo\"]"));
}

#[test]
fn rejects_empty_stems() {
    assert_manifest_error(&VALID.replace("[\"drums\"]", "[]"));
}

#[test]
fn rejects_non_https_url() {
    assert_manifest_error(&VALID.replace("https://example.org/b", "http://example.org/b"));
}

#[test]
fn model_without_url_is_import_only() {
    let registry =
        Registry::from_toml(&VALID.replace("url = \"https://example.org/b.onnx\"\n", "")).unwrap();
    assert_eq!(registry.get(&id("b")).unwrap().url, None);
}

#[test]
fn builtin_umx_hq_has_four_permissive_stems_and_no_download() {
    let umx = model_info(&id("umx-hq")).unwrap();
    assert_eq!(
        umx.stems,
        [Stem::Vocals, Stem::Drums, Stem::Bass, Stem::Other]
    );
    assert_eq!((umx.license.as_str(), umx.commercial_use), ("MIT", true));
    assert_eq!(umx.url, None, "exported locally, see tools/export");
    assert!(umx.stft.is_some());
}

#[test]
fn builtin_htdemucs_needs_license_acceptance_and_a_local_export() {
    use Stem::{Bass, Drums, Guitar, Other, Piano, Vocals};
    let four = [Drums, Bass, Other, Vocals];
    let six = [Drums, Bass, Other, Vocals, Guitar, Piano];
    for (name, stems) in [("htdemucs", &four[..]), ("htdemucs-6s", &six[..])] {
        let model = model_info(&id(name)).unwrap();
        assert_eq!(model.stems, stems, "{name}: order of the model's sources");
        assert!(!model.commercial_use, "{name}");
        assert!(model.requires_license_acceptance, "{name}");
        assert_eq!(
            model.url, None,
            "{name}: exported locally, see tools/export"
        );
        assert!(model.stft.is_none(), "{name}: waveform model");
        let note = model.license_note.as_deref().unwrap_or_default();
        assert!(note.contains("demucs#327"), "{name}: {note}");
    }
}

#[test]
fn only_models_that_ask_for_it_need_an_accepted_license() {
    let htdemucs = model_info(&id("htdemucs")).unwrap();
    let err = htdemucs.check_license(false).unwrap_err();

    assert_eq!(err, Error::LicenseNotAccepted(id("htdemucs")));
    assert_eq!(err.code(), "license_not_accepted");
    assert_eq!(htdemucs.check_license(true), Ok(()));
    assert_eq!(
        model_info(&id("umx-hq")).unwrap().check_license(false),
        Ok(())
    );
}

#[test]
fn license_acceptance_defaults_to_not_required() {
    let registry = Registry::from_toml(VALID).unwrap();
    assert!(!registry.get(&id("a")).unwrap().requires_license_acceptance);
}

#[test]
fn rejects_bandwidth_outside_nyquist() {
    for bad in ["0", "22051"] {
        assert_manifest_error(&VALID.replacen("22050", bad, 1));
    }
}

#[test]
fn rejects_duplicate_ids() {
    assert_manifest_error(&VALID.replace("id = \"b\"", "id = \"a\""));
}

#[test]
fn rejects_unknown_default() {
    assert_manifest_error(&VALID.replace("default = \"a\"", "default = \"zzz\""));
}

#[test]
fn rejects_unknown_fields() {
    assert_manifest_error(
        &VALID.replace("license = \"MIT\"", "license = \"MIT\"\nlicence = \"x\""),
    );
}

#[test]
fn default_model_is_configurable() {
    let mut registry = Registry::from_toml(VALID).unwrap();
    registry.set_default(&id("b")).unwrap();
    assert_eq!(registry.default_model().id, id("b"));
    assert_eq!(
        registry.set_default(&id("nope")),
        Err(Error::UnknownModel(id("nope")))
    );
    assert_eq!(registry.default_model().id, id("b"));
}

fn cache_with(name: &str, installed: &[&vsplit_core::ModelInfo]) -> ModelCache {
    let root =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("registry-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    for model in installed {
        let dir = root.join(model.id.as_str());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".sha256"), &model.sha256).unwrap();
    }
    ModelCache::new(root)
}

#[test]
fn preferred_model_becomes_default_only_when_installed() {
    let toml = VALID.replace("default = \"a\"", "default = \"a\"\npreferred = \"b\"");
    let registry = Registry::from_toml(&toml).unwrap();
    let b = registry.get(&id("b")).unwrap().clone();

    let missing = registry
        .clone()
        .prefer_installed(&cache_with("missing", &[]));
    assert_eq!(missing.default_model().id, id("a"));

    let installed = registry.prefer_installed(&cache_with("installed", &[&b]));
    assert_eq!(installed.default_model().id, id("b"));
}

#[test]
fn rejects_unknown_preferred_model() {
    assert_manifest_error(&VALID.replace("default = \"a\"", "default = \"a\"\npreferred = \"x\""));
}

#[test]
fn builtin_prefers_htdemucs_when_installed() {
    let registry = Registry::builtin();
    let htdemucs = registry.get(&id("htdemucs")).unwrap().clone();
    let preferred = registry.prefer_installed(&cache_with("builtin", &[&htdemucs]));
    assert_eq!(preferred.default_model().id, id("htdemucs"));
}

#[test]
fn models_without_instrumental_offer_it_as_alias_of_residual() {
    let registry = Registry::builtin();
    let htdemucs = registry.get(&id("htdemucs")).unwrap();
    assert_eq!(
        htdemucs.offered_stems(),
        [
            Stem::Drums,
            Stem::Bass,
            Stem::Other,
            Stem::Vocals,
            Stem::Instrumental
        ]
    );
    assert_eq!(
        htdemucs.stem_aliases(),
        BTreeMap::from([(Stem::Instrumental, Stem::Residual)])
    );
    let spleeter = registry.get(&id("spleeter-2stems")).unwrap();
    assert_eq!(spleeter.offered_stems(), spleeter.stems);
    assert!(spleeter.stem_aliases().is_empty());

    let filter = ModelFilter {
        stems: vec![Stem::Instrumental],
        ..Default::default()
    };
    assert!(registry.find(&filter).any(|m| m.id == id("htdemucs")));
}

#[test]
fn builtin_default_is_spleeter_2stems() {
    let registry = Registry::builtin();
    let default = registry.default_model();
    assert_eq!(default.id, id("spleeter-2stems"));
    assert_eq!(default.stems, [Stem::Vocals, Stem::Instrumental]);
    assert_eq!(default.sample_rate.get(), 44_100);
}

#[test]
fn list_models_exposes_license_and_commercial_use() {
    let models = list_models();
    assert!(!models.is_empty());
    for model in &models {
        assert!(!model.license.is_empty(), "{} lacks a license", model.id);
    }
}

#[test]
fn builtin_licenses_match_docs() {
    let docs = include_str!("../../../docs/models.md");
    for model in list_models() {
        let row = docs
            .lines()
            .find(|line| line.starts_with(&format!("| {}", model.name)))
            .unwrap_or_else(|| panic!("docs/models.md has no row for {:?}", model.name));
        assert!(
            row.contains(&model.license),
            "license of {} differs",
            model.id
        );
        assert!(
            row.contains(&format!("`commercial_use = {}`", model.commercial_use)),
            "commercial_use of {} differs",
            model.id
        );
    }
}

#[test]
fn parses_model_card_fields() {
    let registry = Registry::from_toml(VALID).unwrap();
    let a = registry.get(&id("a")).unwrap();
    assert_eq!(a.strengths, "fast");
    assert_eq!(a.weaknesses, "low bandwidth");
    assert_eq!(a.sources, ["https://example.org/a-paper"]);
    assert_eq!(a.realtime_factor, Estimate::Known(0.05));
    assert_eq!(a.memory_mb, Estimate::Known(300));
    assert_eq!(a.vram_mb, Estimate::Unknown);
    let b = registry.get(&id("b")).unwrap();
    assert_eq!(b.realtime_factor, Estimate::Unknown);
}

#[test]
fn rejects_missing_card_fields() {
    for line in [
        "strengths = \"fast\"
",
        "weaknesses = \"low bandwidth\"
",
        "sources = [\"https://example.org/a-paper\"]
",
        "realtime_factor = 0.05
",
        "memory_mb = 300
",
        "vram_mb = \"unknown\"
",
    ] {
        assert_manifest_error(&VALID.replacen(line, "", 1));
    }
}

#[test]
fn rejects_invalid_card_values() {
    for (from, to) in [
        ("memory_mb = 300", "memory_mb = \"lots\""),
        ("realtime_factor = 0.05", "realtime_factor = -1.0"),
        ("strengths = \"fast\"", "strengths = \" \""),
        (
            "sources = [\"https://example.org/a-paper\"]",
            "sources = []",
        ),
        ("https://example.org/a-paper", "http://example.org/a-paper"),
    ] {
        assert_manifest_error(&VALID.replacen(from, to, 1));
    }
}

#[test]
fn unknown_estimates_serialize_as_unknown() {
    let registry = Registry::from_toml(VALID).unwrap();
    let json = serde_json::to_value(registry.get(&id("a")).unwrap()).unwrap();
    assert_eq!(json["vram_mb"], "unknown");
    assert_eq!(json["memory_mb"], 300);
}

fn found(registry: &Registry, filter: &ModelFilter) -> Vec<String> {
    registry.find(filter).map(|m| m.id.to_string()).collect()
}

#[test]
fn find_filters_by_stems_license_and_memory() {
    let registry = Registry::from_toml(VALID).unwrap();
    assert_eq!(found(&registry, &ModelFilter::default()), ["a", "b"]);
    let by_stem = ModelFilter {
        stems: vec![Stem::Drums],
        ..Default::default()
    };
    assert_eq!(found(&registry, &by_stem), ["b"]);
    let by_license = ModelFilter {
        license: Some("mit".into()),
        ..Default::default()
    };
    assert_eq!(found(&registry, &by_license), ["a"]);
    let commercial = ModelFilter {
        commercial_use: Some(true),
        ..Default::default()
    };
    assert_eq!(found(&registry, &commercial), ["a"]);
    let small = ModelFilter {
        max_memory_mb: Some(1000),
        ..Default::default()
    };
    assert_eq!(found(&registry, &small), ["a"]);
}

#[test]
fn memory_filter_excludes_unknown_memory() {
    let toml = VALID.replace("memory_mb = 300", "memory_mb = \"unknown\"");
    let registry = Registry::from_toml(&toml).unwrap();
    let filter = ModelFilter {
        max_memory_mb: Some(u32::MAX),
        ..Default::default()
    };
    assert_eq!(found(&registry, &filter), ["b"]);
}

#[test]
fn model_info_returns_builtin_card_or_unknown_model() {
    let spleeter = model_info(&id("spleeter-2stems")).unwrap();
    assert!(!spleeter.strengths.is_empty());
    assert_eq!(
        model_info(&id("nope")),
        Err(Error::UnknownModel(id("nope")))
    );
}
