/** Level range per stem in "Kombinieren …"; narrower than the core range (-60 … +12 dB). */
export const MIX_GAIN = { min: -24, max: 6, initial: 0 };

export const clampGain = (db: number) => Math.min(MIX_GAIN.max, Math.max(MIX_GAIN.min, db));

/** Why "Mischen" is disabled, or `null`. */
export function mixBlocker(chosen: number, name: string, mixing: boolean): string | null {
  if (mixing) return "Die Mischung läuft.";
  if (chosen === 0) return "Mindestens einen Stem wählen.";
  return name.trim() === "" ? "Zielnamen eingeben." : null;
}

/** "Song_vocals.wav" → "Song_mix", after the default naming `{title}_{stem}`. */
export function mixName(files: string[]): string {
  const base = (files[0] ?? "").split(/[\\/]/).pop()?.replace(/\.[^.]*$/, "") ?? "";
  const cut = base.lastIndexOf("_");
  return `${cut > 0 ? base.slice(0, cut) : base}_mix`;
}

export const decibel = (value: number, sign: boolean, unit: string) =>
  `${value < 0 ? "−" : sign ? "+" : ""}${Math.abs(value).toLocaleString("de-DE", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} ${unit}`;

const db = (value: number, sign: boolean) => decibel(value, sign, "dBFS");

export const peakLabel = (peak: number | null) => (peak === null ? "Stille" : `Spitze ${db(peak, false)}`);

/** Warning from the core level when the integer format cut samples off. */
export function clipNote(level: { peak_dbfs: number | null; clipped_samples: number }): string | null {
  if (level.clipped_samples === 0) return null;
  return `Übersteuert: Spitze ${db(level.peak_dbfs ?? 0, true)}, ${level.clipped_samples} Samples abgeschnitten. Pegel senken oder WAV 32 Bit Float wählen.`;
}

/** One result row: peak, true peak and loudness of a written stem; "Stille" without signal. */
export function stemLevelLabel(level: { peak_dbfs: number | null; true_peak_dbtp: number | null; loudness_lufs: number | null }): string {
  if (level.peak_dbfs === null) return "Stille";
  const parts = [peakLabel(level.peak_dbfs)];
  if (level.true_peak_dbtp !== null) parts.push(`True Peak ${decibel(level.true_peak_dbtp, true, "dBTP")}`);
  if (level.loudness_lufs !== null) parts.push(decibel(level.loudness_lufs, false, "LUFS"));
  return parts.join(" · ");
}
