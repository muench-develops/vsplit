import type { OctaveBand } from "./api";

/** Shares this far under the whole stem draw no bar. */
const FLOOR_DB = -60;

/** Centre of an octave band; its upper edge may be clamped to Nyquist, its lower edge never is. */
const centre = ({ low_hz }: OctaveBand) => {
  const hz = low_hz * Math.SQRT2;
  return hz < 1000 ? `${Math.round(hz)} Hz` : `${Math.round(hz / 1000)} kHz`;
};

const db = (value: number) => `${value < 0 ? "−" : ""}${Math.abs(value).toLocaleString("de-DE", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} dB`;

/** One bar: centre label, share as text ("–" for silence) and height from 0 to 1. */
export const bandBar = (band: OctaveBand) => ({
  centre: centre(band),
  value: band.energy_db === null ? "–" : db(band.energy_db),
  height: band.energy_db === null ? 0 : Math.max(0, 1 - band.energy_db / FLOOR_DB),
});

/** Text line under the bars: the band with the most energy. */
export function bandSummary(bands: OctaveBand[]) {
  const loud = bands.filter((b) => b.energy_db !== null);
  if (loud.length === 0) return "durchgehend still";
  const strongest = loud.reduce((a, b) => ((b.energy_db ?? FLOOR_DB) > (a.energy_db ?? FLOOR_DB) ? b : a));
  return `Schwerpunkt ${centre(strongest)}`;
}
