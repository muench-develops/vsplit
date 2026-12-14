import type { DoctorReport } from "./api";

type Provider = DoctorReport["providers"][number];
type Dir = DoctorReport["dirs"][number];

export const MODEL_STATES: Record<DoctorReport["models"][number]["state"], string> = {
  installed: "installiert",
  missing: "fehlt",
  checksum_mismatch: "Prüfsumme passt nicht",
};

export const providerState = (p: Provider) => (!p.available ? "nicht verfügbar" : p.enabled ? "nutzbar" : "nicht eingebaut");

export const dirState = (d: Dir) => (d.writable ? "beschreibbar" : `nicht beschreibbar${d.problem ? ` (${d.problem})` : ""}`);

export const cpuLine = ({ cpu }: DoctorReport) =>
  `${cpu.arch}, ${cpu.cores} Kerne${cpu.features.length > 0 ? ` (${cpu.features.join(", ")})` : ""}`;

/** Status line of the "Systemdiagnose" view. */
export const adviceStatus = (advice: string[]) =>
  advice.length === 0 ? "Keine Probleme gefunden" : `${advice.length} ${advice.length === 1 ? "Empfehlung" : "Empfehlungen"}`;

/** Plain-text report for "Bericht kopieren", one fact per line. */
export const reportText = (r: DoctorReport) =>
  [
    `vsplit ${r.vsplit_version}`,
    `CPU: ${cpuLine(r)}`,
    `RAM: ${r.memory_mb} MB`,
    `Provider: ${r.providers.map((p) => `${p.name} ${providerState(p)}`).join(", ")}`,
    "Modelle:",
    ...r.models.map((m) => `- ${m.id}: ${MODEL_STATES[m.state]}`),
    "Ordner:",
    ...r.dirs.map((d) => `- ${d.path}: ${dirState(d)}`),
    ...(r.advice.length === 0 ? [adviceStatus(r.advice)] : ["Empfehlungen:", ...r.advice.map((a) => `- ${a}`)]),
  ].join("\n");
