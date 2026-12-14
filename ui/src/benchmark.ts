import type { Benchmark } from "./api";
import { DEVICE_LABELS } from "./job";

/** Result line of "Geschwindigkeit messen": how many seconds of audio one second of computing separates. */
export function benchmarkTitle({ realtime_factor, device, note }: Benchmark) {
  const speed = (1 / realtime_factor).toFixed(1).replace(".", ",");
  return `${speed} × Echtzeit auf ${DEVICE_LABELS[device]}${note ? ` (${note})` : ""}`;
}
