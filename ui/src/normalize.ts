import type { NormalizeChoice, NormalizeOutcome } from "./api";
import { decibel } from "./mixing";

/** Targets "Normalisieren" offers; the first is the default. */
export const NORMALIZE_TARGETS: { label: string; target: NormalizeChoice }[] = [
  { label: "Spitze −1 dBFS", target: { peakDbfs: -1 } },
  { label: "−14 LUFS", target: { lufs: -14 } },
];

/** Result line of "Normalisieren": the copy `stem_normalize` wrote and the gain it applied. */
export const normalizeTitle = (normalized: Pick<NormalizeOutcome, "path" | "gain_db">) =>
  `Normalisiert: ${normalized.path.split(/[\\/]/).pop() ?? normalized.path} (${decibel(normalized.gain_db, true, "dB")})`;
