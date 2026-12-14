import type { ErrorReport } from "./api";
import type { Model } from "./selection";

/** Whether "Aus Datei importieren …" is offered: a missing model without download, or a download that answered `import_required`. */
export const offersImport = (model: Model, downloadError?: ErrorReport) =>
  !model.installed && (!!model.import_hint || downloadError?.code === "import_required");

export const importedTitle = (name: string) => `${name} importiert (SHA-256 geprüft).`;

export const importFailureHint = (error: ErrorReport) =>
  `${error.hint} Die Datei muss mit tools/export aus dem offenen Checkpoint erzeugt sein (siehe docs/models.md).`;
