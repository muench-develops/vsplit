/** A model as returned by the `list_models` Tauri command. */
export interface Model {
  id: string;
  name: string;
  stems: string[];
  license: string;
  commercial_use: boolean;
  license_note: string | null;
  /** Download and import need an explicit license confirmation (CLI `--accept-license`). */
  requires_license_acceptance: boolean;
  installed: boolean;
  /** Set for models without a download URL: how to import them instead. */
  import_hint?: string;
  /** Extra stems written as another, e.g. instrumental as the residual; absent if none. */
  stem_aliases?: Record<string, string>;
  /** STFT settings of a spectral model; absent for waveform models. */
  stft?: object;
}

export interface Selection {
  model: string | null;
  stems: string[];
  /** The purpose model and stems came from; absent once either is changed by hand. */
  purpose?: string;
  /** Why the purpose's model fits, from the core recommendation. */
  reason?: string;
}

/** `vsplit_core::Recommendation`, the result of the `recommend_preset` Tauri command. */
export interface Recommendation {
  preset: string;
  model: string;
  stems: string[];
  installed: boolean;
  reason: string;
}

/** Purposes of `recommend_preset`; "" is choosing model and stems by hand. */
export const PURPOSES = [
  { value: "", label: "Selbst wählen" },
  { value: "instrumental", label: "Karaoke (alles ohne Gesang)" },
  { value: "acapella", label: "A cappella (nur Gesang)" },
  { value: "drums_only", label: "Nur Schlagzeug" },
  { value: "four_stems", label: "4 Stems (Gesang, Drums, Bass, Rest)" },
];

export function fromRecommendation(r: Recommendation): Selection {
  return { model: r.model, stems: r.stems, purpose: r.preset, reason: r.reason };
}

/** Toggles `stem` by hand, which leaves any purpose. */
export function chooseStem(model: Model, selection: Selection, stem: string): Selection {
  return { model: selection.model, stems: toggleStem(model, selection.stems, stem) };
}

export interface Badge {
  label: string;
  tone: "success" | "muted" | "warning";
}

export const extension = (path: string) => {
  const name = path.split(/[\\/]/).pop() ?? "";
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
};

/** Appends supported, not yet queued files; the rest comes back as `rejected`. */
export function addFiles(queue: string[], paths: string[], extensions: string[]) {
  const rejected = paths.filter((p) => !extensions.includes(extension(p)));
  const added = paths.filter((p) => !rejected.includes(p));
  return { queue: [...new Set([...queue, ...added])], rejected };
}

/** The model's own stems, then its aliases. */
export function offeredStems(model: Model): string[] {
  return [...model.stems, ...Object.keys(model.stem_aliases ?? {})];
}

/** Switches to `model`, keeping the chosen stems it offers, else all of its own stems. */
export function selectModel(model: Model, stems: string[]): Selection {
  const kept = offeredStems(model).filter((s) => stems.includes(s));
  return { model: model.id, stems: kept.length > 0 ? kept : [...model.stems] };
}

/** Toggles `stem`, keeping the model's stem order. */
export function toggleStem(model: Model, stems: string[], stem: string): string[] {
  const chosen = stems.includes(stem) ? stems.filter((s) => s !== stem) : [...stems, stem];
  return offeredStems(model).filter((s) => chosen.includes(s));
}

/** Status words shown next to a model; colour is never the only signal. */
export function modelBadges(model: Model): Badge[] {
  const badges: Badge[] = [
    model.installed ? { label: "installiert", tone: "success" } : { label: "Download", tone: "muted" },
  ];
  if (!model.commercial_use) badges.push({ label: "nicht kommerziell", tone: "warning" });
  return badges;
}

/** Why "Trennen starten" is disabled, or `null` if the selection can be separated. */
export function startBlocker(model: Model | undefined, stems: string[]): string | null {
  if (!model) return "Kein Modell gewählt.";
  if (!model.installed) return `${model.name} ist nicht installiert; erst ${model.import_hint ? "importieren" : "herunterladen"}.`;
  if (stems.length === 0) return "Mindestens einen Stem wählen.";
  return null;
}

export type DownloadState =
  | { kind: "none" }
  | { kind: "import"; hint: string }
  | { kind: "blocked"; reason: string }
  | { kind: "ready" };

/** Whether "Herunterladen" is offered for `model`, and why it is disabled if it is. */
export function downloadState(model: Model, offline: boolean, licenseAccepted: boolean): DownloadState {
  if (model.installed) return { kind: "none" };
  if (model.import_hint) return { kind: "import", hint: model.import_hint };
  if (offline) return { kind: "blocked", reason: "Offline-Modus (VSPLIT_OFFLINE): Downloads sind gesperrt." };
  if (model.requires_license_acceptance && !licenseAccepted) return { kind: "blocked", reason: "Erst die Lizenz bestätigen." };
  return { kind: "ready" };
}
