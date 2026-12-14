import type { StereoReport } from "./api";

const number = (value: number, digits: number) =>
  `${value < 0 ? "−" : ""}${Math.abs(value).toLocaleString("de-DE", { minimumFractionDigits: digits, maximumFractionDigits: digits })}`;

const OUT_OF_PHASE = "Gegenphasig: Teile des Stems werden in Mono leiser oder verschwinden.";

/** `core::stereo_report` of one stem in words; `warning` is set for a negative correlation. */
export function phaseVerdict(report: StereoReport): { text: string; warning: string | null } {
  if (report.correlation === null) return { text: "stumm", warning: null };
  const mono = report.mono_loss_db === null ? "Mono löscht sich aus" : `Mono ${number(report.mono_loss_db, 1)} dB`;
  return {
    text: `Korrelation ${number(report.correlation, 2)} · ${mono}`,
    warning: report.correlation < 0 ? OUT_OF_PHASE : null,
  };
}
