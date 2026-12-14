import { useState } from "react";
import { checkBandLimits, type ErrorReport } from "./api";
import { BAND_FIELDS, bandLimits, type Band } from "./job";

const EMPTY: Band = { highpass: "", lowpass: "" };

/**
 * Optional high- and low-pass per chosen model stem, folded away by default. When a field
 * is left, core checks that stem's values; its `invalid_parameter` message shows at the fields.
 */
export function StemBands({ stems, chosen, bands, onChange }: { stems: string[]; chosen: string[]; bands: Record<string, Band>; onChange: (bands: Record<string, Band>) => void }) {
  const [errors, setErrors] = useState<Record<string, string>>({});
  const setError = (stem: string, message: string) => setErrors((all) => ({ ...all, [stem]: message }));
  const check = (stem: string) => {
    const limits = bandLimits([stem], bands);
    if (limits.length === 0) return setError(stem, "");
    checkBandLimits(limits, chosen).then(
      () => setError(stem, ""),
      (e: ErrorReport) => setError(stem, e.message),
    );
  };

  if (stems.length === 0) return null;
  return (
    <details className="mt-3">
      <summary className="cursor-pointer text-sm">Übersprechen filtern (Hoch-/Tiefpass)</summary>
      <p className="mt-2 text-sm text-muted">Was ein Filter aus einem Stem entfernt, landet im Residual. Leere Felder filtern nicht.</p>
      <div className="mt-2 flex flex-col gap-3">
        {stems.map((stem) => {
          const error = errors[stem];
          const errorId = `band-error-${stem}`;
          return (
            <fieldset key={stem} className="flex flex-wrap items-end gap-4">
              <legend className="text-sm font-semibold capitalize">{stem}</legend>
              {BAND_FIELDS.map((field) => (
                <label key={field.key} className="flex flex-col gap-1 text-sm">
                  {field.label}
                  <input
                    type="number"
                    step="any"
                    className="btn w-28 tabular-nums"
                    value={(bands[stem] ?? EMPTY)[field.key]}
                    aria-invalid={error ? true : undefined}
                    aria-describedby={error ? errorId : undefined}
                    onChange={(e) => onChange({ ...bands, [stem]: { ...(bands[stem] ?? EMPTY), [field.key]: e.target.value } })}
                    onBlur={() => check(stem)}
                  />
                </label>
              ))}
              {error && (
                <p id={errorId} role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
                  {error}
                </p>
              )}
            </fieldset>
          );
        })}
      </div>
    </details>
  );
}
