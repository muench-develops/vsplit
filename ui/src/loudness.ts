import type { LoudnessPoint, LoudnessTimeline } from "./api";
import { clock } from "./estimate";

const FLOOR_LUFS = -70;
const SHORT_TERM_S = 3;

/** Short-term loudness; its 3 s window is still filling in the first seconds, so momentary stands in. */
const level = (point: LoudnessPoint) => point.short_term_lufs ?? point.momentary_lufs;

const lufs = (value: number) => `${value < 0 ? "−" : ""}${Math.abs(value).toLocaleString("de-DE", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} LUFS`;

/** A passage starts where its window starts, so the preview plays what was measured. */
const passage = (kind: string, point: LoudnessPoint) => {
  const at = Math.max(0, point.time_s - SHORT_TERM_S);
  const value = level(point);
  return { at, label: `${kind} Abschnitt ab ${clock(at)} (${value === null ? "still" : lufs(value)})` };
};

/** Text alternative of the curve: the loudest and the quietest passage, a silent one counting as quietest. */
export function loudnessSummary({ points }: LoudnessTimeline) {
  if (points.length === 0) return { loudest: null, quietest: null, title: "zu kurz für einen Verlauf" };
  const loud = points.filter((p) => level(p) !== null);
  if (loud.length === 0) return { loudest: null, quietest: null, title: "durchgehend still" };
  const loudest = loud.reduce((a, b) => ((level(b) ?? FLOOR_LUFS) > (level(a) ?? FLOOR_LUFS) ? b : a));
  const quietest = points.find((p) => level(p) === null) ?? loud.reduce((a, b) => ((level(b) ?? FLOOR_LUFS) < (level(a) ?? FLOOR_LUFS) ? b : a));
  return { loudest: passage("lautester", loudest), quietest: passage("leisester", quietest), title: "" };
}

/** SVG path of the curve, 0 LUFS at the top and −70 LUFS or silence at the bottom. */
export const loudnessPath = (points: LoudnessPoint[], height: number) =>
  points.map((p, i) => `${i === 0 ? "M" : "L"}${i} ${Math.round((height * Math.max(level(p) ?? FLOOR_LUFS, FLOOR_LUFS)) / FLOOR_LUFS)}`).join(" ");
