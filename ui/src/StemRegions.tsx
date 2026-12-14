import { FolderOpen, Scissors } from "@phosphor-icons/react";
import { useState } from "react";
import { openFolder, stemRegions, type ErrorReport, type Regions } from "./api";
import { regionsTitle } from "./regions";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; regions: Regions } | { kind: "failed"; error: ErrorReport };

/** "Abschnitte exportieren": the active sections of one written stem as single files. */
export function StemRegions({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });
  const [folderError, setFolderError] = useState("");

  const run = () => {
    setState({ kind: "running" });
    stemRegions(path).then(
      (regions) => setState({ kind: "done", regions }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Abschnitte exportieren: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <Scissors size={18} aria-hidden="true" />
        {state.kind === "running" ? "Exportiere …" : "Abschnitte exportieren"}
      </button>
      <span role="status" className="flex flex-wrap items-center gap-1 text-sm tabular-nums text-muted">
        {state.kind === "done" && regionsTitle(state.regions)}
        {state.kind === "done" && state.regions.files.length > 0 && (
          <button
            type="button"
            className="inline-flex items-center gap-1 rounded px-1 underline hover:text-fg"
            aria-label={`Ordner mit den Abschnitten von ${name} öffnen`}
            onClick={() => openFolder(state.regions.out_dir).catch((e) => setFolderError(`Ordner lässt sich nicht öffnen: ${e}`))}
          >
            <FolderOpen size={16} aria-hidden="true" />
            Ordner öffnen
          </button>
        )}
        {folderError}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Export der Abschnitte fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
