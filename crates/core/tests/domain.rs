use serde_json::json;
use vsplit_core::{AudioBuffer, Error, JobId, ModelId, OutputFormat, SampleRate, Stem};

#[test]
fn sample_rate_rejects_zero() {
    assert!(matches!(SampleRate::new(0), Err(Error::InvalidSampleRate)));
    assert_eq!(SampleRate::new(44_100).map(SampleRate::get), Ok(44_100));
}

#[test]
fn model_id_rejects_empty_and_unsafe_values() {
    for bad in ["", " ", "../evil", ".hidden", "a/b", "a\\b", "Upper", "x y"] {
        assert!(
            matches!(ModelId::new(bad), Err(Error::InvalidModelId(_))),
            "{bad:?} must be rejected"
        );
    }
    let too_long = "a".repeat(65);
    assert!(ModelId::new(&too_long).is_err());
}

#[test]
fn model_id_accepts_simple_slug() {
    let id = ModelId::new("spleeter-2stems_v1.0").expect("valid id");
    assert_eq!(id.as_str(), "spleeter-2stems_v1.0");
}

#[test]
fn audio_buffer_requires_equal_channel_lengths() {
    let rate = SampleRate::new(44_100).expect("valid rate");
    assert!(matches!(
        AudioBuffer::new(rate, vec![vec![0.0; 4], vec![0.0; 3]]),
        Err(Error::ChannelLengthMismatch { .. })
    ));
    assert!(matches!(
        AudioBuffer::new(rate, vec![]),
        Err(Error::NoChannels)
    ));

    let buf = AudioBuffer::new(rate, vec![vec![0.5; 4], vec![-0.5; 4]]).expect("valid buffer");
    assert_eq!(buf.num_channels(), 2);
    assert_eq!(buf.frames(), 4);
    assert_eq!(buf.sample_rate(), rate);
    assert_eq!(buf.channel(1), Some(&[-0.5; 4][..]));
}

#[test]
fn serde_round_trips_for_mcp_output() {
    let value = json!({
        "stem": Stem::Vocals,
        "model": ModelId::new("umx-hq").expect("valid id"),
        "rate": SampleRate::new(48_000).expect("valid rate"),
        "format": OutputFormat::Wav32Float,
        "job": JobId::new(7),
    });
    assert_eq!(
        value,
        json!({"stem": "vocals", "model": "umx-hq", "rate": 48000, "format": "wav32f", "job": 7})
    );

    assert_eq!(
        serde_json::from_value::<Stem>(json!("instrumental")).ok(),
        Some(Stem::Instrumental)
    );
    assert_eq!(
        serde_json::from_value::<OutputFormat>(json!("flac")).ok(),
        Some(OutputFormat::Flac)
    );
}

#[test]
fn serde_rejects_invalid_values() {
    assert!(serde_json::from_value::<SampleRate>(json!(0)).is_err());
    assert!(serde_json::from_value::<ModelId>(json!("")).is_err());
    assert!(serde_json::from_value::<ModelId>(json!("../x")).is_err());
    assert!(serde_json::from_value::<Stem>(json!("kazoo")).is_err());
}
