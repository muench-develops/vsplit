import type { Analysis, InputCheck } from "./api";
import { decibel } from "./mixing";

/** Hints for a source that will give harsh, dull, humming or noisy stems; empty for a clean one. */
export function inputNotes({ flat_peaks, cutoff_hz, hum_hz, noise_floor_dbfs }: InputCheck): string[] {
  const notes = [];
  if (flat_peaks > 0) {
    notes.push(`Quelle übersteuert: ${flat_peaks.toLocaleString("de-DE")} abgeschnittene Spitzen. Stems klingen an diesen Stellen kratzig.`);
  }
  if (cutoff_hz !== null) {
    const khz = (cutoff_hz / 1000).toLocaleString("de-DE", { maximumFractionDigits: 1 });
    notes.push(`Quelle bandbegrenzt: Inhalt endet bei ${khz} kHz. Höhen darüber kann kein Stem zurückholen.`);
  }
  if (hum_hz !== null) {
    notes.push(`Netzbrummen bei ${hum_hz} Hz erkannt. Es bleibt als Dauerton im Bass- oder Rest-Stem.`);
  }
  if (noise_floor_dbfs !== null) {
    notes.push(`Rauschteppich ${decibel(noise_floor_dbfs, false, "dBFS")}: Rauschen landet in den Stems.`);
  }
  return notes;
}

/** German note names for the sharps the core reports; A# and B are B and H in German. */
const NOTE_NAMES: Record<string, string> = { "C#": "Cis", "D#": "Dis", "F#": "Fis", "G#": "Gis", "A#": "B", B: "H" };

/** "120 BPM · a-Moll"; German key names, minor in lower case like German scores. */
export function tempoKey({ bpm, key }: Analysis): string {
  const parts = [];
  if (bpm !== "unknown") parts.push(`${Math.round(bpm)} BPM`);
  if (key !== "unknown") {
    const [note, mode] = key.split(" ");
    const name = NOTE_NAMES[note] ?? note;
    parts.push(mode === "minor" ? `${name.toLowerCase()}-Moll` : `${name}-Dur`);
  }
  return parts.length > 0 ? parts.join(" · ") : "nicht erkennbar";
}
