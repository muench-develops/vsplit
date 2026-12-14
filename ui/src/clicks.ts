import type { ClickReport } from "./api";
import { clock } from "./estimate";

const LISTED = 10;

/** `core::detect_clicks` of one stem as a title and the first ten times to jump to. */
export function clickList(report: ClickReport) {
  if (report.count === 0) return { title: "keine Klicks gefunden", times: [], more: 0 };
  const times = report.clicks.slice(0, LISTED).map((click) => ({ at: click.time_s, label: clock(click.time_s) }));
  return { title: `${report.count} ${report.count === 1 ? "Klick" : "Klicks"}:`, times, more: report.count - times.length };
}
