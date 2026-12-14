/** `vsplit_core::DEFAULT_NAMING`. */
export const DEFAULT_NAMING = "{title}_{stem}.{ext}";

/** Placeholders `core::validate_naming` accepts. */
export const NAMING_PLACEHOLDERS = [
  { name: "{title}", label: "Name der Quelldatei ohne Endung" },
  { name: "{stem}", label: "Stem, z. B. vocals" },
  { name: "{ext}", label: "Endung des Formats" },
];

export const NAMING_KEY = "vsplit.naming";

const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** File name core writes for `stem` of `input` under `naming`; any format but FLAC is WAV. */
export function namePreview(naming: string, input: string, stem: string, format: string): string {
  const name = baseName(input);
  const dot = name.lastIndexOf(".");
  const title = dot > 0 ? name.slice(0, dot) : name;
  return naming
    .replaceAll("{title}", title)
    .replaceAll("{stem}", stem)
    .replaceAll("{ext}", format === "flac" ? "flac" : "wav");
}

export const loadNaming = (storage: Pick<Storage, "getItem">) => storage.getItem(NAMING_KEY) ?? DEFAULT_NAMING;
