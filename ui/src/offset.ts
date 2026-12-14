import type { AlignReport } from "./api";

/** `core::align_offset` of a stem against its source as one status line. */
export function offsetVerdict({ offset_frames: frames, offset_s: seconds }: AlignReport): string {
  if (frames === null || seconds === null) return "kein Versatz messbar";
  if (frames === 0) return "sample-genau";
  const ms = Math.abs(seconds * 1000).toLocaleString("de-DE", { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  return `${frames > 0 ? "+" : "−"}${Math.abs(frames)} Samples (${ms} ms) ${frames > 0 ? "später" : "früher"}`;
}
