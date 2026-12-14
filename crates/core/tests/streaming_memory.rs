//! Peak heap use of a separation run must not depend on the input length. Alone in its
//! own test binary, so no parallel test disturbs the global allocator's peak.

use std::path::{Path, PathBuf};

use peak_alloc::PeakAlloc;
use vsplit_core::{
    AudioBuffer, CancellationToken, OutputFormat, SeparateRequest, Stem, separate_file_with,
};

#[global_allocator]
static PEAK: PeakAlloc = PeakAlloc;

const RATE: u32 = 1_000;
const BUDGET_MB: u64 = 8;

fn write_input(path: &Path, frames: usize) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        writer.write_sample(((i % 200) as i16 - 100) * 100).unwrap();
    }
    writer.finalize().unwrap();
}

fn halves(
    block: &AudioBuffer,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> vsplit_core::Result<Vec<(Stem, AudioBuffer)>> {
    let half = block
        .channels()
        .iter()
        .map(|c| c.iter().map(|x| x * 0.5).collect())
        .collect();
    Ok(vec![(
        Stem::Vocals,
        AudioBuffer::new(block.sample_rate(), half)?,
    )])
}

fn peak_bytes_for(minutes: usize, dir: &Path) -> (usize, PathBuf) {
    let input = dir.join(format!("long-{minutes}.wav"));
    write_input(&input, minutes * 60 * RATE as usize);
    let request = SeparateRequest {
        input,
        model: vsplit_core::ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals],
        format: Some(OutputFormat::Wav16),
        out_dir: dir.to_owned(),
        overwrite: true,
        max_memory_mb: Some(BUDGET_MB),
        priority: vsplit_core::Priority::default(),
        threads: None,
        naming: None,
        combine: false,
        device: Default::default(),
        headroom: Default::default(),
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        skip_silent: false,
        band_limits: Vec::new(),
        ensemble: Vec::new(),
        reuse: false,
        target_lufs: None,
    };
    PEAK.reset_peak_usage();
    let outcome =
        separate_file_with(&request, &mut halves, &Default::default(), &mut |_| {}).unwrap();
    let peak = PEAK.peak_usage();
    assert!(outcome.peak_memory_mb.unwrap() <= BUDGET_MB);
    (peak, outcome.outputs[0].clone())
}

#[test]
fn peak_memory_stays_within_budget_for_10_minutes_and_2_hours() {
    let dir = std::env::temp_dir().join("vsplit-streaming-memory");
    std::fs::create_dir_all(&dir).unwrap();

    let (short, _) = peak_bytes_for(10, &dir);
    let (long, output) = peak_bytes_for(120, &dir);

    println!("peak heap: 10 min {short} B, 2 h {long} B");
    let budget = (BUDGET_MB << 20) as usize;
    assert!(short <= budget, "10 min peaked at {short} bytes");
    assert!(long <= budget, "2 h peaked at {long} bytes");
    assert!(long < short + short / 4, "10 min {short}, 2 h {long} bytes");
    let written = hound::WavReader::open(&output).unwrap();
    assert_eq!(written.duration() as usize, 120 * 60 * RATE as usize);
}
