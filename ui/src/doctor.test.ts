import { describe, expect, it } from "vitest";
import type { DoctorReport } from "./api";
import { adviceStatus, reportText } from "./doctor";

const report = (advice: string[]): DoctorReport => ({
  vsplit_version: "0.1.0",
  cpu: { arch: "x86_64", cores: 8, features: ["avx2", "fma"] },
  memory_mb: 16384,
  providers: [
    { name: "cpu", available: true, enabled: true },
    { name: "directml", available: true, enabled: false },
    { name: "cuda", available: false, enabled: false },
  ],
  models: [
    { id: "htdemucs", state: "installed" },
    { id: "umx", state: "missing" },
    { id: "old", state: "checksum_mismatch" },
  ],
  dirs: [
    { path: "C:\\cache", writable: true },
    { path: "D:\\out", writable: false, problem: "Zugriff verweigert" },
  ],
  advice,
});

describe("reportText", () => {
  it("lists version, CPU, RAM, providers, models, folders and advice line by line", () => {
    expect(reportText(report(["cannot write to D:\\out"]))).toBe(
      [
        "vsplit 0.1.0",
        "CPU: x86_64, 8 Kerne (avx2, fma)",
        "RAM: 16384 MB",
        "Provider: cpu nutzbar, directml nicht eingebaut, cuda nicht verfügbar",
        "Modelle:",
        "- htdemucs: installiert",
        "- umx: fehlt",
        "- old: Prüfsumme passt nicht",
        "Ordner:",
        "- C:\\cache: beschreibbar",
        "- D:\\out: nicht beschreibbar (Zugriff verweigert)",
        "Empfehlungen:",
        "- cannot write to D:\\out",
      ].join("\n"),
    );
  });

  it("says no problems were found when there is no advice", () => {
    expect(reportText(report([])).split("\n").slice(-1)).toEqual(["Keine Probleme gefunden"]);
  });
});

describe("adviceStatus", () => {
  it("is the all-clear without advice and counts the advice otherwise", () => {
    expect(adviceStatus([])).toBe("Keine Probleme gefunden");
    expect(adviceStatus(["a"])).toBe("1 Empfehlung");
    expect(adviceStatus(["a", "b"])).toBe("2 Empfehlungen");
  });
});
