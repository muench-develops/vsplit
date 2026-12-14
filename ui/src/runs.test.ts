import { describe, expect, it } from "vitest";
import type { PastRun } from "./api";
import { runEmpty, runMeta, runSkipped, runStems } from "./runs";

const run = (stems: PastRun["stems"], models = ["htdemucs"]): PastRun => ({
  sidecar: "C:/out/song.vsplit.json",
  source: "song",
  source_sha256: "0",
  models,
  format: "wav16",
  modified: Date.UTC(2026, 11, 13, 14, 30) / 1000,
  stems,
});

describe("runs", () => {
  it("names the models and the time of a run", () => {
    const meta = runMeta(run([], ["htdemucs", "spleeter-2stems"]));
    expect(meta).toMatch(/^htdemucs \+ spleeter-2stems · /);
    expect(meta).toContain("2026");
  });

  it("lists the stems and marks the moved or deleted ones", () => {
    const stems = runStems(
      run([
        { stem: "vocals", path: "C:/out/song_vocals.wav", missing: false },
        { stem: "drums", path: "C:/out/song_drums.wav", missing: true },
      ]),
    );
    expect(stems).toBe("vocals, drums (fehlt)");
    expect(runStems(run([]))).toBe("Keine Stems vermerkt");
  });

  it("explains an empty folder and counts unreadable sidecars", () => {
    expect(runEmpty({ runs: [run([])], skipped: 0 })).toBeNull();
    expect(runEmpty({ runs: [], skipped: 0 })).toBe("Keine früheren Läufe in diesem Ordner. Läufe hinterlassen eine Datei „<Titel>.vsplit.json“ im Ausgabeordner.");
    expect(runSkipped(0)).toBeNull();
    expect(runSkipped(1)).toBe("1 Begleitdatei ist nicht lesbar.");
    expect(runSkipped(2)).toBe("2 Begleitdateien sind nicht lesbar.");
  });
});
