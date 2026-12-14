import { MIX_GAIN } from "./mixing";

/** Stems heard in "Zusammen abhören": with any solo only the soloed ones, otherwise all but the muted ones. */
export function audible(files: string[], muted: Set<string>, solo: Set<string>): Set<string> {
  return new Set(files.filter((f) => (solo.size > 0 ? solo.has(f) : !muted.has(f))));
}

export function toggled(set: Set<string>, item: string): Set<string> {
  const next = new Set(set);
  if (!next.delete(item)) next.add(item);
  return next;
}

export const monitorLabel = (action: "Stumm" | "Solo" | "Lautstärke", path: string) => `${action}: ${path.split(/[\\/]/).pop()}`;

/** `<audio>` volume for a stem level; `<audio>` cannot amplify, so above 0 dB it stays at 1. */
export const volumeFactor = (db: number) => Math.min(1, 10 ** (db / 20));

/** What "Zusammen abhören" hands to "Kombinieren …": the heard stems and the level of each stem. */
export type Heard = { heard: Set<string>; levels: Record<string, number> };

/** The heard stems of this run with their levels, as choice and gains for "Kombinieren …". */
export function combinePreset(files: string[], { heard, levels }: Heard) {
  const chosen = files.filter((f) => heard.has(f));
  return { chosen: new Set(chosen), gains: Object.fromEntries(chosen.map((f) => [f, levels[f] ?? MIX_GAIN.initial])) };
}
