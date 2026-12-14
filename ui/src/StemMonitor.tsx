import { convertFileSrc } from "@tauri-apps/api/core";
import { Play, Stack, Stop } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import { MIX_GAIN, decibel } from "./mixing";
import { audible, monitorLabel, toggled, volumeFactor, type Heard } from "./monitor";

const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** "Zusammen abhören": plays the audio stems of one run at once, each with mute, solo and volume; writes no file. */
export function StemMonitor({ files, onPlay, onError, onApply }: { files: string[]; onPlay: () => void; onError: (message: string) => void; onApply: (heard: Heard) => void }) {
  const players = useRef(new Map<string, HTMLAudioElement>());
  const [playing, setPlaying] = useState(false);
  const [muted, setMuted] = useState<Set<string>>(new Set());
  const [solo, setSolo] = useState<Set<string>>(new Set());
  const [levels, setLevels] = useState<Record<string, number>>({});
  const level = (file: string) => levels[file] ?? MIX_GAIN.initial;
  const heard = audible(files, muted, solo);

  useEffect(() => {
    for (const [file, player] of players.current) {
      player.muted = !heard.has(file);
      player.volume = volumeFactor(level(file));
    }
  });

  const stop = () => {
    for (const player of players.current.values()) player.pause();
    setPlaying(false);
  };

  // A rerun or leaving the result unmounts the players; stop them first.
  useEffect(() => stop, []);

  // shortcut: one <audio> per stem, started together, may drift by a few ms; sample-exact Web Audio needs `asset:` in the CSP connect-src.
  const start = () => {
    onPlay();
    const all = [...players.current.values()];
    for (const player of all) player.currentTime = 0;
    setPlaying(true);
    Promise.all(all.map((p) => p.play())).catch((e) => {
      stop();
      onError(`Die Stems lassen sich nicht zusammen abspielen: ${e}`);
    });
  };

  return (
    <fieldset className="flex flex-col gap-3 rounded border border-control p-3">
      <legend className="px-1 font-semibold">Zusammen abhören</legend>
      <button type="button" className="btn self-start" aria-pressed={playing} onClick={playing ? stop : start}>
        {playing ? <Stop size={18} aria-hidden="true" /> : <Play size={18} aria-hidden="true" />}
        {playing ? "Stoppen" : "Alle abspielen"}
      </button>
      <ul className="flex flex-col gap-2">
        {files.map((file) => (
          <li key={file} className="flex flex-wrap items-center gap-2">
            <button type="button" className="btn" aria-pressed={muted.has(file)} aria-label={monitorLabel("Stumm", file)} onClick={() => setMuted(toggled(muted, file))}>
              Stumm
            </button>
            <button type="button" className="btn" aria-pressed={solo.has(file)} aria-label={monitorLabel("Solo", file)} onClick={() => setSolo(toggled(solo, file))}>
              Solo
            </button>
            <span className={`break-all font-mono text-sm ${heard.has(file) ? "" : "text-muted line-through"}`}>{baseName(file)}</span>
            <label className="flex items-center gap-2 text-sm">
              Lautstärke
              <input
                type="range"
                className="cursor-pointer accent-[var(--accent)]"
                min={MIX_GAIN.min}
                max={MIX_GAIN.max}
                step={0.5}
                value={level(file)}
                aria-label={monitorLabel("Lautstärke", file)}
                aria-valuetext={decibel(level(file), true, "dB")}
                onChange={(e) => setLevels({ ...levels, [file]: e.target.valueAsNumber })}
              />
              <span className="w-16 tabular-nums">{decibel(level(file), true, "dB")}</span>
            </label>
            <audio
              ref={(el) => {
                if (el) players.current.set(file, el);
                else players.current.delete(file);
              }}
              src={convertFileSrc(file)}
              preload="none"
              onEnded={stop}
            />
          </li>
        ))}
      </ul>
      {files.some((f) => level(f) > 0) && <p className="text-sm text-muted">Über 0 dB wird erst beim Mischen lauter; beim Abhören bleibt es bei 0 dB.</p>}
      <button type="button" className="btn self-start" disabled={heard.size === 0} onClick={() => onApply({ heard, levels })}>
        <Stack size={18} aria-hidden="true" />
        In Kombinieren übernehmen
      </button>
    </fieldset>
  );
}
