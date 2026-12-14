/** `vsplit_core::Estimate`: a value, or "unknown" where the data does not tell. */
type Maybe = number | "unknown";

/** The fields of the `estimate` command the UI shows; the same as MCP `estimate_job`. */
export interface Estimate {
  compute_seconds: Maybe;
  output_files: number;
  output_bytes: Maybe;
}

export const clock = (seconds: number) => {
  const whole = Math.round(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
};

const megabytes = (bytes: number) => `${(bytes / 1_000_000).toLocaleString("de-DE", { maximumFractionDigits: 1 })} MB`;

/** "etwa mm:ss · n Dateien · x MB"; FLAC compresses, so its size is an upper bound. */
export function estimateLabel(e: Estimate, flac: boolean): string {
  const time = e.compute_seconds === "unknown" ? "Dauer unbekannt" : `etwa ${clock(e.compute_seconds)}`;
  const files = `${e.output_files} ${e.output_files === 1 ? "Datei" : "Dateien"}`;
  const size = e.output_bytes === "unknown" ? "Größe unbekannt" : `${flac ? "bis " : ""}${megabytes(e.output_bytes)}`;
  return `${time} · ${files} · ${size}`;
}
