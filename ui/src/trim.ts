import type { Trimmed } from "./api";

const seconds = (s: number) => `${s.toLocaleString("de-DE", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} s`;

/** Result line of "Stille abschneiden"; edges below 0,05 s (the 10 ms pad) count as none. */
export function trimTitle({ removed_start_s, removed_end_s }: Pick<Trimmed, "removed_start_s" | "removed_end_s">) {
  const parts = [];
  if (removed_start_s >= 0.05) parts.push(`${seconds(removed_start_s)} vorn`);
  if (removed_end_s >= 0.05) parts.push(`${seconds(removed_end_s)} hinten`);
  return parts.length ? `${parts.join(" · ")} entfernt` : "keine Stille an den Rändern";
}
