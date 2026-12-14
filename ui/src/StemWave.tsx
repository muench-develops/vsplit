import { useEffect, useState } from "react";
import { stemWaveform, type StemWaveform } from "./api";
import { peaksPath, stemOf } from "./waveform";

const HEIGHT = 32;

/** Decorative waveform of one written stem plus its length; `position` (0..1) marks playback. */
export function StemWave({ path, position, clock }: { path: string; position: number | null; clock: (s: number) => string }) {
  const [wave, setWave] = useState<StemWaveform | "error" | null>(null);

  useEffect(() => {
    let live = true;
    setWave(null);
    stemWaveform(path).then(
      (w) => live && setWave(w),
      () => live && setWave("error"),
    );
    return () => {
      live = false;
    };
  }, [path]);

  if (wave === "error") return <span className="text-sm text-muted">Wellenform nicht verfügbar</span>;
  return (
    <>
      <div aria-hidden="true" className="relative h-8 min-w-24 flex-1 overflow-hidden">
        {wave && (
          <svg viewBox={`0 0 ${Math.max(wave.peaks.length - 1, 1)} ${HEIGHT}`} preserveAspectRatio="none" className="size-full">
            <path d={peaksPath(wave.peaks, HEIGHT)} fill={`var(--stem-${stemOf(path)}, var(--stem-residual))`} />
          </svg>
        )}
        {position !== null && (
          <div className="absolute inset-0 transition-transform duration-300 ease-linear motion-reduce:transition-none" style={{ transform: `translateX(${position * 100}%)` }}>
            <div className="h-full w-px bg-fg" />
          </div>
        )}
      </div>
      {wave && <span className="num shrink-0 text-sm text-muted">{clock(wave.duration_s)}</span>}
    </>
  );
}
