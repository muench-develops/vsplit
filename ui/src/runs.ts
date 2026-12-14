import type { PastRun, RunList } from "./api";

/** "htdemucs + spleeter-2stems · 13.12.2026, 15:30" */
export function runMeta(run: PastRun): string {
  const when = new Date(run.modified * 1000).toLocaleString("de-DE", { dateStyle: "medium", timeStyle: "short" });
  return `${run.models.join(" + ")} · ${when}`;
}

export function runStems(run: PastRun): string {
  if (run.stems.length === 0) return "Keine Stems vermerkt";
  return run.stems.map((s) => (s.missing ? `${s.stem} (fehlt)` : s.stem)).join(", ");
}

export function runEmpty(list: RunList): string | null {
  return list.runs.length ? null : "Keine früheren Läufe in diesem Ordner. Läufe hinterlassen eine Datei „<Titel>.vsplit.json“ im Ausgabeordner.";
}

export function runSkipped(skipped: number): string | null {
  if (skipped === 0) return null;
  return skipped === 1 ? "1 Begleitdatei ist nicht lesbar." : `${skipped} Begleitdateien sind nicht lesbar.`;
}
