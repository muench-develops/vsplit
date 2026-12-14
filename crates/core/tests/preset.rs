use vsplit_core::{Error, Hardware, ModelInfo, Preset, Registry, Stem, recommend};

const MANIFEST: &str = r#"
default = "two"

[[models]]
id = "two"
name = "Two Stems"
stems = ["vocals", "instrumental"]
sample_rate = 44100
bandwidth_hz = 22050
url = "https://example.org/two"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
license = "MIT"
commercial_use = false
strengths = "fast"
weaknesses = "two stems"
sources = ["https://example.org/two"]
realtime_factor = "unknown"
memory_mb = "unknown"
vram_mb = "unknown"

[[models]]
id = "big4"
name = "Big Four"
stems = ["vocals", "drums", "bass", "other"]
sample_rate = 44100
bandwidth_hz = 22050
url = "https://example.org/big4"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
license = "MIT"
commercial_use = true
strengths = "quality"
weaknesses = "slow"
sources = ["https://example.org/big4"]
realtime_factor = "unknown"
memory_mb = 8000
vram_mb = "unknown"

[[models]]
id = "light4"
name = "Light Four"
stems = ["vocals", "drums", "bass", "other"]
sample_rate = 44100
bandwidth_hz = 22050
url = "https://example.org/light4"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
license = "CC BY-NC-SA 4.0"
commercial_use = false
strengths = "light"
weaknesses = "lower quality"
sources = ["https://example.org/light4"]
realtime_factor = "unknown"
memory_mb = 1000
vram_mb = "unknown"
"#;

const BIG_PC: Hardware = Hardware { memory_mb: 16_000 };
const SMALL_PC: Hardware = Hardware { memory_mb: 4_000 };

fn registry() -> Registry {
    Registry::from_toml(MANIFEST).unwrap()
}

fn none_installed(_: &ModelInfo) -> bool {
    false
}

#[test]
fn two_stem_presets_write_only_the_wanted_stem() {
    let r = recommend(Preset::Instrumental, &registry(), &none_installed, BIG_PC).unwrap();
    assert_eq!(
        (r.model.as_str(), r.stems.as_slice()),
        ("two", &[Stem::Instrumental][..])
    );
    let r = recommend(Preset::Acapella, &registry(), &none_installed, BIG_PC).unwrap();
    assert_eq!(
        (r.model.as_str(), r.stems.as_slice()),
        ("two", &[Stem::Vocals][..])
    );
}

#[test]
fn choice_depends_on_hardware_and_installed_models() {
    let pick = |hw, installed: &dyn Fn(&ModelInfo) -> bool| {
        recommend(Preset::FourStems, &registry(), installed, hw)
            .unwrap()
            .model
    };
    // Both fit: the permissively licensed model wins.
    assert_eq!(pick(BIG_PC, &none_installed).as_str(), "big4");
    // The big model does not fit into 4 GB.
    assert_eq!(pick(SMALL_PC, &none_installed).as_str(), "light4");
    // An installed model saves a download.
    assert_eq!(
        pick(BIG_PC, &|m| m.id.as_str() == "light4").as_str(),
        "light4"
    );
    // Same input, same answer.
    assert_eq!(pick(BIG_PC, &none_installed), pick(BIG_PC, &none_installed));
}

#[test]
fn four_stems_and_drums_write_their_stems() {
    let r = recommend(Preset::FourStems, &registry(), &none_installed, BIG_PC).unwrap();
    assert_eq!(
        r.stems,
        [Stem::Vocals, Stem::Drums, Stem::Bass, Stem::Other]
    );
    let r = recommend(Preset::DrumsOnly, &registry(), &none_installed, BIG_PC).unwrap();
    assert_eq!(r.stems, [Stem::Drums]);
}

#[test]
fn preset_without_suitable_model_is_an_error() {
    let big4 = MANIFEST.find("id = \"big4\"").unwrap();
    let two_only = Registry::from_toml(&MANIFEST[..MANIFEST[..big4].rfind("[[models]]").unwrap()]);
    assert_eq!(
        recommend(
            Preset::DrumsOnly,
            &two_only.unwrap(),
            &none_installed,
            BIG_PC
        ),
        Err(Error::NoModelForPreset(Preset::DrumsOnly))
    );
}

#[test]
fn builtin_four_stems_use_umx_hq_and_name_the_local_export() {
    let r = recommend(
        Preset::FourStems,
        &Registry::builtin(),
        &none_installed,
        BIG_PC,
    )
    .unwrap();
    assert_eq!(r.model.as_str(), "umx-hq");
    assert!(r.reason.contains("local export"), "{}", r.reason);
}

#[test]
fn reason_is_one_sentence_naming_the_model() {
    for installed in [none_installed as fn(&ModelInfo) -> bool, |_| true] {
        let r = recommend(Preset::Instrumental, &registry(), &installed, BIG_PC).unwrap();
        assert!(r.reason.contains("Two Stems"), "{}", r.reason);
        assert!(
            r.reason.ends_with('.') && !r.reason.contains(". "),
            "{}",
            r.reason
        );
    }
}

#[test]
fn builtin_registry_serves_the_two_stem_presets() {
    for preset in [Preset::Instrumental, Preset::Acapella] {
        let r = recommend(preset, &Registry::builtin(), &none_installed, BIG_PC).unwrap();
        assert_eq!(r.model.as_str(), "spleeter-2stems");
    }
}

#[test]
fn presets_parse_from_snake_case() {
    let p: Preset = serde_json::from_str("\"four_stems\"").unwrap();
    assert_eq!(p, Preset::FourStems);
}

#[test]
fn detects_some_memory() {
    assert!(Hardware::detect().memory_mb > 0);
}
