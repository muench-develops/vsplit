# User problems with comparable stem splitters

As of: 2026-12-12. Sources are exclusively public web pages (review portals, forums, articles, project issues). Everything in our own words. Product names appear only to cite sources.

Compared were Moises, iZotope RX Music Rebalance, Ultimate Vocal Remover, Demucs-based tools, RipX, Spleeter-based tools, the Stem Splitter in Logic and the stem separation in FL Studio.

## Method and limits

- The frequency is a qualitative rating by the number of independent findings in this research: high (5 or more), medium (2 to 4), low (1). It is not a statistical survey.
- Some Reddit and review pages were only readable through search summaries and excerpts. Statements about them rely on those excerpts.
- Quality judgments are subjective and depend heavily on the material.

## Problem groups

| # | Problem | Frequency | Affected products | Sources |
| --- | --- | --- | --- | --- |
| 1 | Artifacts and bleed: watery, thin, leftover vocals, phase problems | high | all, especially drums in RX, dense mixes in RipX | <https://www.reddit.com/r/audioengineering/comments/1kst973/are_there_any_stem_separators_that_completely/>, <https://musictech.com/guides/buyers-guide/best-stem-separation-tools/> |
| 2 | Price: billing by minutes times stems, pricing tiers, cancellation, refunds | high | Moises, RipX | <https://www.trustpilot.com/review/moises.ai> |
| 3 | Long waiting time, blocked machine or DAW | medium to high | FL, Logic, Demucs on CPU | <https://forum.image-line.com/viewtopic.php?t=343865>, <https://www.reddit.com/r/Logic_Studio/comments/1kyb7fn/stem_splitter_on_logic_pro_112_takes_simnifically/> |
| 4 | Choice of model and settings, GPU-specific installers | high | UVR | <https://github.com/Anjok07/ultimatevocalremovergui/discussions/689>, <https://github.com/Anjok07/ultimatevocalremovergui/blob/master/docs/TROUBLESHOOTING.md> |
| 5 | Running out of memory with long files (RAM and VRAM) | medium | Demucs | <https://github.com/facebookresearch/demucs/issues/498>, <https://github.com/facebookresearch/demucs/issues/231> |
| 6 | Privacy: uploading unreleased music | medium | cloud services | <https://bgm.cotorano.com/blog/ai-audio-privacy-uploading-your-music/>, <https://separatevocals.com/blog/is-it-safe-to-upload-music-to-online-vocal-remover> |
| 7 | Output format and bandwidth: 16 bit, fixed sample rate, dull highs | medium | Spleeter, Demucs | <https://github.com/deezer/spleeter/issues/434>, <https://github.com/deezer/spleeter/wiki/5.-FAQ> |
| 8 | No batch processing | medium | Traktor, djay | <https://community.native-instruments.com/discussion/33898/batch-processing-stem-creation>, <https://community.algoriddim.com/t/neural-mix-pro-true-batch-export-support-for-an-entire-playlist/29605> |
| 9 | Stems do not sum to the original | low to medium | Demucs | <https://github.com/facebookresearch/demucs/issues/587>, <https://stemship.app/guides/null-test-stems> |
| 10 | Lead/backing separation and reverb remain hard, several passes needed | medium | all | <https://msst-bible.pages.dev/keeping-only-lead-vocals-in-a-song-backing-vocals-extractor>, <https://stemsplitter.github.io/stem-splitter-artifacts-bleed/> |
| 11 | Free tier without download or with hard limits | medium | Moises | <https://help.moises.ai/hc/en-us/articles/360010855680-What-is-the-maximum-file-length> |
| 12 | Only visible after the whole run that the model does not fit | medium | all | <https://musictech.com/guides/buyers-guide/best-stem-separation-tools/> |

## Consequences

- Quality can only be improved if it is measurable: our own test tool with synthetic material comes early.
- A few good defaults instead of many switches, plus model cards with honest weaknesses.
- Local processing answers the complaints about price, quotas and privacy at once; the "price" is compute time, which is estimated beforehand.
- Long files, batches and background operation belong in the foundation of the job manager.

## Open questions

- Which models come into question as the default and for lead/backing or reverb, and how their licenses are to be assessed (see `docs/models.md`).
- Whether public datasets may be used for evaluation.
