import type { BleedReport } from "./api";
import { clock } from "./estimate";

/** Same window length as `BLEED_WINDOW_S` of the Tauri command `stem_bleed`. */
const WINDOW_S = 3;
const FLOOR_DB = -60;

/** The three strongest windows of `core::bleed_report`, the correlation shown as 20·log10|r| in dB. */
export function bleedList(report: BleedReport) {
  return report.windows.slice(0, 3).map(({ start_s, correlation }) => {
    const db = Math.round(20 * Math.log10(Math.abs(correlation)));
    const level = db > FLOOR_DB ? `${db < 0 ? "−" : ""}${Math.abs(db)} dB` : `≤ −${-FLOOR_DB} dB`;
    return `${clock(start_s)}–${clock(start_s + WINDOW_S)} · ${level}`;
  });
}
