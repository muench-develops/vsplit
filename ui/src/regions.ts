import type { Regions } from "./api";

/** Result line of "Abschnitte exportieren" for one stem. */
export function regionsTitle(regions: Regions) {
  const n = regions.files.length;
  if (n === 0) return "keine aktiven Abschnitte";
  return `${n} ${n === 1 ? "Abschnitt" : "Abschnitte"} geschrieben`;
}
