import type { EnsembleMember } from "./api";
import type { Model } from "./selection";

/** One added model and its weight as typed; the chosen model always counts 1. */
export interface Member {
  model: string;
  weight: string;
}

export const DEFAULT_WEIGHT = "1";

export const addMember = (members: Member[], model: string): Member[] =>
  members.some((m) => m.model === model) ? members : [...members, { model, weight: DEFAULT_WEIGHT }];

export const removeMember = (members: Member[], model: string): Member[] => members.filter((m) => m.model !== model);

/** Installed models that can still join the ensemble of `chosen`. */
export const candidates = (models: Model[], chosen: string | null, members: Member[]): Model[] =>
  models.filter((m) => m.installed && m.id !== chosen && !members.some((x) => x.model === m.id));

/**
 * `ensemble` for core: the chosen model with weight 1, then the added ones; `[]` when the
 * switch is off (`null`) or nothing else is added. The Tauri command scales the weights to 1.
 */
export function ensembleArg(chosen: string, members: Member[] | null): EnsembleMember[] {
  const others = (members ?? []).filter((m) => m.model !== chosen);
  if (others.length === 0) return [];
  return [{ model: chosen, weight: 1 }, ...others.map((m) => ({ model: m.model, weight: Number(m.weight) || 0 }))];
}
