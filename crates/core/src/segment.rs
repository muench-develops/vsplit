//! Overlapping segments with linear crossfades, so long inputs run through a model piece
//! by piece without clicks at the seams.

use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use serde::Serialize;

use crate::error::{Error, Result};

/// What a running separation is doing; a normal run goes through them in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    /// Opening the input and decoding its first block.
    Decode,
    /// Installing and loading the model, before its first block.
    LoadModel,
    /// Running the model on block `block` (from 1) of `blocks`; `None` if the input does
    /// not tell its length.
    Separate { block: usize, blocks: Option<usize> },
    /// Encoding and finishing the stem files.
    Write,
}

impl fmt::Display for Phase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decode => f.write_str("decoding"),
            Self::LoadModel => f.write_str("loading model"),
            Self::Separate {
                block,
                blocks: Some(blocks),
            } => write!(f, "separating block {block} of {blocks}"),
            Self::Separate { block, .. } => write!(f, "separating block {block}"),
            Self::Write => f.write_str("writing"),
        }
    }
}

/// Cooperative cancel and pause flags shared between a running separation and its caller,
/// plus the [`Phase`] the separation reports.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<Control>);

#[derive(Debug, Default)]
struct Control {
    flags: Mutex<Flags>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct Flags {
    cancelled: bool,
    paused: bool,
    phase: Option<Phase>,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.set(|f| f.cancelled = true);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flags().cancelled
    }

    /// Makes the run wait at its next [`checkpoint`](Self::checkpoint).
    pub fn pause(&self) {
        self.set(|f| f.paused = true);
    }

    pub fn resume(&self) {
        self.set(|f| f.paused = false);
    }

    pub fn is_paused(&self) -> bool {
        self.flags().paused
    }

    pub fn phase(&self) -> Option<Phase> {
        self.flags().phase
    }

    pub fn set_phase(&self, phase: Phase) {
        self.flags().phase = Some(phase);
    }

    /// Runs `f` in `phase`, then returns to the phase before.
    pub fn in_phase<T>(&self, phase: Phase, f: impl FnOnce() -> T) -> T {
        let before = self.phase();
        self.set_phase(phase);
        let out = f();
        self.flags().phase = before;
        out
    }

    /// Blocks without using CPU while paused; fails with [`Error::Cancelled`] once cancelled.
    pub fn checkpoint(&self) -> Result<()> {
        let flags = self
            .0
            .changed
            .wait_while(self.flags(), |f| f.paused && !f.cancelled)
            .unwrap_or_else(PoisonError::into_inner);
        if flags.cancelled {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    fn set(&self, f: impl FnOnce(&mut Flags)) {
        f(&mut self.flags());
        self.0.changed.notify_all();
    }

    fn flags(&self) -> MutexGuard<'_, Flags> {
        self.0.flags.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Segment length and overlap of neighbouring segments, both in samples.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Segmentation {
    pub len: usize,
    pub overlap: usize,
}

impl Segmentation {
    /// Segments of `len` samples overlapping by the fraction `overlap` of their length.
    pub fn new(len: usize, overlap: f32) -> Self {
        Self {
            len,
            overlap: (len as f64 * f64::from(overlap)) as usize,
        }
    }
}

/// Output stems, each a set of channels.
pub(crate) type Stems = Vec<Vec<Vec<f32>>>;

/// Pulls input chunks of any length with `read` (`None` at the end), runs `process` on
/// overlapping segments and crossfades its outputs. Finished output frames go to `write`
/// in order, as soon as no later segment overlaps them, so at most about one segment of
/// input and output is held in memory, however long the input is.
///
/// `cancel` is checked, and a pause waited out, before every segment. An empty input writes nothing.
pub(crate) fn overlap_add(
    seg: Segmentation,
    cancel: &CancellationToken,
    read: &mut dyn FnMut() -> Result<Option<Vec<Vec<f32>>>>,
    process: &mut dyn FnMut(Vec<Vec<f32>>) -> Result<Stems>,
    write: &mut dyn FnMut(Stems) -> Result<()>,
) -> Result<()> {
    debug_assert!(seg.overlap < seg.len, "segments must advance");
    let step = seg.len - seg.overlap;
    // Input from the start of the current segment, and the weighted output of earlier
    // segments that overlaps it, with the sum of their weights.
    let mut input: Vec<Vec<f32>> = Vec::new();
    let mut tail: Stems = Vec::new();
    let mut tail_weight: Vec<f32> = Vec::new();
    let mut ended = false;
    let mut first = true;
    loop {
        // One frame past the segment tells whether another segment follows.
        while !ended && frames(&input) <= seg.len {
            match read()? {
                Some(chunk) if input.is_empty() => input = chunk,
                Some(chunk) => input.iter_mut().zip(chunk).for_each(|(i, c)| i.extend(c)),
                None => ended = true,
            }
        }
        let available = frames(&input);
        if available == 0 {
            return Ok(());
        }
        cancel.checkpoint()?;
        let last = available <= seg.len;
        let len = available.min(seg.len);
        let mut out = process(input.iter().map(|c| c[..len].to_vec()).collect())?;
        let mut weight: Vec<f32> = (0..len)
            .map(|j| fade(j, len, seg.overlap, first, last))
            .collect();
        for (s, stem) in out.iter_mut().enumerate() {
            for (c, channel) in stem.iter_mut().enumerate() {
                channel.iter_mut().zip(&weight).for_each(|(x, w)| *x *= w);
                if let Some(prev) = tail.get(s).and_then(|t| t.get(c)) {
                    channel.iter_mut().zip(prev).for_each(|(x, p)| *x += p);
                }
            }
        }
        weight
            .iter_mut()
            .zip(&tail_weight)
            .for_each(|(w, t)| *w += t);
        let done = if last { len } else { step };
        tail = out
            .iter_mut()
            .map(|stem| stem.iter_mut().map(|c| c.split_off(done)).collect())
            .collect();
        tail_weight = weight.split_off(done);
        // Up to half overlap the weights already sum to exactly 1.
        for channel in out.iter_mut().flatten() {
            channel.iter_mut().zip(&weight).for_each(|(x, w)| *x /= w);
        }
        write(out)?;
        if last {
            return Ok(());
        }
        input.iter_mut().for_each(|c| drop(c.drain(..step)));
        first = false;
    }
}

/// [`overlap_add`] over signals held in memory, returning full-length outputs.
///
/// `progress` goes monotonically from 0 to 1.
pub(crate) fn overlap_add_all(
    channels: &[Vec<f32>],
    seg: Segmentation,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
    process: &mut dyn FnMut(Vec<Vec<f32>>) -> Result<Stems>,
) -> Result<Stems> {
    let total = frames(channels);
    progress(0.0);
    if total == 0 {
        let out = process(channels.to_vec())?;
        progress(1.0);
        return Ok(out);
    }
    let mut pos = 0;
    let mut read = || {
        let end = (pos + seg.len).min(total);
        let chunk = (pos < end).then(|| channels.iter().map(|c| c[pos..end].to_vec()).collect());
        pos = end;
        Ok(chunk)
    };
    let mut out: Stems = Vec::new();
    let mut done = 0;
    let mut write = |part: Stems| {
        done += part.first().map_or(0, |stem| frames(stem));
        if out.is_empty() {
            out = part;
        } else {
            for (o, p) in out.iter_mut().zip(part) {
                o.iter_mut().zip(p).for_each(|(o, p)| o.extend(p));
            }
        }
        progress(done as f32 / total as f32);
        Ok(())
    };
    overlap_add(seg, cancel, &mut read, process, &mut write)?;
    Ok(out)
}

fn frames(channels: &[Vec<f32>]) -> usize {
    channels.first().map_or(0, Vec::len)
}
/// Weight of sample `j` in a segment of `len` samples: a linear fade-in and fade-out over
/// `overlap` samples. Up to half overlap, the fade-out of one segment and the fade-in of
/// the next cover the same samples and sum to 1; beyond, the fades meet in the middle.
fn fade(j: usize, len: usize, overlap: usize, first: bool, last: bool) -> f32 {
    let ramp = |i: usize| (i as f32 + 0.5) / overlap as f32;
    let fade_in = if !first && j < overlap { ramp(j) } else { 1.0 };
    let fade_out = if !last && j >= len - overlap {
        1.0 - ramp(j - (len - overlap))
    } else {
        1.0
    };
    fade_in.min(fade_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEG: Segmentation = Segmentation {
        len: 1000,
        overlap: 250,
    };

    fn ramp(len: usize) -> Vec<Vec<f32>> {
        let ch = |k: f32| (0..len).map(|i| (i as f32 * k).sin()).collect();
        vec![ch(0.01), ch(0.003)]
    }

    fn identity(segment: Vec<Vec<f32>>) -> Result<Stems> {
        Ok(vec![segment])
    }

    fn run(
        channels: &[Vec<f32>],
        process: impl FnMut(Vec<Vec<f32>>) -> Result<Stems>,
    ) -> Result<Vec<Vec<f32>>> {
        run_with(SEG, channels, process)
    }

    fn run_with(
        seg: Segmentation,
        channels: &[Vec<f32>],
        mut process: impl FnMut(Vec<Vec<f32>>) -> Result<Stems>,
    ) -> Result<Vec<Vec<f32>>> {
        let out = overlap_add_all(
            channels,
            seg,
            &CancellationToken::new(),
            &mut |_| {},
            &mut process,
        )?;
        Ok(out.into_iter().next().unwrap())
    }

    fn assert_close(out: &[Vec<f32>], input: &[Vec<f32>]) {
        for (o, i) in out.iter().zip(input) {
            assert_eq!(o.len(), i.len());
            let worst = o
                .iter()
                .zip(i)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 1e-6, "len {}: off by {worst}", i.len());
        }
    }

    #[test]
    fn identity_model_reconstructs_the_signal_across_segment_seams() {
        for len in [1, 999, 1000, 1001, 3456] {
            let input = ramp(len);

            let out = run(&input, identity).unwrap();

            assert_close(&out, &input);
        }
    }

    #[test]
    fn any_overlap_up_to_nine_tenths_reconstructs_the_signal() {
        for overlap in [0, 1, 500, 501, 750, 900] {
            let seg = Segmentation { len: 1000, overlap };
            for len in [1, 999, 1000, 1001, 3456] {
                let input = ramp(len);

                let out = run_with(seg, &input, identity).unwrap();

                assert_close(&out, &input);
            }
        }
    }

    #[test]
    fn high_overlap_crossfades_without_jumps() {
        let input = vec![vec![1.0; 4000]];
        let mut calls = 0;
        let alternating = |segment: Vec<Vec<f32>>| {
            calls += 1;
            let gain = if calls % 2 == 0 { 0.5 } else { 1.0 };
            Ok(vec![vec![segment[0].iter().map(|x| x * gain).collect()]])
        };
        let seg = Segmentation {
            len: 1000,
            overlap: 900,
        };

        let out = run_with(seg, &input, alternating).unwrap();

        let biggest_step = out[0]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(biggest_step < 0.01, "step {biggest_step}");
    }

    #[test]
    fn odd_input_chunks_stream_through_in_bounded_pieces() {
        let input = ramp(10_000);
        let mut chunks = input[0].chunks(77).zip(input[1].chunks(77));
        let mut read = || Ok(chunks.next().map(|(a, b)| vec![a.to_vec(), b.to_vec()]));
        let mut biggest_segment = 0;
        let mut process = |segment: Vec<Vec<f32>>| {
            biggest_segment = biggest_segment.max(segment[0].len());
            identity(segment)
        };
        let mut out = vec![Vec::new(), Vec::new()];
        let mut biggest_write = 0;
        let mut write = |part: Stems| {
            biggest_write = biggest_write.max(part[0][0].len());
            for (o, p) in out.iter_mut().zip(&part[0]) {
                o.extend(p);
            }
            Ok(())
        };

        overlap_add(
            SEG,
            &CancellationToken::new(),
            &mut read,
            &mut process,
            &mut write,
        )
        .unwrap();

        assert_close(&out, &input);
        assert_eq!(biggest_segment, SEG.len);
        assert!(biggest_write <= SEG.len, "{biggest_write}");
    }

    #[test]
    fn empty_input_writes_nothing() {
        let mut writes = 0;

        overlap_add(
            SEG,
            &CancellationToken::new(),
            &mut || Ok(None),
            &mut identity,
            &mut |_| {
                writes += 1;
                Ok(())
            },
        )
        .unwrap();

        assert_eq!(writes, 0);
    }

    #[test]
    fn segment_gains_crossfade_without_jumps() {
        let input = vec![vec![1.0; 4000]];
        let mut calls = 0;
        let alternating = |segment: Vec<Vec<f32>>| {
            calls += 1;
            let gain = if calls % 2 == 0 { 0.5 } else { 1.0 };
            Ok(vec![vec![segment[0].iter().map(|x| x * gain).collect()]])
        };

        let out = run(&input, alternating).unwrap();

        let biggest_step = out[0]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(
            biggest_step <= 0.5 / SEG.overlap as f32 + 1e-6,
            "step {biggest_step}"
        );
    }

    #[test]
    fn quarter_overlap_output_stays_bit_identical() {
        let mut calls = 0.0;
        let nonlinear = |segment: Vec<Vec<f32>>| {
            calls += 1.0;
            let shape = |c: Vec<f32>| c.into_iter().map(|x| x * x * calls + x).collect();
            Ok(vec![segment.into_iter().map(shape).collect()])
        };

        let out = run(&ramp(3456), nonlinear).unwrap();

        let hash = out.iter().flatten().fold(0u64, |h, x| {
            h.wrapping_mul(31).wrapping_add(x.to_bits().into())
        });
        assert_eq!(hash, 9_299_638_925_539_293_945);
    }

    #[test]
    fn progress_rises_monotonically_from_zero_to_one() {
        let mut seen = Vec::new();

        overlap_add_all(
            &ramp(3456),
            SEG,
            &CancellationToken::new(),
            &mut |p| seen.push(p),
            &mut identity,
        )
        .unwrap();

        assert_eq!(seen.first(), Some(&0.0));
        assert_eq!(seen.last(), Some(&1.0));
        assert!(seen.windows(2).all(|w| w[0] < w[1]), "{seen:?}");
    }

    #[test]
    fn cancelling_stops_before_the_next_segment() {
        let cancel = CancellationToken::new();
        let mut calls = 0;
        let mut cancel_after_first = |segment| {
            calls += 1;
            cancel.cancel();
            identity(segment)
        };

        let err = overlap_add_all(
            &ramp(3456),
            SEG,
            &cancel,
            &mut |_| {},
            &mut cancel_after_first,
        )
        .err();

        assert_eq!(err, Some(Error::Cancelled));
        assert_eq!(calls, 1);
    }
}
