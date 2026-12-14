import { describe, expect, it } from "vitest";
import type { BatchItem } from "./api";
import { BAND_FIELDS, EXISTING, QUALITY, SKIP_SILENT, WIENER, wienerBlocked, bandLimits, TARGET_LUFS, applyBatch, batchProgress, batchStatus, cancelLabel, commercialNote, deviceOptions, doneTitle, failedJob, isAudio, jobLabel, mergeBatch, phaseLabel, qualityFactor, qualityHint, pauseLabel, remainingSeconds, retryLabel, runningTitle, separateAllBlocker } from "./job";

describe("remainingSeconds", () => {
  it("is unknown until the first percent", () => {
    expect(remainingSeconds(5, 0)).toBeNull();
  });

  it("extrapolates the elapsed time linearly", () => {
    expect(remainingSeconds(30, 25)).toBe(90);
  });

  it("is zero when done", () => {
    expect(remainingSeconds(40, 100)).toBe(0);
  });
});

describe("failedJob", () => {
  it("turns a cancellation into its own state, not an error", () => {
    expect(failedJob({ code: "cancelled", message: "cancelled", hint: "start again" })).toEqual({ state: "cancelled" });
  });

  it("keeps every other error with code and hint", () => {
    const error = { code: "import_required", message: "missing", hint: "vsplit models" };
    expect(failedJob(error)).toEqual({ state: "failed", error });
  });
});

describe("isAudio", () => {
  it("accepts supported extensions in any case and rejects sidecars", () => {
    expect(isAudio("C:\out\song_vocals.WAV", ["wav", "flac"])).toBe(true);
    expect(isAudio("/out/song.run_info.json", ["wav", "flac"])).toBe(false);
  });
});

describe("TARGET_LUFS", () => {
  it("offers off first as the default, then -23, -16 and -14 LUFS", () => {
    expect(TARGET_LUFS.map((t) => t.value)).toEqual([null, -23, -16, -14]);
    expect(TARGET_LUFS[0].label).toBe("aus");
  });
});

describe("bandLimits", () => {
  it("adds nothing for empty fields", () => {
    expect(bandLimits(["vocals", "bass"], { vocals: { highpass: "", lowpass: " " } })).toEqual([]);
  });

  it("sends only the filled fields of the given stems as numbers", () => {
    const bands = { vocals: { highpass: "120", lowpass: "" }, bass: { highpass: "", lowpass: "250.5" }, drums: { highpass: "40", lowpass: "" } };
    expect(bandLimits(["vocals", "bass"], bands)).toEqual([
      { stem: "vocals", highpass_hz: 120 },
      { stem: "bass", lowpass_hz: 250.5 },
    ]);
  });
});

describe("BAND_FIELDS", () => {
  it("labels both fields with their unit", () => {
    expect(BAND_FIELDS.map((f) => f.label)).toEqual(["Hochpass (Hz)", "Tiefpass (Hz)"]);
  });
});

describe("SKIP_SILENT", () => {
  it("is off by default and names what it does", () => {
    expect(SKIP_SILENT).toEqual({ label: "Fast stille Stems weglassen", default: false });
  });
});

describe("QUALITY", () => {
  it("offers standard first as the default, then high and maximum, each costing more time", () => {
    expect(QUALITY.map((q) => q.label)).toEqual(["Standard", "Hoch", "Maximal"]);
    expect(QUALITY[0]).toMatchObject({ overlap: 0.25, shifts: 0 });
    const factors = QUALITY.map(qualityFactor);
    expect(factors[0]).toBe(1);
    expect(factors[1]).toBeGreaterThan(factors[0]);
    expect(factors[2]).toBeGreaterThan(factors[1]);
  });

  it("names the rough time factor of a level", () => {
    expect(qualityHint(QUALITY[0])).toBe("normale Rechenzeit");
    expect(qualityHint({ value: "x", label: "x", overlap: 0.5, shifts: 1 })).toBe("etwa 3× so lange wie Standard");
  });
});

describe("WIENER", () => {
  it("offers off first as the default, then the rounds core allows", () => {
    expect(WIENER.map((w) => w.value)).toEqual([0, 1, 2, 3]);
    expect(WIENER[0].label).toBe("aus");
  });

  it("is only open for spectral models and says why otherwise", () => {
    expect(wienerBlocked({ stft: { n_fft: 4096 } })).toBeNull();
    expect(wienerBlocked({})).toBe("nur für spektrale Modelle wie umx-hq");
    expect(wienerBlocked(undefined)).toBe("nur für spektrale Modelle wie umx-hq");
  });
});

describe("EXISTING", () => {
  it("offers reuse first as the default, then overwrite and abort", () => {
    expect(EXISTING.map((e) => e.value)).toEqual(["reuse", "overwrite", "abort"]);
  });
});

describe("doneTitle", () => {
  it("counts written files", () => {
    expect(doneTitle({ outputs: ["a", "b"], notes: [], levels: [], reused: false })).toBe("Fertig: 2 Dateien geschrieben");
  });

  it("names files taken from an earlier run", () => {
    expect(doneTitle({ outputs: ["a", "b", "c"], notes: [], levels: [], reused: true })).toBe("Fertig: 3 Dateien aus früherem Lauf");
  });

  it("marks a preview", () => {
    expect(doneTitle({ outputs: ["a", "b", "c"], notes: [], levels: [], reused: false }, true)).toBe("Vorschau (30 s): 3 Dateien geschrieben");
  });

  it("names the excerpt of a preview", () => {
    const excerpt = { start_s: 72, end_s: 102 };
    expect(doneTitle({ outputs: ["a", "b"], notes: [], levels: [], reused: false, excerpt }, true)).toBe("Vorschau 1:12–1:42: 2 Dateien geschrieben");
  });
});

describe("runningTitle", () => {
  it("tells a preview from a full run", () => {
    expect(runningTitle(false)).toBe("Trennen läuft …");
    expect(runningTitle(true)).toBe("Vorschau (30 s) läuft …");
  });
});

describe("separateAllBlocker", () => {
  it("needs at least two ready files", () => {
    expect(separateAllBlocker(1, null)).toBe("Mindestens zwei bereite Dateien nötig.");
    expect(separateAllBlocker(2, null)).toBeNull();
  });

  it("keeps the reason the start button gives", () => {
    expect(separateAllBlocker(3, "Kein Modell gewählt.")).toBe("Kein Modell gewählt.");
  });
});

describe("jobLabel", () => {
  it("names every state in words, not only colour", () => {
    expect(jobLabel({ state: "queued" })).toBe("wartet");
    expect(jobLabel({ state: "running", percent: 42, startedAt: 0 })).toBe("läuft · 42 %");
    expect(jobLabel({ state: "done", result: { outputs: [], notes: [], levels: [], reused: false }, folder: "out" })).toBe("fertig");
    expect(jobLabel({ state: "cancelled" })).toBe("abgebrochen");
    expect(jobLabel({ state: "failed", error: { code: "x", message: "m", hint: "" } })).toBe("Fehler");
  });
});

describe("phaseLabel", () => {
  it("names each phase in words", () => {
    expect(phaseLabel({ phase: "decode" })).toBe("Dekodiere Audio …");
    expect(phaseLabel({ phase: "load_model" })).toBe("Lade Modell …");
    expect(phaseLabel({ phase: "separate", block: 3, blocks: 12 })).toBe("Trenne Block 3 von 12");
    expect(phaseLabel({ phase: "separate", block: 2, blocks: null })).toBe("Trenne Block 2 …");
    expect(phaseLabel({ phase: "write" })).toBe("Schreibe Stems …");
  });

  it("leaves out the block count of a single block", () => {
    expect(phaseLabel({ phase: "separate", block: 1, blocks: 1 })).toBe("Trenne Stems …");
  });

  it("is empty before the first phase", () => {
    expect(phaseLabel(undefined)).toBe("");
  });
});

describe("applyBatch", () => {
  const error = { code: "unsupported_format", message: "bad", hint: "convert" };
  const result = { outputs: ["out/a/vocals.wav"], notes: [], levels: [], reused: false };
  const items: BatchItem[] = [
    { input: "a.wav", state: "done", percent: 100, result },
    { input: "b.wav", state: "failed", percent: 0, error },
    { input: "c.wav", state: "running", percent: 30, phase: { phase: "write" } },
    { input: "d.wav", state: "pending", percent: 0 },
  ];

  it("turns every entry into the job the queue shows", () => {
    const jobs = applyBatch({}, items, "out", 5);
    expect(jobs).toEqual({
      "a.wav": { state: "done", result, folder: "out", partial: false, models: [] },
      "b.wav": { state: "failed", error },
      "c.wav": { state: "running", percent: 30, startedAt: 5, phase: { phase: "write" } },
      "d.wav": { state: "queued" },
    });
  });

  it("marks done files of a run with only part of the stems", () => {
    expect(applyBatch({}, items, "out", 5, true)["a.wav"]).toEqual({ state: "done", result, folder: "out", partial: true, models: [] });
  });

  it("names the models every done file was separated with", () => {
    expect(applyBatch({}, items, "out", 5, false, ["htdemucs", "umx-hq"])["a.wav"]).toMatchObject({ models: ["htdemucs", "umx-hq"] });
  });

  it("keeps the start time of a file that was already running", () => {
    const jobs = applyBatch({ "c.wav": { state: "running", percent: 10, startedAt: 1 } }, items, "out", 5);
    expect(jobs["c.wav"]).toEqual({ state: "running", percent: 30, startedAt: 1, phase: { phase: "write" } });
  });
});

describe("batchProgress", () => {
  it("counts finished files of all", () => {
    expect(batchProgress([
      { input: "a", state: "done", percent: 100 },
      { input: "b", state: "failed", percent: 0 },
      { input: "c", state: "running", percent: 5 },
    ])).toEqual({ finished: 2, done: 1, failed: 1, cancelled: false, total: 3 });
  });

  it("notes a cancelled entry", () => {
    expect(batchProgress([
      { input: "a", state: "done", percent: 100 },
      { input: "b", state: "cancelled", percent: 0 },
    ])).toEqual({ finished: 2, done: 1, failed: 0, cancelled: true, total: 2 });
  });
});

describe("batchStatus", () => {
  const batch = { finished: 2, done: 1, failed: 0, cancelled: false, total: 3 };

  it("counts finished files while running and when over", () => {
    expect(batchStatus({ ...batch, running: true })).toBe("Stapel: 2 von 3");
    expect(batchStatus({ ...batch, finished: 3, running: false })).toBe("Stapel: 3 von 3 fertig");
  });

  it("counts only done files of a cancelled batch", () => {
    expect(batchStatus({ ...batch, finished: 3, cancelled: true, running: false })).toBe("Stapel abgebrochen: 1 von 3 fertig");
  });

  it("counts failed files once the batch is over", () => {
    expect(batchStatus({ ...batch, finished: 3, done: 2, failed: 1, running: false })).toBe("Stapel: 3 von 3 fertig, 1 fehlgeschlagen");
  });
});

describe("retryLabel", () => {
  const batch = { finished: 3, done: 1, failed: 2, cancelled: false, total: 3, running: false };

  it("offers a retry with the count once the batch is over and files failed", () => {
    expect(retryLabel(batch)).toBe("Fehlgeschlagene erneut versuchen (2)");
  });

  it("hides the retry while the batch runs or when nothing failed", () => {
    expect(retryLabel({ ...batch, running: true })).toBeNull();
    expect(retryLabel({ ...batch, failed: 0 })).toBeNull();
  });
});

describe("mergeBatch", () => {
  it("replaces retried entries and keeps the others", () => {
    const items = [
      { input: "a", state: "done", percent: 100 },
      { input: "b", state: "failed", percent: 0 },
    ] as const;
    expect(mergeBatch([...items], [{ input: "b", state: "done", percent: 100 }])).toEqual([
      items[0],
      { input: "b", state: "done", percent: 100 },
    ]);
  });
});

describe("cancelLabel", () => {
  it("cancels the whole batch while one runs, whatever the shown file does", () => {
    expect(cancelLabel("queued", true)).toBe("Stapel abbrechen");
    expect(cancelLabel("done", true)).toBe("Stapel abbrechen");
    expect(cancelLabel("running", true)).toBe("Stapel abbrechen");
  });

  it("cancels a single running file, else offers nothing", () => {
    expect(cancelLabel("running", false)).toBe("Abbrechen");
    expect(cancelLabel("done", false)).toBeNull();
    expect(cancelLabel("cancelled", false)).toBeNull();
  });
});

describe("pauseLabel", () => {
  it("toggles between pausing and resuming a single running file", () => {
    expect(pauseLabel("running", false, false)).toBe("Pausieren");
    expect(pauseLabel("running", false, true)).toBe("Fortsetzen");
  });

  it("offers nothing for a batch or a file that is not running", () => {
    expect(pauseLabel("running", true, false)).toBeNull();
    expect(pauseLabel("done", false, false)).toBeNull();
    expect(pauseLabel("queued", false, true)).toBeNull();
  });
});

describe("deviceOptions", () => {
  it("names every device core reports usable, in its order", () => {
    expect(deviceOptions(["cpu", "directml", "cuda"])).toEqual([
      { value: "cpu", label: "CPU" },
      { value: "directml", label: "GPU (DirectML)" },
      { value: "cuda", label: "GPU (CUDA)" },
    ]);
  });

  it("offers only the CPU when no GPU is usable", () => {
    expect(deviceOptions(["cpu"])).toEqual([{ value: "cpu", label: "CPU" }]);
  });
});

describe("commercialNote", () => {
  const done = (commercial_use?: boolean | null) => ({ outputs: [], notes: [], levels: [], reused: false, commercial_use });
  const umx = { name: "Open-Unmix HQ", license: "MIT", commercial_use: true, license_note: null };
  const demucs = { name: "HT-Demucs", license: "CC-BY-NC-4.0", commercial_use: false, license_note: "weights trained on MUSDB18" };

  it("says nothing when every model allows commercial use or core does not know", () => {
    expect(commercialNote(done(true), [umx])).toBeNull();
    expect(commercialNote(done(null), [demucs])).toBeNull();
    expect(commercialNote(done(), [demucs])).toBeNull();
  });

  it("names the restricting model of an ensemble with its license in words", () => {
    expect(commercialNote(done(false), [umx, demucs])).toBe(
      "Nicht für kommerzielle Nutzung: HT-Demucs (Lizenz CC-BY-NC-4.0, weights trained on MUSDB18)",
    );
  });

  it("still warns when the restricting model is not in the list", () => {
    expect(commercialNote(done(false), [])).toBe("Nicht für kommerzielle Nutzung: ein verwendetes Modell erlaubt sie nicht");
  });
});
