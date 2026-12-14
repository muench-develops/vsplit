import { useState } from "react";
import { checkNaming, type ErrorReport } from "./api";
import { NAMING_PLACEHOLDERS, namePreview } from "./naming";

/**
 * Naming scheme of the stem files below the output folder. When the field is left, core
 * checks it; its `invalid_naming` message shows at the field.
 */
export function NamingField({ naming, input, stem, format, onChange }: { naming: string; input: string | null; stem: string | undefined; format: string; onChange: (naming: string) => void }) {
  const [error, setError] = useState("");
  const check = () => checkNaming(naming).then(() => setError(""), (e: ErrorReport) => setError(e.message));

  return (
    <div className="flex basis-full flex-col gap-1 text-sm">
      <label htmlFor="naming">Dateinamen</label>
      <input
        id="naming"
        className="btn font-mono"
        spellCheck={false}
        value={naming}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? "naming-hint naming-error" : "naming-hint"}
        onChange={(e) => onChange(e.target.value)}
        onBlur={check}
      />
      <span id="naming-hint" className="text-muted">
        {NAMING_PLACEHOLDERS.map((p) => `${p.name} ${p.label}`).join(" · ")}. „/“ legt Unterordner an.
        {input && stem && !error && (
          <>
            {" "}Beispiel: <span className="break-all font-mono">{namePreview(naming, input, stem, format)}</span>
          </>
        )}
      </span>
      {error && (
        <p id="naming-error" role="alert" className="border-l-4 border-danger-text pl-3">
          {error}
        </p>
      )}
    </div>
  );
}
