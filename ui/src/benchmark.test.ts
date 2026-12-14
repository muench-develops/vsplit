import { describe, expect, it } from "vitest";
import type { Benchmark } from "./api";
import { benchmarkTitle } from "./benchmark";

const measured = (realtime_factor: number, device: Benchmark["device"], note?: string): Benchmark => ({
  model: "htdemucs",
  device,
  audio_seconds: 10,
  elapsed_seconds: 10 * realtime_factor,
  realtime_factor,
  note,
});

describe("benchmarkTitle", () => {
  it("states the speed as a multiple of real time with a decimal comma", () => {
    expect(benchmarkTitle(measured(0.238, "cpu"))).toBe("4,2 × Echtzeit auf CPU");
    expect(benchmarkTitle(measured(2, "cpu"))).toBe("0,5 × Echtzeit auf CPU");
  });

  it("names the device the model actually ran on and why it fell back", () => {
    expect(benchmarkTitle(measured(0.05, "directml"))).toBe("20,0 × Echtzeit auf GPU (DirectML)");
    expect(benchmarkTitle(measured(0.5, "cpu", "DirectML unavailable"))).toBe("2,0 × Echtzeit auf CPU (DirectML unavailable)");
  });
});
