/** Lossless formats `core::OutputFormat` writes. */
export const EXPORT_FORMATS = [
  { value: "wav16", label: "WAV 16 Bit" },
  { value: "wav24", label: "WAV 24 Bit" },
  { value: "wav32f", label: "WAV 32 Bit Float" },
  { value: "flac", label: "FLAC" },
];

/** Target sample rates; `null` keeps the rate of each stem. */
export const EXPORT_RATES: { value: number | null; label: string }[] = [
  { value: null, label: "Wie die Stems" },
  { value: 44100, label: "44,1 kHz" },
  { value: 48000, label: "48 kHz" },
  { value: 96000, label: "96 kHz" },
];

/** Why "Exportieren" is disabled, or `null`. */
export function exportBlocker(audioFiles: number, exporting: boolean): string | null {
  if (exporting) return "Der Export läuft.";
  return audioFiles === 0 ? "Der Lauf hat keine Audiodateien geschrieben." : null;
}

export const exportTitle = (files: number) => `Exportiert: ${files} ${files === 1 ? "Datei" : "Dateien"}`;
