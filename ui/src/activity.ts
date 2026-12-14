import type { Region } from "./api";

/** "mm:ss,d": the time of a region to a tenth of a second. */
export const tenths = (seconds: number) => {
  const t = Math.round(seconds * 10);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(Math.floor(t / 600))}:${pad(Math.floor((t % 600) / 10))},${t % 10}`;
};

export const regionLabel = ({ start_s, end_s }: Region) => `${tenths(start_s)}–${tenths(end_s)}`;

/** Text line under the list: number of regions and their summed length. */
export function activitySummary(regions: Region[]) {
  if (regions.length === 0) return "durchgehend still";
  const active = regions.reduce((sum, r) => sum + r.end_s - r.start_s, 0);
  return `${regions.length} ${regions.length === 1 ? "Abschnitt" : "Abschnitte"}, zusammen ${tenths(active)} aktiv`;
}
