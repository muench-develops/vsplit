import type { BatchItem } from "./api";
import type { Job } from "./job";

export const NOTIFY_KEY = "vsplit.notify";

const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** Text of the system notification when the job of `input` ended; `null` when nothing is said. */
export function jobNotice(job: Job, input: string): string | null {
  if (job.state === "done") return `Trennung fertig: ${baseName(input)}`;
  if (job.state === "failed") return `Trennung fehlgeschlagen: ${baseName(input)} (${job.error.code})`;
  return null;
}

/** Text of the system notification when a batch ended; a cancelled batch says nothing. */
export function batchNotice(items: BatchItem[]): string | null {
  if (items.some((i) => i.state === "cancelled")) return null;
  const done = items.filter((i) => i.state === "done").length;
  const codes = [...new Set(items.flatMap((i) => (i.state === "failed" && i.error ? [i.error.code] : [])))];
  const over = `Stapel fertig: ${done} von ${items.length} erfolgreich`;
  return codes.length ? `${over}, Fehler: ${codes.join(", ")}` : over;
}

export const shouldNotify = (enabled: boolean, focused: boolean) => enabled && !focused;

export const loadNotify = (storage: Pick<Storage, "getItem">) => storage.getItem(NOTIFY_KEY) !== "off";
