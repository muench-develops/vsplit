import { ArrowClockwise, DownloadSimple, Eye, FolderOpen, LockSimple, Pause, Play, Plus, Queue, Stop, UploadSimple, Warning, Waveform, X } from "@phosphor-icons/react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { sendNotification } from "@tauri-apps/plugin-notification";
import { useEffect, useRef, useState } from "react";
import { PastRuns, type OpenedRun } from "./PastRuns";
import { runMeta } from "./runs";
import { audioExtensions, cancelSeparation, checkInput, downloadModel, estimate, inspectFile, listDevices, listPipelines, recommendPreset, listModels, openFolder, pauseJob, resumeJob, retryFailed, runPipeline, preview as separatePreview, separate, separateAll, type BatchItem, type Device, type ErrorReport, type Existing, type FileInfo, type PipelineEntry, type Progress, type SeparateAllArgs } from "./api";
import { clock, estimateLabel } from "./estimate";
import { Combine } from "./Combine";
import { StemMonitor } from "./StemMonitor";
import type { Heard } from "./monitor";
import { ExportAs } from "./ExportAs";
import { NullTest } from "./NullTest";
import { partialRun } from "./nulling";
import { EXPORT_FORMATS } from "./exporting";
import { StemBands } from "./StemBands";
import { ModelBenchmark } from "./ModelBenchmark";
import { ModelImport } from "./ModelImport";
import { offersImport } from "./importing";
import { ModelEnsemble } from "./ModelEnsemble";
import { PipelineChoice } from "./PipelineChoice";
import { outputKind, pipelineMissing, stageLabel } from "./pipelines";
import { ensembleArg, type Member } from "./ensemble";
import { StemBleed } from "./StemBleed";
import { StemClicks } from "./StemClicks";
import { StemOctaves } from "./StemOctaves";
import { StemActivity } from "./StemActivity";
import { StemLoudness } from "./StemLoudness";
import { StemReference } from "./StemReference";
import { StemRegions } from "./StemRegions";
import { StemTrim } from "./StemTrim";
import { StemFade } from "./StemFade";
import { StemInvert } from "./StemInvert";
import { StemMono } from "./StemMono";
import { StemChannels } from "./StemChannels";
import { StemDc } from "./StemDc";
import { StemNormalize } from "./StemNormalize";
import { SystemReport } from "./SystemReport";
import { NamingField } from "./NamingField";
import { NAMING_KEY, loadNaming } from "./naming";
import { NOTIFY_KEY, batchNotice, jobNotice, loadNotify, shouldNotify } from "./notify";
import { StemOffset } from "./StemOffset";
import { StemAlign } from "./StemAlign";
import { StemPhase } from "./StemPhase";
import { SourceMidSide } from "./SourceMidSide";
import { SourceTempo } from "./SourceTempo";
import { StemWave } from "./StemWave";
import { clipNote, stemLevelLabel } from "./mixing";
import { inputNotes } from "./source";
import { EXISTING, QUALITY, SKIP_SILENT, WIENER, wienerBlocked, bandLimits, TARGET_LUFS, applyBatch, batchProgress, batchStatus, cancelLabel, commercialNote, deviceOptions, doneTitle, failedJob, isAudio, jobLabel, mergeBatch, pauseLabel, phaseLabel, qualityHint, remainingSeconds, retryLabel, runningTitle, separateAllBlocker, type Band, type BatchProgress, type Job } from "./job";
import { PURPOSES, addFiles, chooseStem, downloadState, fromRecommendation, modelBadges, offeredStems, selectModel, startBlocker, type Badge, type Model, type Selection } from "./selection";

type Detail = FileInfo | { error: ErrorReport };
/** A running download (`percent` stays `null` without a size from the server) or its error. */
type Download = { percent: number | null } | { error: ErrorReport };

const FORMATS = [{ value: "", label: "Wie die Quelle" }, ...EXPORT_FORMATS];

const STEPS = ["Datei", "Auswahl", "Trennen", "Ergebnis"];
const TONE: Record<Badge["tone"], string> = {
  success: "border-success text-success",
  muted: "border-control text-muted",
  warning: "border-warning text-warning",
};

const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;
/** Folder of `path`, with its trailing separator so a drive root stays a root. */
const folderOf = (path: string) => path.slice(0, Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
const capitalize = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

export default function App() {
  const [models, setModels] = useState<Model[]>([]);
  const [offline, setOffline] = useState(false);
  const [downloads, setDownloads] = useState<Record<string, Download>>({});
  const [accepted, setAccepted] = useState<Record<string, boolean>>({});
  const [selection, setSelection] = useState<Selection>({ model: null, stems: [] });
  const [extensions, setExtensions] = useState<string[]>([]);
  const [queue, setQueue] = useState<string[]>([]);
  const [details, setDetails] = useState<Record<string, Detail>>({});
  const [sourceNotes, setSourceNotes] = useState<Record<string, string[]>>({});
  const [current, setCurrent] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [mixPreset, setMixPreset] = useState<Heard | null>(null);
  const [dragging, setDragging] = useState(false);
  const [format, setFormat] = useState("");
  const [existing, setExisting] = useState<Existing>(EXISTING[0].value);
  const [devices, setDevices] = useState<Device[]>(["cpu"]);
  const [device, setDevice] = useState<Device>("cpu");
  const [targetLufs, setTargetLufs] = useState<number | null>(null);
  const [quality, setQuality] = useState(QUALITY[0]);
  const [skipSilent, setSkipSilent] = useState(SKIP_SILENT.default);
  const [wiener, setWiener] = useState(WIENER[0].value);
  const [naming, setNaming] = useState(() => loadNaming(localStorage));
  const [notify, setNotify] = useState(() => loadNotify(localStorage));
  const [bands, setBands] = useState<Record<string, Band>>({});
  const [members, setMembers] = useState<Member[] | null>(null);
  const [pipelines, setPipelines] = useState<PipelineEntry[]>([]);
  const [pipelineId, setPipelineId] = useState<string | null>(null);
  const [ownPipeline, setOwnPipeline] = useState<PipelineEntry | null>(null);
  const [outDir, setOutDir] = useState<string | null>(null);
  const [opened, setOpened] = useState<OpenedRun | null>(null);
  const [jobs, setJobs] = useState<Record<string, Job>>({});
  const [batch, setBatch] = useState<(BatchProgress & { folder: string }) | null>(null);
  // Settings and entries of the last batch, so a retry runs the failed files the same way.
  const lastBatch = useRef<{ args: SeparateAllArgs; partial: boolean; models: string[]; items: BatchItem[] } | null>(null);
  const jobRef = useRef<HTMLElement>(null);
  const audioRef = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState<string | null>(null);
  const [position, setPosition] = useState(0);
  const [now, setNow] = useState(Date.now());
  const [estimated, setEstimated] = useState<string | null>(null);
  // Bumped by each speed measurement, so the estimate picks up the new real-time factor.
  const [measurements, setMeasurements] = useState(0);

  useEffect(() => {
    listModels().then(({ default: id, models, offline }) => {
      setModels(models);
      setOffline(offline);
      const model = models.find((m) => m.id === id);
      if (model) setSelection(selectModel(model, []));
    });
    audioExtensions().then(setExtensions);
    listDevices().then(setDevices);
  }, []);

  // What a pipeline lacks changes with every installed model.
  useEffect(() => {
    listPipelines().then(setPipelines);
  }, [models]);

  const add = (paths: string[]) => {
    const result = addFiles(queue, paths, extensions);
    const fresh = result.queue.filter((p) => !queue.includes(p));
    setQueue(result.queue);
    setNotice(result.rejected.length ? `Nicht unterstützt: ${result.rejected.map(baseName).join(", ")}` : null);
    if (current === null && fresh[0]) setCurrent(fresh[0]);
    for (const path of fresh) {
      inspectFile(path).then(
        (info) => {
          setDetails((d) => ({ ...d, [path]: info }));
          // A failed check only loses the hint; inspect_file already reported unreadable files.
          checkInput(path).then((check) => setSourceNotes((n) => ({ ...n, [path]: inputNotes(check) })), () => {});
        },
        (error: ErrorReport) => setDetails((d) => ({ ...d, [path]: { error } })),
      );
    }
  };

  const pickFiles = async () => {
    const paths = await open({ multiple: true, filters: [{ name: "Audio", extensions }] });
    if (paths) add(paths);
  };

  const pickFolder = async () => {
    const folder = await open({ directory: true });
    if (folder) setOutDir(folder);
  };

  const model = models.find((m) => m.id === selection.model);
  // Filters act on the model's own stems; aliases and the residual are derived from them.
  const bandStems = model ? model.stems.filter((s) => s !== "residual" && selection.stems.includes(s)) : [];
  const ensemble = selection.model ? ensembleArg(selection.model, members) : [];
  /** Models a separation with the current choice runs, for the license note of its result. */
  const runModels = ensemble.length ? ensemble.map((m) => m.model) : selection.model ? [selection.model] : [];
  const wienerOff = wienerBlocked(model);
  // A disabled field sends nothing, like an HTML form; a waveform model would reject it.
  const wienerIterations = wienerOff ? 0 : wiener;
  const detail = current ? details[current] : undefined;
  const job = current ? jobs[current] : undefined;
  const running = job?.state === "running";
  const cancelText = job && cancelLabel(job.state, batch?.running ?? false);
  const paused = job?.state === "running" && !!job.paused;
  const pauseText = job && pauseLabel(job.state, batch?.running ?? false, paused);
  const choices = ownPipeline ? [...pipelines, ownPipeline] : pipelines;
  const pipeline = choices.find((p) => p.id === pipelineId && pipelineMissing(p, models) === null);
  const multiStage = pipelineId !== null;
  const blocker = running || batch?.running ? "Die Trennung läuft." : multiStage ? (pipeline ? null : "Keine mehrstufige Pipeline ist startbereit.") : startBlocker(model, selection.stems);
  const ready = queue.filter((p) => details[p] && "name" in details[p]);
  const busy = Object.values(jobs).some((j) => j.state === "running" || j.state === "queued");
  const allBlocker = multiStage ? "Mehrstufig trennt nur die gewählte Datei, ohne Vorschau." : separateAllBlocker(ready.length, busy ? "Die Trennung läuft." : startBlocker(model, selection.stems));
  const allHint =
    allBlocker && allBlocker !== blocker
      ? allBlocker
      : existing === "overwrite"
        ? "„Alle trennen“ überschreibt nie: vorhandene Stems werden als Fehler gemeldet."
        : null;

  // The previous line stays until the new one arrives, so the buttons do not jump; a stale
  // answer is dropped and a failed estimate never blocks the start.
  useEffect(() => {
    if (!current || !detail || !("name" in detail) || !selection.model || selection.stems.length === 0) {
      setEstimated(null);
      return;
    }
    let stale = false;
    estimate({ input: current, model: selection.model, stems: selection.stems, format: format || null, device, overlap: quality.overlap, shifts: quality.shifts, ensemble }).then(
      (e) => !stale && setEstimated(estimateLabel(e, format === "flac")),
      (e: ErrorReport) => !stale && setEstimated(`Keine Schätzung: ${e.message}`),
    );
    return () => {
      stale = true;
    };
  }, [current, detail, selection.model, selection.stems, format, device, quality, members, measurements]);

  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [running]);

  const stopPreview = () => {
    audioRef.current?.pause();
    setPlaying(null);
  };

  // One stem at a time, never autoplay; leaving the file or rerunning stops it.
  useEffect(stopPreview, [current]);

  const togglePreview = (path: string) => (playing === path ? stopPreview() : previewFrom(path, 0));

  const previewFrom = (path: string, at: number) => {
    const audio = audioRef.current;
    if (!audio) return;
    audio.src = convertFileSrc(path);
    audio.currentTime = at;
    setPosition(0);
    setPlaying(path);
    audio.play().catch((e) => {
      setPlaying(null);
      setNotice(`${baseName(path)} lässt sich nicht abspielen: ${e}`);
    });
  };

  /** "" keeps model and stems; an error is shown next to the choice instead of changing it. */
  const choosePurpose = (purpose: string) => {
    const manual = { model: selection.model, stems: selection.stems };
    if (!purpose) return setSelection(manual);
    recommendPreset(purpose)
      .then((r) => setSelection(fromRecommendation(r)))
      .catch((e: ErrorReport) => setSelection({ ...manual, reason: `${e.message} ${e.hint}` }));
  };

  const download = (m: Model) => {
    const setDownload = (d: Download) => setDownloads((all) => ({ ...all, [m.id]: d }));
    setDownload({ percent: null });
    // Progress that arrives after the result must not turn the download back to running.
    const onProgress = (percent: number) =>
      setDownloads((all) => {
        const d = all[m.id];
        return d && "percent" in d ? { ...all, [m.id]: { percent } } : all;
      });
    downloadModel(m.id, accepted[m.id] ?? false, onProgress).then(
      () => {
        setDownloads(({ [m.id]: _, ...rest }) => rest);
        setModels((all) => all.map((x) => (x.id === m.id ? { ...x, installed: true } : x)));
      },
      (error: ErrorReport) => setDownload({ error }),
    );
  };

  const cancel = () => {
    if (batch?.running) cancelSeparation(batch.folder);
    else if (current && running) cancelSeparation(current);
  };

  const togglePause = () => {
    if (!current || !running) return;
    const input = current;
    (paused ? resumeJob : pauseJob)(input).then(() =>
      setJobs((all) => {
        const j = all[input];
        return j?.state === "running" ? { ...all, [input]: { ...j, paused: !paused } } : all;
      }),
    );
  };

  /** A system notification with `text`, only when switched on and the window has no focus. */
  const announce = (text: string | null) => {
    if (text && shouldNotify(loadNotify(localStorage), document.hasFocus())) sendNotification({ title: "vsplit", body: text });
  };

  /** `preview`: only the loudest 30 s into the preview sub-folder, with all stems of the model. */
  const start = (preview = false) => {
    if (!current || !model || !detail || "error" in detail || blocker) return;
    const input = current;
    const folder = outDir ?? folderOf(input);
    const setJob = (j: Job) => setJobs((all) => ({ ...all, [input]: j }));
    stopPreview();
    setNow(Date.now());
    setJob({ state: "running", percent: 0, startedAt: Date.now(), preview });
    requestAnimationFrame(() => jobRef.current?.focus());
    // Progress that arrives after the result must not turn the job back to running.
    const onProgress = ({ percent, phase, stage }: Progress) =>
      setJobs((all) => {
        const j = all[input];
        return j?.state === "running" ? { ...all, [input]: { ...j, percent, phase, stage } } : all;
      });
    const run = pipeline
      ? runPipeline({ input, pipeline: pipeline.pipeline, format: format || null, out_dir: folder, overwrite: existing === "overwrite" }, onProgress)
      : preview
      ? separatePreview({ input, model: model.id, out_dir: folder, device, target_lufs: targetLufs, overlap: quality.overlap, wiener_iterations: wienerIterations }, onProgress)
      : separate({ input, model: model.id, stems: selection.stems, format: format || null, out_dir: folder, existing, device, target_lufs: targetLufs, overlap: quality.overlap, shifts: quality.shifts, skip_silent: skipSilent, band_limits: bandLimits(bandStems, bands), ensemble, wiener_iterations: wienerIterations, naming }, onProgress);
    const finish = (j: Job) => {
      setJob(j);
      announce(jobNotice(j, input));
    };
    run.then(
      (result) => finish({ state: "done", result, folder, preview, partial: !pipeline && partialRun(model, selection.stems), models: preview ? [model.id] : runModels }),
      (error: ErrorReport) => finish(failedJob(error)),
    );
  };

  /** Runs `args.inputs` through `call`; `before` holds every entry of the batch as it was. */
  const runBatch = (call: typeof separateAll, args: SeparateAllArgs, partial: boolean, models: string[], before: BatchItem[]) => {
    // Updates that arrive after the result must not turn finished files back to running.
    let over = false;
    const update = (items: BatchItem[], running: boolean) => {
      const all = mergeBatch(before, items);
      lastBatch.current = { args, partial, models, items: all };
      setJobs((jobs) => applyBatch(jobs, items, args.out_dir, Date.now(), partial, models));
      setBatch({ ...batchProgress(all), running, folder: args.out_dir });
      return all;
    };
    stopPreview();
    setNow(Date.now());
    requestAnimationFrame(() => jobRef.current?.focus());
    update(args.inputs.map((input) => ({ input, state: "pending", percent: 0 })), true);
    call(args, (items) => {
      if (!over) update(items, true);
    }).then(
      (items) => {
        over = true;
        // An empty retry restarted nothing; the entries stay as they were.
        announce(batchNotice(update(items.length ? items : before.filter((i) => args.inputs.includes(i.input)), false)));
      },
      (error: ErrorReport) => {
        over = true;
        announce(batchNotice(update(args.inputs.map((input) => ({ input, state: "failed", percent: 0, error })), false)));
      },
    );
  };

  /** Every ready file through the core batch, one after another, into one folder. */
  const startAll = () => {
    if (!model || allBlocker) return;
    const inputs = ready;
    const args = { inputs, model: model.id, stems: selection.stems, format: format || null, out_dir: outDir ?? folderOf(inputs[0]), existing, device, target_lufs: targetLufs, overlap: quality.overlap, shifts: quality.shifts, skip_silent: skipSilent, band_limits: bandLimits(bandStems, bands), ensemble, wiener_iterations: wienerIterations, naming };
    runBatch(separateAll, args, partialRun(model, selection.stems), runModels, inputs.map((input) => ({ input, state: "pending", percent: 0 })));
  };

  /** The failed files of the last batch again, with its settings; done files are not redone. */
  const retryAll = () => {
    const last = lastBatch.current;
    if (!last || busy) return;
    const inputs = last.items.filter((i) => i.state === "failed").map((i) => i.input);
    runBatch(retryFailed, { ...last.args, inputs }, last.partial, last.models, last.items);
  };
  const retryText = batch && retryLabel(batch);

  // Listeners registered once call the latest closures.
  const latest = useRef({ add, pickFiles, start });
  latest.current = { add, pickFiles, start };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key.toLowerCase() === "o") {
        e.preventDefault();
        latest.current.pickFiles();
      }
      if (e.ctrlKey && e.key === "Enter") {
        e.preventDefault();
        latest.current.start();
      }
    };
    window.addEventListener("keydown", onKey);
    const unlisten = getCurrentWebview().onDragDropEvent(({ payload }) => {
      setDragging(payload.type === "enter" || payload.type === "over");
      if (payload.type === "drop") latest.current.add(payload.paths);
    });
    return () => {
      window.removeEventListener("keydown", onKey);
      unlisten.then((stop) => stop());
    };
  }, []);

  const activeStep = !current ? 0 : job?.state === "done" ? 3 : job ? 2 : 1;

  return (
    <div className="grid h-screen grid-cols-[240px_1fr] grid-rows-[48px_1fr_32px]">
      <header className="col-span-2 flex items-center gap-6 border-b border-line px-4">
        <span className="flex items-center gap-2 font-bold">
          <Waveform size={18} aria-hidden="true" />
          vsplit
        </span>
        <ol aria-label="Ablauf" className="flex gap-4 text-sm text-muted">
          {STEPS.map((step, i) => (
            <li key={step} aria-current={i === activeStep ? "step" : undefined} className="aria-[current]:font-semibold aria-[current]:text-fg">
              {i + 1} {step}
            </li>
          ))}
        </ol>
        <SystemReport outDir={outDir} />
      </header>

      <nav aria-label="Warteschlange" className="overflow-y-auto border-r border-line p-3">
        <div className="mb-2 flex items-center justify-between">
          <h2 className="text-sm font-semibold">Warteschlange</h2>
          <button type="button" className="btn w-9 justify-center px-0" aria-label="Dateien hinzufügen" onClick={pickFiles}>
            <Plus size={18} aria-hidden="true" />
          </button>
        </div>
        {queue.length === 0 && <p className="text-sm text-muted">Noch keine Dateien.</p>}
        <ul className="flex flex-col gap-1">
          {queue.map((path) => {
            const d = details[path];
            const j = jobs[path];
            return (
              <li key={path}>
                <button
                  type="button"
                  aria-current={path === current ? "true" : undefined}
                  onClick={() => setCurrent(path)}
                  className="flex w-full cursor-pointer flex-col rounded-sm border-l-2 border-transparent px-2 py-1 text-left hover:bg-raised aria-[current]:border-accent aria-[current]:bg-raised"
                >
                  <span className="truncate text-sm">{baseName(path)}</span>
                  <span className="num text-xs text-muted">
                    {!d ? "wird geprüft …" : "error" in d || j?.state === "failed" ? <span className="text-danger-text">Fehler</span> : j ? jobLabel(j) : `bereit · ${d.duration_s === null ? "–" : clock(d.duration_s)}`}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
        {retryText && (
          <button type="button" className="btn mt-3 w-full justify-center" disabled={busy} onClick={retryAll}>
            <ArrowClockwise size={18} aria-hidden="true" />
            {retryText}
          </button>
        )}
        <PastRuns
          opened={opened?.run.sidecar ?? null}
          onOpen={(run) => {
            stopPreview();
            setOpened(run);
          }}
        />
      </nav>

      <main className="overflow-y-auto p-6">
        {notice && (
          <p role="status" className="mb-4 rounded-md border-l-4 border-warning bg-surface p-3 text-sm">
            {notice}
          </p>
        )}
        {opened && (
          <section aria-labelledby="run-title" className="mb-6 flex flex-col gap-3 rounded-md border border-line bg-surface p-4">
            <div className="flex items-start justify-between gap-2">
              <div>
                <h2 id="run-title" className="break-all font-semibold">
                  Früherer Lauf: {opened.run.source}
                </h2>
                <p className="num text-sm text-muted">{runMeta(opened.run)}</p>
              </div>
              <button
                type="button"
                className="btn w-9 justify-center px-0"
                aria-label="Früheren Lauf schließen"
                onClick={() => {
                  stopPreview();
                  setOpened(null);
                }}
              >
                <X size={18} aria-hidden="true" />
              </button>
            </div>
            {opened.files.length === 0 ? (
              <p className="text-sm text-muted">Keine Stem-Datei dieses Laufs ist mehr vorhanden.</p>
            ) : (
              <ul className="flex flex-col gap-1">
                {opened.files.map((path) => (
                  <li key={path} className="flex min-h-9 flex-wrap items-center gap-2">
                    <button type="button" className="btn w-9 justify-center px-0" aria-label={`Vorhören: ${baseName(path)}`} aria-pressed={playing === path} onClick={() => togglePreview(path)}>
                      {playing === path ? <Pause size={18} aria-hidden="true" /> : <Play size={18} aria-hidden="true" />}
                    </button>
                    <span className="break-all font-mono text-sm">{baseName(path)}</span>
                    <StemWave path={path} position={playing === path ? position : null} clock={clock} />
                  </li>
                ))}
              </ul>
            )}
            <button type="button" className="btn self-start" onClick={() => openFolder(folderOf(opened.run.sidecar)).catch((e) => setNotice(`Ordner lässt sich nicht öffnen: ${e}`))}>
              <FolderOpen size={18} aria-hidden="true" />
              Ordner öffnen
            </button>
          </section>
        )}
        {!current && !opened && (
          <section
            aria-label="Audiodatei ablegen"
            className={`flex h-full flex-col items-center justify-center gap-4 rounded-lg border-2 border-dashed p-8 text-center ${dragging ? "border-accent bg-raised" : "border-control"}`}
          >
            <UploadSimple size={40} aria-hidden="true" className="text-muted" />
            <h1 className="text-xl font-semibold">Audiodatei hier ablegen</h1>
            <p className="text-sm text-muted">{extensions.map((e) => e.toUpperCase()).join(", ")}</p>
            <button type="button" className="btn btn-primary" onClick={pickFiles}>
              <FolderOpen size={18} aria-hidden="true" />
              Datei wählen …
            </button>
            <p className="text-sm text-muted">
              <span className="kbd">Strg</span> + <span className="kbd">O</span> öffnet die Dateiauswahl
            </p>
          </section>
        )}
        {detail && "error" in detail && (
          <div role="alert" className="rounded-md border-l-4 border-danger-text bg-surface p-4">
            <p className="font-semibold">{detail.error.message}</p>
            <p className="text-sm text-muted">
              {detail.error.hint} <span className="font-mono">({detail.error.code})</span>
            </p>
          </div>
        )}
        {detail && "name" in detail && (
          <div className="flex flex-col gap-6">
            <div className="rounded-md border border-line bg-surface p-4">
              <strong>{detail.name}</strong>
              <span className="num ml-3 text-sm text-muted">{detail.duration_s === null ? "Länge unbekannt" : clock(detail.duration_s)}</span>
              <div role="status">
                {sourceNotes[detail.path]?.map((note) => (
                  <p key={note} className="mt-2 flex items-start gap-2 text-sm">
                    <Warning size={18} className="shrink-0 text-warning" aria-hidden="true" />
                    {note}
                  </p>
                ))}
              </div>
              <SourceTempo key={detail.path} path={detail.path} />
              <SourceMidSide key={`ms:${detail.path}`} path={detail.path} outDir={outDir ?? folderOf(detail.path)} playing={playing} onToggle={togglePreview} />
            </div>
            <div className="flex flex-col gap-1">
              <label className="flex flex-col gap-1 self-start font-semibold">
                Zweck
                <select className="btn cursor-pointer font-normal" value={selection.purpose ?? ""} aria-describedby="purpose-reason" onChange={(e) => choosePurpose(e.target.value)}>
                  {PURPOSES.map((p) => (
                    <option key={p.value} value={p.value}>
                      {p.label}
                    </option>
                  ))}
                </select>
              </label>
              <p id="purpose-reason" className="text-sm text-muted">
                {selection.reason ?? "Wählt Modell und Stems passend zum Zweck; eigene Änderungen setzen ihn auf „Selbst wählen“ zurück."}
              </p>
            </div>
            <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
              <fieldset className="flex flex-col gap-2">
                <legend className="mb-2 font-semibold">Modell</legend>
                {models.map((m) => {
                  const dl = downloads[m.id];
                  const state = downloadState(m, offline, accepted[m.id] ?? false);
                  const licenseBox = m.requires_license_acceptance && (
                    <label className="flex cursor-pointer items-center gap-2 text-sm">
                      <input type="checkbox" className="accent-[var(--accent)]" checked={accepted[m.id] ?? false} onChange={(e) => setAccepted({ ...accepted, [m.id]: e.target.checked })} />
                      Lizenz {m.license} gelesen und akzeptiert
                    </label>
                  );
                  const markInstalled = () => setModels((all) => all.map((x) => (x.id === m.id ? { ...x, installed: true } : x)));
                  return (
                    <div key={m.id} className="flex flex-col rounded-md border border-line bg-surface has-[:checked]:border-accent">
                      <label className="flex cursor-pointer gap-3 rounded-md p-3 hover:bg-raised">
                        <input type="radio" name="model" className="mt-1 accent-[var(--accent)]" checked={m.id === selection.model} onChange={() => setSelection(selectModel(m, selection.stems))} />
                        <span className="flex flex-1 flex-col">
                          <span className="flex flex-wrap items-center gap-2">
                            <span className="font-medium">{m.name}</span>
                            {modelBadges(m).map((b) => (
                              <span key={b.label} className={`rounded-full border px-2 text-xs ${TONE[b.tone]}`}>
                                {b.label}
                              </span>
                            ))}
                          </span>
                          <span className="text-sm text-muted">
                            {m.stems.map(capitalize).join(", ")} · Lizenz {m.license}
                            {m.license_note && ` · ${m.license_note}`}
                          </span>
                        </span>
                      </label>
                      {m.installed && <ModelBenchmark model={m.id} name={m.name} device={device} onMeasured={() => setMeasurements((n) => n + 1)} />}
                      {state.kind === "import" && (
                        <div className="flex flex-col gap-2 px-3 pb-3 pl-10">
                          <p className="text-sm text-muted">{state.hint}</p>
                          {licenseBox}
                        </div>
                      )}
                      {(state.kind === "ready" || state.kind === "blocked") && (
                        <div className="flex flex-col gap-2 px-3 pb-3 pl-10">
                          {licenseBox}
                          {dl && "percent" in dl ? (
                            <div role="progressbar" aria-label={`Download ${m.name}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={dl.percent ?? undefined} className="h-2 overflow-hidden rounded-full bg-raised">
                              <div className="h-full origin-left bg-accent" style={{ transform: `scaleX(${(dl.percent ?? 0) / 100})` }} />
                            </div>
                          ) : (
                            <button type="button" className="btn self-start" disabled={state.kind === "blocked"} aria-describedby={`download-${m.id}`} onClick={() => download(m)}>
                              <DownloadSimple size={18} aria-hidden="true" />
                              Herunterladen
                            </button>
                          )}
                          <p id={`download-${m.id}`} className="num text-sm text-muted">
                            {state.kind === "blocked" ? state.reason : dl && "percent" in dl ? `Lädt … ${dl.percent === null ? "" : `${dl.percent} %`}` : "Download über HTTPS mit SHA-256-Prüfung"}
                          </p>
                          {dl && "error" in dl && (
                            <div role="alert" className="border-l-4 border-danger-text pl-3 text-sm">
                              <p className="font-semibold">Download fehlgeschlagen: {dl.error.message}</p>
                              <p className="text-muted">
                                {dl.error.hint} <span className="font-mono">({dl.error.code})</span>
                              </p>
                            </div>
                          )}
                        </div>
                      )}
                      {(m.import_hint || offersImport(m, dl && "error" in dl ? dl.error : undefined)) && (
                        <ModelImport model={m.id} name={m.name} installed={m.installed} licenseAccepted={accepted[m.id] ?? false} onImported={markInstalled} />
                      )}
                    </div>
                  );
                })}
              </fieldset>
              {model && (
                <fieldset>
                  <legend className="mb-2 font-semibold">Stems</legend>
                  <div className="flex flex-wrap gap-2">
                    {offeredStems(model).map((stem) => (
                      <label key={stem} className="flex cursor-pointer items-center gap-2 rounded-full border border-control px-3 py-1 hover:bg-raised has-[:checked]:bg-raised">
                        <input type="checkbox" className="accent-[var(--accent)]" checked={selection.stems.includes(stem)} onChange={() => setSelection(chooseStem(model, selection, stem))} />
                        <span aria-hidden="true" className="size-3 rounded-full" style={{ background: `var(--stem-${stem}, var(--stem-residual))` }} />
                        {capitalize(stem)}
                      </label>
                    ))}
                  </div>
                  <StemBands stems={bandStems} chosen={selection.stems} bands={bands} onChange={setBands} />
                  <ModelEnsemble models={models} chosen={selection.model} members={members} onChange={setMembers} />
                </fieldset>
              )}
              <PipelineChoice pipelines={choices} models={models} chosen={pipelineId} onChange={setPipelineId} onLoad={setOwnPipeline} />
            </div>
            <fieldset className="flex flex-wrap items-end gap-4">
              <legend className="mb-2 font-semibold">Ausgabe</legend>
              <label className="flex flex-col gap-1 text-sm">
                Format
                <select className="btn cursor-pointer" value={format} onChange={(e) => setFormat(e.target.value)}>
                  {FORMATS.map((f) => (
                    <option key={f.value} value={f.value}>
                      {f.label}
                    </option>
                  ))}
                </select>
              </label>
              <label className="flex flex-col gap-1 text-sm">
                Vorhandene Dateien
                <select className="btn cursor-pointer" value={existing} onChange={(e) => setExisting(e.target.value as Existing)}>
                  {EXISTING.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              </label>
              <label className="flex flex-col gap-1 text-sm">
                Lautheit angleichen
                <select className="btn cursor-pointer" value={targetLufs ?? ""} onChange={(e) => setTargetLufs(e.target.value ? Number(e.target.value) : null)}>
                  {TARGET_LUFS.map((t) => (
                    <option key={t.label} value={t.value ?? ""}>
                      {t.label}
                    </option>
                  ))}
                </select>
              </label>
              <div className="flex min-w-0 flex-col gap-1 text-sm">
                <span>Zielordner: <span className="break-all font-mono">{outDir ?? "neben der Quelldatei"}</span></span>
                <button type="button" className="btn self-start" onClick={pickFolder}>
                  <FolderOpen size={18} aria-hidden="true" />
                  Zielordner wählen …
                </button>
              </div>
              <div className="flex flex-col gap-1 text-sm">
                <label htmlFor="quality">Qualität</label>
                <select id="quality" className="btn cursor-pointer" value={quality.value} aria-describedby="quality-hint" onChange={(e) => setQuality(QUALITY.find((q) => q.value === e.target.value) ?? QUALITY[0])}>
                  {QUALITY.map((q) => (
                    <option key={q.value} value={q.value}>
                      {q.label}
                    </option>
                  ))}
                </select>
                <span id="quality-hint" className="text-muted">
                  {qualityHint(quality)}
                </span>
              </div>
              <div className="flex flex-col gap-1 text-sm">
                <label htmlFor="wiener">Nachbearbeitung (Wiener-Filter)</label>
                <select id="wiener" className="btn cursor-pointer" value={wienerIterations} disabled={wienerOff !== null} aria-describedby={wienerOff ? "wiener-hint" : undefined} onChange={(e) => setWiener(Number(e.target.value))}>
                  {WIENER.map((w) => (
                    <option key={w.value} value={w.value}>
                      {w.label}
                    </option>
                  ))}
                </select>
                {wienerOff && (
                  <span id="wiener-hint" className="text-muted">
                    {wienerOff}
                  </span>
                )}
              </div>
              <label className="flex cursor-pointer items-center gap-2 self-center text-sm">
                <input type="checkbox" className="accent-[var(--accent)]" checked={skipSilent} onChange={(e) => setSkipSilent(e.target.checked)} />
                {SKIP_SILENT.label}
              </label>
              <label className="flex cursor-pointer items-center gap-2 self-center text-sm">
                <input
                  type="checkbox"
                  className="accent-[var(--accent)]"
                  checked={notify}
                  onChange={(e) => {
                    setNotify(e.target.checked);
                    localStorage.setItem(NOTIFY_KEY, e.target.checked ? "on" : "off");
                  }}
                />
                Benachrichtigen, wenn fertig
              </label>
              <NamingField
                naming={naming}
                input={current}
                stem={selection.stems[0]}
                format={format}
                onChange={(value) => {
                  setNaming(value);
                  localStorage.setItem(NAMING_KEY, value);
                }}
              />
              <label className="flex flex-col gap-1 text-sm">
                Gerät
                <select className="btn cursor-pointer" value={device} onChange={(e) => setDevice(e.target.value as Device)}>
                  {deviceOptions(devices).map((d) => (
                    <option key={d.value} value={d.value}>
                      {d.label}
                    </option>
                  ))}
                </select>
              </label>
            </fieldset>
            <div className="flex flex-col items-end gap-1">
              <div className="flex flex-wrap justify-end gap-2">
                <p className="num self-center text-sm text-muted empty:hidden" aria-live="polite">
                  {estimated}
                </p>
                <button type="button" className="btn" disabled={allBlocker !== null} aria-describedby={allHint ? "all-hint" : "start-hint"} onClick={startAll}>
                  <Queue size={18} aria-hidden="true" />
                  Alle trennen ({ready.length})
                </button>
                <button type="button" className="btn" disabled={blocker !== null || multiStage} aria-describedby={multiStage ? "all-hint" : "start-hint"} onClick={() => start(true)}>
                  <Eye size={18} aria-hidden="true" />
                  Vorschau 30 s
                </button>
                <button type="button" className="btn btn-primary" disabled={blocker !== null} aria-describedby="start-hint" onClick={() => start()}>
                  <Play size={18} aria-hidden="true" />
                  Trennen starten
                </button>
              </div>
              <p id="start-hint" className="text-sm text-muted">
                {blocker ?? (
                  <>
                    <span className="kbd">Strg</span> + <span className="kbd">Enter</span>
                  </>
                )}
              </p>
              {allHint && (
                <p id="all-hint" className="text-sm text-muted">
                  {allHint}
                </p>
              )}
            </div>
            {job && (
              <section
                ref={jobRef}
                tabIndex={-1}
                aria-labelledby="job-title"
                onKeyDown={(e) => {
                  if (e.key === "Escape") cancel();
                }}
                className="flex flex-col gap-3 rounded-md border border-line bg-surface p-4">
                {job.state === "queued" && (
                  <h2 id="job-title" role="status" className="font-semibold">
                    Wartet im Stapel …
                  </h2>
                )}
                {job.state === "running" && (
                  <>
                    <h2 id="job-title" className="font-semibold">
                      {runningTitle(job.preview)}
                    </h2>
                    <p aria-hidden="true" className="num text-[40px] font-semibold leading-none">
                      {job.percent} %
                    </p>
                    <div role="progressbar" aria-labelledby="job-title" aria-valuemin={0} aria-valuemax={100} aria-valuenow={job.percent} className="h-2 overflow-hidden rounded-full bg-raised">
                      <div className="h-full origin-left bg-accent" style={{ transform: `scaleX(${job.percent / 100})` }} />
                    </div>
                    <p role="status" aria-live="polite" className="num min-h-5 text-sm">
                      {job.paused ? "Pausiert" : [stageLabel(job.stage), phaseLabel(job.phase)].filter(Boolean).join(" · ")}
                    </p>
                    <p className="num text-sm text-muted">
                      {(() => {
                        const elapsed = Math.max(0, (now - job.startedAt) / 1000);
                        const rest = remainingSeconds(elapsed, job.percent);
                        return `Vergangen ${clock(elapsed)} · ${rest === null ? "Restzeit wird geschätzt …" : `noch etwa ${clock(rest)}`}`;
                      })()}
                    </p>
                  </>
                )}
                {cancelText && (
                  <>
                    <div className="flex gap-2">
                      {pauseText && (
                        <button type="button" className="btn" aria-label={pauseText} aria-pressed={paused} onClick={togglePause}>
                          {paused ? <Play size={18} aria-hidden="true" /> : <Pause size={18} aria-hidden="true" />}
                          {pauseText}
                        </button>
                      )}
                      <button type="button" className="btn border-danger-text text-danger-text" onClick={cancel}>
                        <Stop size={18} aria-hidden="true" />
                        {cancelText}
                      </button>
                    </div>
                    <p className="text-sm text-muted">
                      <span className="kbd">Esc</span> bricht ab
                    </p>
                  </>
                )}
                {job.state === "done" && (
                  <>
                    <h2 id="job-title" role="status" className="font-semibold">
                      {doneTitle(job.result, job.preview)}
                    </h2>
                    {job.result.fallback && (
                      <p role="status" className="flex items-start gap-2 rounded-md border-l-4 border-warning bg-surface p-3 text-sm">
                        <Warning size={18} className="shrink-0 text-warning" aria-hidden="true" />
                        Lief auf der CPU statt der GPU: {job.result.fallback}
                      </p>
                    )}
                    {(() => {
                      const note = commercialNote(job.result, models.filter((m) => job.models?.includes(m.id)));
                      return (
                        note && (
                          <p role="status" className="flex items-start gap-2 rounded-md border-l-4 border-warning bg-surface p-3 text-sm">
                            <Warning size={18} className="shrink-0 text-warning" aria-hidden="true" />
                            {note}
                          </p>
                        )
                      );
                    })()}
                    <ul className="flex flex-col gap-1">
                      {job.result.outputs.map((path) => {
                        const level = job.result.levels[job.result.outputs.filter((p) => isAudio(p, extensions)).indexOf(path)];
                        const clip = level && clipNote(level);
                        const others = job.result.outputs.filter((p) => p !== path && isAudio(p, extensions));
                        const kind = outputKind(path, job.result);
                        return (
                          <li key={path} className="flex min-h-9 flex-wrap items-center gap-2">
                            {isAudio(path, extensions) && (
                              <button
                                type="button"
                                className="btn w-9 justify-center px-0"
                                aria-label={`Vorhören: ${baseName(path)}`}
                                aria-pressed={playing === path}
                                onClick={() => togglePreview(path)}
                              >
                                {playing === path ? <Pause size={18} aria-hidden="true" /> : <Play size={18} aria-hidden="true" />}
                              </button>
                            )}
                            <span className="break-all font-mono text-sm">{baseName(path)}</span>
                            {kind && <span className="rounded-full border border-control px-2 text-xs">{kind}</span>}
                            {isAudio(path, extensions) && <StemWave path={path} position={playing === path ? position : null} clock={clock} />}
                            {level && <span className="text-sm tabular-nums text-muted">{stemLevelLabel(level)}</span>}
                            {isAudio(path, extensions) && <StemPhase path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && !job.preview && current && <StemOffset source={current} path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && !job.preview && current && <StemAlign source={current} path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemClicks path={path} name={baseName(path)} onSeek={(at) => previewFrom(path, at)} />}
                            {isAudio(path, extensions) && <StemLoudness path={path} name={baseName(path)} onSeek={(at) => previewFrom(path, at)} />}
                            {isAudio(path, extensions) && <StemOctaves path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemActivity path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemRegions path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemTrim path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemFade path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemInvert path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemMono path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemChannels path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemDc path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemNormalize path={path} name={baseName(path)} />}
                            {isAudio(path, extensions) && <StemReference path={path} name={baseName(path)} extensions={extensions} />}
                            {isAudio(path, extensions) && others.length > 0 && (
                              <StemBleed path={path} name={baseName(path)} others={others.map((p) => ({ path: p, name: baseName(p) }))} />
                            )}
                            {clip && (
                              <p className="flex basis-full items-start gap-2 text-sm">
                                <Warning size={18} className="shrink-0 text-warning" aria-hidden="true" />
                                {clip}
                              </p>
                            )}
                          </li>
                        );
                      })}
                    </ul>
                    {job.result.notes.length > 0 && (
                      <ul className="text-sm text-muted">
                        {job.result.notes.map((note) => (
                          <li key={note}>{note}</li>
                        ))}
                      </ul>
                    )}
                    <button type="button" className="btn self-start" onClick={() => openFolder(job.folder).catch((e) => setNotice(`Ordner lässt sich nicht öffnen: ${e}`))}>
                      <FolderOpen size={18} aria-hidden="true" />
                      Ordner öffnen
                    </button>
                    <StemMonitor key={`monitor:${job.result.outputs.join("|")}`} files={job.result.outputs.filter((p) => isAudio(p, extensions))} onPlay={stopPreview} onError={setNotice} onApply={setMixPreset} />
                    <Combine key={`mix:${job.result.outputs.join("|")}`} files={job.result.outputs.filter((p) => isAudio(p, extensions))} preset={mixPreset} onError={setNotice} />
                    {/* A preview holds 30 s only, so it cannot add up to the whole source. */}
                    {!job.preview && current && <NullTest key={`null:${job.result.outputs.join("|")}`} source={current} files={job.result.outputs.filter((p) => isAudio(p, extensions) && !job.result.intermediates?.includes(p))} partial={job.partial ?? false} />}
                    <ExportAs key={job.result.outputs.join("|")} files={job.result.outputs.filter((p) => isAudio(p, extensions))} onError={setNotice} />
                  </>
                )}
                {job.state === "cancelled" && (
                  <>
                    <h2 id="job-title" role="status" className="font-semibold">
                      Trennen abgebrochen
                    </h2>
                    <p className="text-sm text-muted">Mit „Trennen starten“ lässt sich die Datei erneut trennen.</p>
                  </>
                )}
                {job.state === "failed" && (
                  <div role="alert" className="border-l-4 border-danger-text pl-3">
                    <h2 id="job-title" className="font-semibold">
                      Trennen fehlgeschlagen: {job.error.message}
                    </h2>
                    <p className="text-sm text-muted">
                      {job.error.hint} <span className="font-mono">({job.error.code})</span>
                    </p>
                  </div>
                )}
              </section>
            )}
          </div>
        )}
      </main>

      <footer className="col-span-2 flex items-center gap-6 border-t border-line px-4 text-xs text-muted">
        <span className="flex items-center gap-1 text-success">
          <LockSimple size={14} aria-hidden="true" />
          Lokal · keine Uploads
        </span>
        {batch && (
          <span role="status" className="num">
            {batchStatus(batch)}
          </span>
        )}
        <span className="ml-auto num">
          {models.filter((m) => m.installed).length} von {models.length} Modellen installiert
        </span>
      </footer>
      <audio ref={audioRef} preload="none" onEnded={() => setPlaying(null)} onTimeUpdate={(e) => setPosition(e.currentTarget.currentTime / (e.currentTarget.duration || 1))} />
    </div>
  );
}
