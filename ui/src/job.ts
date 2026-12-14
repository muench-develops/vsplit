import type { BandLimit, BatchItem, Device, ErrorReport, Existing, Phase, Separated, Stage } from "./api";
import { clock } from "./estimate";
import { extension, type Model } from "./selection";

export type Job =
  | { state: "queued" }
  | { state: "running"; percent: number; startedAt: number; phase?: Phase; stage?: Stage; preview?: boolean; paused?: boolean }
  | { state: "done"; result: Separated; folder: string; preview?: boolean; partial?: boolean; models?: string[] }
  | { state: "cancelled" }
  | { state: "failed"; error: ErrorReport };

/** Seconds left at `percent` after `elapsed` seconds, assuming a steady pace; `null` before the first percent. */
export function remainingSeconds(elapsed: number, percent: number): number | null {
  if (percent <= 0) return null;
  return Math.round((elapsed * (100 - percent)) / percent);
}

/** The phase in words for the line under the progress bar; a single block needs no count. */
export function phaseLabel(phase: Phase | undefined): string {
  switch (phase?.phase) {
    case undefined:
      return "";
    case "decode":
      return "Dekodiere Audio …";
    case "load_model":
      return "Lade Modell …";
    case "separate":
      if (phase.blocks === 1) return "Trenne Stems …";
      return phase.blocks === null ? `Trenne Block ${phase.block} …` : `Trenne Block ${phase.block} von ${phase.blocks}`;
    case "write":
      return "Schreibe Stems …";
  }
}

/** A cancelled job is not an error: nothing is lost and the user asked for it. */
export function failedJob(error: ErrorReport): Job {
  return error.code === "cancelled" ? { state: "cancelled" } : { state: "failed", error };
}

export const isAudio = (path: string, extensions: string[]) => extensions.includes(extension(path));

/** What happens to stems an earlier run left in the output folder; the first is the default. */
export const EXISTING: { value: Existing; label: string }[] = [
  { value: "reuse", label: "Wiederverwenden, wenn gleich" },
  { value: "overwrite", label: "Überschreiben" },
  { value: "abort", label: "Abbrechen" },
];

/** Integrated loudness every stem is brought to; `null` leaves the level of the model. */
export const TARGET_LUFS: { value: number | null; label: string }[] = [
  { value: null, label: "aus" },
  { value: -23, label: "−23 LUFS" },
  { value: -16, label: "−16 LUFS" },
  { value: -14, label: "−14 LUFS" },
];

/** Text of the filter fields of one stem; an empty field is no filter. */
export interface Band {
  highpass: string;
  lowpass: string;
}

/** The two filter fields per stem, in the order they are shown. */
export const BAND_FIELDS: { key: keyof Band; label: string }[] = [
  { key: "highpass", label: "Hochpass (Hz)" },
  { key: "lowpass", label: "Tiefpass (Hz)" },
];

/** `band_limits` for core: one entry per stem of `stems` with a filled field, empty fields left out. */
export function bandLimits(stems: string[], bands: Record<string, Band>): BandLimit[] {
  return stems.flatMap((stem) => {
    const band = bands[stem];
    const hz = (text = "") => (text.trim() === "" ? undefined : Number(text));
    const limit = { stem, highpass_hz: hz(band?.highpass), lowpass_hz: hz(band?.lowpass) };
    return limit.highpass_hz === undefined && limit.lowpass_hz === undefined ? [] : [limit];
  });
}

/** Leave stems out that core finds nearly silent; core names them in `notes`. */
export const SKIP_SILENT = { label: "Fast stille Stems weglassen", default: false };

export interface Quality {
  value: string;
  label: string;
  /** See core `SeparateRequest::overlap`. */
  overlap: number;
  /** See core `SeparateRequest::shifts`. */
  shifts: number;
}

/** Quality levels: more overlap and shifted runs trade computing time for cleaner block edges. */
export const QUALITY: Quality[] = [
  { value: "standard", label: "Standard", overlap: 0.25, shifts: 0 },
  { value: "hoch", label: "Hoch", overlap: 0.5, shifts: 1 },
  { value: "maximal", label: "Maximal", overlap: 0.75, shifts: 2 },
];

/** Computing time relative to Standard, as core `estimate_job` scales it. */
export const qualityFactor = (q: Quality) => ((q.shifts + 1) * (1 - QUALITY[0].overlap)) / (1 - q.overlap);

export const qualityHint = (q: Quality) => {
  const factor = Math.round(qualityFactor(q));
  return factor <= 1 ? "normale Rechenzeit" : `etwa ${factor}× so lange wie Standard`;
};

/** Rounds of multichannel Wiener filtering, core `SeparateRequest::wiener_iterations` (0 to `MAX_WIENER_ITERATIONS`). */
export const WIENER: { value: number; label: string }[] = [
  { value: 0, label: "aus" },
  { value: 1, label: "1 Runde" },
  { value: 2, label: "2 Runden" },
  { value: 3, label: "3 Runden" },
];

/** Why the Wiener filter is off for `model`; `null` if it works on a spectrum. */
export const wienerBlocked = (model?: Pick<Model, "stft">) => (model?.stft ? null : "nur für spektrale Modelle wie umx-hq");

export const DEVICE_LABELS: Record<Device, string> = { cpu: "CPU", directml: "GPU (DirectML)", cuda: "GPU (CUDA)" };

export const deviceOptions = (devices: Device[]) => devices.map((value) => ({ value, label: DEVICE_LABELS[value] }));

const previewLabel = ({ excerpt }: Separated) => (excerpt ? `Vorschau ${clock(excerpt.start_s)}–${clock(excerpt.end_s)}` : "Vorschau (30 s)");

export const doneTitle = (result: Separated, preview = false) =>
  `${preview ? previewLabel(result) : "Fertig"}: ${result.outputs.length} Dateien ${result.reused ? "aus früherem Lauf" : "geschrieben"}`;

/** Warning in words when a model of the run forbids commercial use, naming it and its license; `null` otherwise. */
export function commercialNote(result: Separated, used: Pick<Model, "name" | "license" | "license_note" | "commercial_use">[]): string | null {
  if (result.commercial_use !== false) return null;
  const restricting = used.filter((m) => !m.commercial_use).map((m) => `${m.name} (Lizenz ${m.license}${m.license_note ? `, ${m.license_note}` : ""})`);
  return `Nicht für kommerzielle Nutzung: ${restricting.join("; ") || "ein verwendetes Modell erlaubt sie nicht"}`;
}

export const runningTitle = (preview = false) => (preview ? "Vorschau (30 s) läuft …" : "Trennen läuft …");

/** Why "Alle trennen" is disabled, or `null`; `blocker` is the reason of "Trennen starten". */
export function separateAllBlocker(ready: number, blocker: string | null): string | null {
  return blocker ?? (ready < 2 ? "Mindestens zwei bereite Dateien nötig." : null);
}

/** State of a queued file in words, so colour is never the only signal. */
export function jobLabel(job: Job): string {
  switch (job.state) {
    case "queued":
      return "wartet";
    case "running":
      return `läuft · ${job.percent} %`;
    case "done":
      return "fertig";
    case "cancelled":
      return "abgebrochen";
    case "failed":
      return "Fehler";
  }
}

function batchJob(item: BatchItem, previous: Job | undefined, folder: string, now: number, partial: boolean, models: string[]): Job {
  switch (item.state) {
    case "pending":
      return { state: "queued" };
    case "running":
      return { state: "running", percent: item.percent, startedAt: previous?.state === "running" ? previous.startedAt : now, phase: item.phase };
    case "done":
      return { state: "done", result: item.result ?? { outputs: [], notes: [], levels: [], reused: false }, folder, partial, models };
    case "cancelled":
      return { state: "cancelled" };
    case "failed":
      return { state: "failed", error: item.error ?? { code: "failed", message: "Unbekannter Fehler", hint: "" } };
  }
}

/** `jobs` with every batch entry as the job its file shows; `partial`: see `partialRun`. */
export function applyBatch(jobs: Record<string, Job>, items: BatchItem[], folder: string, now: number, partial = false, models: string[] = []): Record<string, Job> {
  const next = { ...jobs };
  for (const item of items) next[item.input] = batchJob(item, jobs[item.input], folder, now, partial, models);
  return next;
}

/** Finished files of all, for the status bar. */
export const batchProgress = (items: BatchItem[]) => ({
  finished: items.filter((i) => i.state !== "pending" && i.state !== "running").length,
  done: items.filter((i) => i.state === "done").length,
  failed: items.filter((i) => i.state === "failed").length,
  cancelled: items.some((i) => i.state === "cancelled"),
  total: items.length,
});

export type BatchProgress = ReturnType<typeof batchProgress> & { running: boolean };

export function batchStatus(b: BatchProgress): string {
  if (b.running) return `Stapel: ${b.finished} von ${b.total}`;
  if (b.cancelled) return `Stapel abgebrochen: ${b.done} von ${b.total} fertig`;
  const over = `Stapel: ${b.finished} von ${b.total} fertig`;
  return b.failed ? `${over}, ${b.failed} fehlgeschlagen` : over;
}

/** Label of the retry button, or `null` while the batch runs or when no file failed. */
export function retryLabel(b: BatchProgress): string | null {
  return b.running || !b.failed ? null : `Fehlgeschlagene erneut versuchen (${b.failed})`;
}

/** `items` with every entry of `retried` in place of the one for the same file. */
export function mergeBatch(items: BatchItem[], retried: BatchItem[]): BatchItem[] {
  return items.map((i) => retried.find((r) => r.input === i.input) ?? i);
}

/** Label of the cancel button for the shown job, or `null` when there is nothing to cancel. */
export function cancelLabel(state: Job["state"], batchRunning: boolean): string | null {
  if (batchRunning) return "Stapel abbrechen";
  return state === "running" ? "Abbrechen" : null;
}

/** Label of the pause button for the shown job; a batch can only be cancelled. */
export function pauseLabel(state: Job["state"], batchRunning: boolean, paused: boolean): string | null {
  if (batchRunning || state !== "running") return null;
  return paused ? "Fortsetzen" : "Pausieren";
}
