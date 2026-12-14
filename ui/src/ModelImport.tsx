import { FileArrowUp } from "@phosphor-icons/react";
import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { importModel, type ErrorReport } from "./api";
import { importFailureHint, importedTitle } from "./importing";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done" } | { kind: "failed"; error: ErrorReport };

/** "Aus Datei importieren …": installs a model without download from a file the user picks. */
export function ModelImport({ model, name, installed, licenseAccepted, onImported }: { model: string; name: string; installed: boolean; licenseAccepted: boolean; onImported: () => void }) {
  const [state, setState] = useState<State>({ kind: "idle" });
  // Stays mounted after the import so the success line remains readable.
  if (installed && state.kind !== "done") return null;

  const run = async () => {
    const path = await open({ title: `Modelldatei für ${name}` });
    if (!path) return;
    setState({ kind: "running" });
    importModel(model, path, licenseAccepted).then(
      () => {
        setState({ kind: "done" });
        onImported();
      },
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <div className="flex flex-wrap items-center gap-2 px-3 pb-3 pl-10">
      {!installed && (
        <button type="button" className="btn" aria-label={`Aus Datei importieren: ${name}`} disabled={state.kind === "running"} onClick={run}>
          <FileArrowUp size={18} aria-hidden="true" />
          {state.kind === "running" ? "Prüfe und importiere …" : "Aus Datei importieren …"}
        </button>
      )}
      <span role="status" className="text-sm text-muted">
        {state.kind === "done" && importedTitle(name)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Import fehlgeschlagen: {state.error.message} <span className="text-muted">{importFailureHint(state.error)}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </div>
  );
}
