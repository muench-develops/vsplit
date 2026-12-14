import type { Model } from "./selection";

/** Upper limits of the residual (dB relative to the source) for each verdict. */
export const NULL_LIMITS = { identical: -40, audible: -15 };

export type Tone = "success" | "warning" | "danger";

const words = (residualDb: number): [string, Tone] => {
  if (residualDb <= NULL_LIMITS.identical) return ["praktisch identisch", "success"];
  return residualDb <= NULL_LIMITS.audible ? ["hörbare Abweichung", "warning"] : ["deutliche Abweichung", "danger"];
};

/** The residual as a number and in words; `null` is a residual of zero. */
export function nullVerdict(residualDb: number | null): { text: string; tone: Tone } {
  if (residualDb === null) return { text: "Kein messbarer Rest · praktisch identisch", tone: "success" };
  const [verdict, tone] = words(residualDb);
  const db = `${residualDb < 0 ? "−" : ""}${Math.abs(residualDb).toLocaleString("de-DE", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} dB`;
  return { text: `Restpegel ${db} · ${verdict}`, tone };
}

/** Whether the chosen stems leave part of the source out, so they cannot add up to it. */
export function partialRun(model: Model, stems: string[]): boolean {
  // The instrumental alias is the mix minus the vocals, so both together are the whole mix.
  if (stems.includes("vocals") && stems.includes("instrumental") && "instrumental" in (model.stem_aliases ?? {})) return false;
  return !model.stems.every((s) => stems.includes(s));
}
