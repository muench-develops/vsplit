import type { ShiftOutcome } from "./api";

/** Result line of "Versatz korrigieren": the copy `stem_align` wrote, or none when nothing was off. */
export function alignTitle(shifted: Pick<ShiftOutcome, "path" | "offset_frames"> | null): string {
  if (shifted === null) return "bereits sample-genau";
  const name = shifted.path.split(/[\\/]/).pop() ?? shifted.path;
  const direction = shifted.offset_frames < 0 ? "nach vorn" : "nach hinten";
  return `Ausgerichtet: ${name} (${Math.abs(shifted.offset_frames)} Samples ${direction})`;
}
