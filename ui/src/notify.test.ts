import { describe, expect, it } from "vitest";
import type { BatchItem, ErrorReport } from "./api";
import { NOTIFY_KEY, batchNotice, jobNotice, loadNotify, shouldNotify } from "./notify";

const error: ErrorReport = { code: "decode_failed", message: "kaputt", hint: "" };
const done = { state: "done" as const, result: { outputs: [], notes: [], levels: [], reused: false }, folder: "C:\\out" };

describe("jobNotice", () => {
  it("names the file of a finished job", () => {
    expect(jobNotice(done, "C:\\Musik\\song.mp3")).toBe("Trennung fertig: song.mp3");
  });

  it("names the file and the error code of a failed job", () => {
    expect(jobNotice({ state: "failed", error }, "/home/a/song.flac")).toBe("Trennung fehlgeschlagen: song.flac (decode_failed)");
  });

  it("stays silent for a cancelled job", () => {
    expect(jobNotice({ state: "cancelled" }, "song.wav")).toBeNull();
  });
});

describe("batchNotice", () => {
  const item = (state: BatchItem["state"], code?: string): BatchItem => ({ input: "a.wav", state, percent: 100, error: code ? { ...error, code } : undefined });

  it("counts the successful files", () => {
    expect(batchNotice([item("done"), item("done")])).toBe("Stapel fertig: 2 von 2 erfolgreich");
  });

  it("adds the distinct error codes of failed files", () => {
    expect(batchNotice([item("done"), item("failed", "decode_failed"), item("failed", "decode_failed"), item("failed", "out_of_memory")])).toBe(
      "Stapel fertig: 1 von 4 erfolgreich, Fehler: decode_failed, out_of_memory",
    );
  });

  it("stays silent for a cancelled batch", () => {
    expect(batchNotice([item("done"), item("cancelled")])).toBeNull();
  });
});

describe("shouldNotify", () => {
  it("notifies only when switched on and the window has no focus", () => {
    expect(shouldNotify(true, false)).toBe(true);
    expect(shouldNotify(true, true)).toBe(false);
    expect(shouldNotify(false, false)).toBe(false);
  });
});

describe("loadNotify", () => {
  it("is on unless switched off", () => {
    expect(loadNotify({ getItem: () => null })).toBe(true);
    expect(loadNotify({ getItem: (k) => (k === NOTIFY_KEY ? "off" : null) })).toBe(false);
    expect(loadNotify({ getItem: () => "on" })).toBe(true);
  });
});
