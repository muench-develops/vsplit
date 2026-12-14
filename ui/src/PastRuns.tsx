import { ClockCounterClockwise } from "@phosphor-icons/react";
import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { listRuns, openRun, type ErrorReport, type PastRun, type RunList } from "./api";
import { runEmpty, runMeta, runSkipped, runStems } from "./runs";

export interface OpenedRun {
  run: PastRun;
  folder: string;
  files: string[];
}

/**
 * "Frühere Läufe …": the runs `list_runs` finds in a chosen folder, newest first. Opening one makes
 * only its own existing audio files playable (`open_run`, ADR-0022).
 */
export function PastRuns({ opened, onOpen }: { opened: string | null; onOpen: (run: OpenedRun) => void }) {
  const [folder, setFolder] = useState<string | null>(null);
  const [list, setList] = useState<RunList | null>(null);
  const [error, setError] = useState<ErrorReport | null>(null);

  const pick = async () => {
    const dir = await open({ directory: true, title: "Ausgabeordner früherer Läufe" });
    if (!dir) return;
    setFolder(dir);
    setList(null);
    setError(null);
    listRuns(dir).then(setList, setError);
  };

  const show = (run: PastRun) => {
    if (!folder) return;
    setError(null);
    openRun(folder, run.sidecar).then((files) => onOpen({ run, folder, files }), setError);
  };

  const empty = list && runEmpty(list);
  const skipped = list && runSkipped(list.skipped);

  return (
    <section aria-labelledby="runs-title" className="mt-6 flex flex-col gap-2">
      <h2 id="runs-title" className="text-sm font-semibold">
        Frühere Läufe
      </h2>
      <button type="button" className="btn justify-center" onClick={pick}>
        <ClockCounterClockwise size={18} aria-hidden="true" />
        Frühere Läufe …
      </button>
      {error && (
        <div role="alert" className="border-l-4 border-danger-text pl-3 text-sm">
          <p className="font-semibold">{error.message}</p>
          <p className="text-muted">
            Anderen Ordner wählen oder Leserechte prüfen. <span className="font-mono">({error.code})</span>
          </p>
        </div>
      )}
      {empty && <p className="text-sm text-muted">{empty}</p>}
      {skipped && <p className="text-sm text-muted">{skipped}</p>}
      {list && list.runs.length > 0 && (
        <ul className="flex flex-col gap-1">
          {list.runs.map((run) => (
            <li key={run.sidecar}>
              <button
                type="button"
                aria-current={run.sidecar === opened ? "true" : undefined}
                onClick={() => show(run)}
                className="flex w-full cursor-pointer flex-col rounded-sm border-l-2 border-transparent px-2 py-1 text-left hover:bg-raised aria-[current]:border-accent aria-[current]:bg-raised"
              >
                <span className="break-all text-sm">{run.source}</span>
                <span className="num text-xs text-muted">{runMeta(run)}</span>
                <span className="text-xs text-muted">{runStems(run)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
