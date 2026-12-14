# Design system vsplit (desktop app)

As of 2026-12-12, generated with the skill **ui-ux-pro-max** (`--design-system`, query "audio creator tool desktop app dark", sliders variance 3, motion 2, density 6) and adapted for a desktop app. Own design, no borrowing from the layouts of third-party products.

- Tokens (source of truth): [`mockup/tokens.css`](mockup/tokens.css), contrasts are checked by `node --test tools/ui/`
- Concept mockup: [`mockup/index.html`](mockup/index.html), screenshot: [`concept.png`](concept.png)
- Stack per [ADR-0007](../adr/0007-ui-tauri.md): Tauri 2, React, Vite, Tailwind. Tailwind reads the CSS variables from `tokens.css`, no raw hex values in components.

UI labels are quoted below as they appear in the app (German); UI language is a separate topic (i18n).

![Concept: four screens of the main view](concept.png)

## Guiding idea

A calm, dark tool in the "Minimalism & Swiss" style: clear typographic hierarchy, lots of calm, **one** warm accent color only for the main action and the progress. The music is the focus, the interface steps back.

Taken from the skill: style, base palette (dark indigo + orange accent), Inter font, subtle motion. Discarded: the suggested page pattern "Scroll-Triggered Storytelling" (meant for landing pages, not for a desktop app) and loading the font via Google Fonts (privacy, offline, see [privacy.md](../privacy.md)).

## Layout

One window, three zones, no page changes:

| Zone | Content |
| --- | --- |
| Title bar (48 px) | brand, step indicator `1 Datei · 2 Auswahl · 3 Trennen · 4 Ergebnis` (file, selection, separate, result; `aria-current="step"`) |
| Left (240 px) | queue: files with status (ready, running with %, waiting, done), selected file with an accent edge |
| Center | work area of the current step, actions at the bottom right, exactly one primary action |
| Status bar (32 px) | "Lokal · keine Uploads" (local, no uploads), active device (CPU/DirectML/CUDA), installed models, batch progress |

Minimum window size 960 × 600. From 1280 px width on, only the center grows.

## Screens

1. **Drop a file**: drop zone over the whole work area. A keyboard alternative is mandatory: buttons "Datei wählen …" (choose file) and "Ordner wählen …" (choose folder), shortcut `Ctrl+O`. Supported formats are listed visibly below.
2. **Choose model and stems**: file card with waveform. Models as a radio list with a status badge (installed, download, non-commercial). License notice always at the model, not hidden. Stems as checkbox chips with a color swatch **and** name. Format, device, target folder. Estimate (time, files, size) from `core::Estimate` to the left of "Vorschau 30 s" (preview, secondary) and "Trennen starten" (start separation, primary).
3. **Progress**: large percentage, progress bar (`role="progressbar"`), elapsed and estimated remaining time, phase list (decode, load model, separate with block x/y, write stems) as `aria-live="polite"`. "Abbrechen" (cancel) is always visible (danger color as border, no confirmation, because nothing is lost).
4. **Results**: per stem one row with play/pause (`aria-pressed`), name with color swatch, waveform in the stem color, time, "Im Ordner zeigen" (show in folder). Hints from the job (`notes`, e.g. bandwidth or GPU fallback) as a status card. Actions: "Kombinieren …" (combine), "Exportieren als …" (export as), primary "Ordner öffnen" (open folder).

## Colors

Semantic tokens, dark default theme and light theme (`data-theme="light"`). All pairs below are checked by a test (text ≥ 4.5:1, controls/graphics ≥ 3:1, WCAG 2.2 AA).

| Token | Dark | Light | Use |
| --- | --- | --- | --- |
| `--bg` | `#0F0F23` | `#F8FAFC` | window background |
| `--surface` | `#1B1B30` | `#FFFFFF` | cards, input fields |
| `--surface-raised` | `#27273B` | `#F1F5F9` | selection, hover |
| `--border` | `#2E2E48` | `#E2E8F0` | decorative dividers |
| `--control-border` | `#6B6B8A` | `#7C8799` | borders of controls (≥ 3:1) |
| `--fg` | `#F8FAFC` | `#0F172A` | text |
| `--fg-muted` | `#94A3B8` | `#475569` | secondary text (≥ 4.5:1, never darker) |
| `--primary` / `--on-primary` | `#3730A3` / `#FFFFFF` | same | highlights, selection in lists |
| `--accent` / `--on-accent` | `#F97316` / `#0F172A` | `#C2410C` / `#FFFFFF` | primary action, progress, active selection |
| `--danger` / `--on-danger` | `#EF4444` / `#000000` | `#B91C1C` / `#FFFFFF` | filled danger action |
| `--danger-text` | `#F87171` | `#B91C1C` | cancel button, error text |
| `--success` | `#4ADE80` | `#15803D` | done, "Lokal" (local) |
| `--warning` | `#FBBF24` | `#A16207` | license badge, hints |
| `--focus` | `#A5B4FC` | `#4338CA` | focus ring |

**Stem colors** (always together with the name, never alone):

| Stem | Dark | Light |
| --- | --- | --- |
| Vocals | `#F472B6` | `#BE185D` |
| Instrumental | `#818CF8` | `#4F46E5` |
| Drums | `#FCD34D` | `#A16207` |
| Bass | `#34D399` | `#047857` |
| Other | `#60A5FA` | `#1D4ED8` |
| Residual | `#94A3B8` | `#64748B` |

Piano and guitar get colors as soon as a 6-stem model is active; then extend the contrast test.

## Typography

- Font: **Inter** (SIL OFL 1.1), bundled locally via `@fontsource-variable/inter`, no CDN. Fallback `Segoe UI Variable`, `system-ui`.
- Monospace (keyboard shortcuts, paths): JetBrains Mono (OFL 1.1), fallback `Cascadia Mono`, `Consolas`.
- Scale: 12 / 14 / 16 / 18 / 24 px, body text 16 px with line height 1.5; large progress value 40 px.
- Weights: 400 text, 500 labels and buttons, 600 headings and primary action, 700 brand only.
- Numbers (times, percent, sizes): `font-variant-numeric: tabular-nums`, so that nothing jumps.

## Spacing, radii, shadows, motion

- Spacing on a 4 px grid: 4, 8, 12, 16, 24, 32 (`--space-*`).
- Radii: 6 px controls, 10 px cards, 14 px window and drop zone, chips and badges round.
- Shadow only `--shadow-raised` for menus and dialogs; otherwise layers via surface color.
- Motion: `--duration-fast` 150 ms (hover, press), `--duration-base` 220 ms (state change), easing `--ease-out`. Only animate `opacity` and `transform`. With `prefers-reduced-motion` all durations are 0. The progress bar moves linearly with the real progress, no decorative animation.

## Components

| Component | Rules |
| --- | --- |
| Button | height 36 px (target size ≥ 24 px per WCAG 2.2), variants `primary` (accent, once per screen), `secondary` (border), `danger` (border in `--danger-text`), `icon` (36 × 36, `aria-label` mandatory) |
| Focus | `:focus-visible` with 2 px `--focus`, offset 2 px; never remove |
| Radio list (models) | whole row clickable, arrow keys switch, badge on the right with text (not only color) |
| Checkbox chip (stems) | checkbox + color swatch + name, space toggles, line wrap instead of truncation |
| Select | native `<select>` or an accessible listbox pattern, visible label above |
| Progress | `role="progressbar"` with `aria-valuenow`, phases as `aria-live="polite"` |
| Hint card | left edge in `--warning`, icon + text, `role="status"` |
| Badge | border and text in status color, always with a word |
| Waveform | decorative (`aria-hidden`), time as text next to it |

Icons: one family, 1.75 px lines, 18 px. For the app **Phosphor** (MIT, `@phosphor-icons/react`, weight "regular"); the mockup uses simple custom SVG strokes. No emojis as icons.

## Keyboard

`Ctrl+O` file, `Ctrl+Shift+O` folder, `Ctrl+Enter` start separation, `Esc` cancel (with focus in the progress), `Space` play/pause of the focused stem. Tab order: title bar → queue → work area → actions. Drag and drop always has a button alternative.

## Anti-patterns (avoid)

- More than one primary action per screen; accent color as decoration.
- Information conveyed only by color (stems, status, license).
- Gray text below 4.5:1, text below 12 px.
- Loading fonts or icons from the network; telemetry in the frontend.
- Modal dialogs for the main flow; confirmation before harmless actions such as cancel.
- Endless spinners without phase or remaining time; layout shifts due to changing number widths.
- Showing the license notice only after the download.
- Restless player: no autoplay, only one stem at a time.

## Pre-delivery checklist

Tick off on every screen:

- [ ] No emojis as icons, one icon family, `aria-hidden` on decorative icons next to text
- [ ] Icon buttons have `aria-label`, toggles `aria-pressed`
- [ ] Only tokens, no raw hex values in components; `node --test tools/ui/` green
- [ ] Contrast checked in **both** themes (test + visual check)
- [ ] Focus ring visible, tab order = visual order, nothing reachable only by mouse or drag
- [ ] `cursor: pointer` on everything clickable, hover and pressed state without layout shift
- [ ] `prefers-reduced-motion` respected
- [ ] Progress with phase and remaining time, cancel possible at any time
- [ ] Errors name cause and remedy (error code + `hint` from `core::Error`)
- [ ] Window at 960 × 600 and 1440 × 900 without horizontal scrolling, text readable at 200 % zoom
- [ ] No network access from the frontend (fonts, icons bundled)

Checked for this concept: contrast test green (both themes), no emojis, focus ring visible in the mockup (screen 1, "Datei wählen …"), every action reachable as a button, status colors always with text.

### Skeleton: file, model, stems

![App: selection at 960 × 600](app-21.png)

Checked with a browser mock of the Tauri IPC at 960 × 600 (dark) and 1440 × 900 (light):

- [x] No emojis, only Phosphor icons, decorative icons `aria-hidden`
- [x] Icon button "Dateien hinzufügen" (add files) has `aria-label`; toggles (play) follow later
- [x] Only tokens (`tokens.css` is imported directly), no hex values in components; contrast test green
- [x] both themes visually checked (theme follows `prefers-color-scheme`)
- [x] Focus ring visible; models as native radios (arrow keys), stems as native checkboxes (space); file drop has a button and `Ctrl+O`
- [x] `cursor: pointer` on buttons, model rows and chips; hover only changes colors
- [x] `prefers-reduced-motion` via the token durations
- [ ] Progress with phase and remaining time, cancel
- [x] Errors show message, `hint` and code from `core::Error` (file header not readable)
- [x] no horizontal scrolling at 960 × 600 and 1440 × 900; 200 % zoom not checked automatically
- [x] no network access from the frontend (Inter bundled, CSP `default-src 'self'`)

### Start separation, step 3

Not checked visually in a browser this time (no IPC mock in the repo); checked in code and by tests:

- [x] "Trennen starten" is the only primary action; disabled with the reason as visible text (`aria-describedby`), `Ctrl+Enter` starts
- [x] Format ("Wie die Quelle" by default) and target folder (next to the source until one is chosen) as native controls with visible labels
- [x] Step 3: `role="progressbar"` with whole percents, bar moves by `transform` only; result as `role="status"` with the written files and "Ordner öffnen"; errors as `role="alert"` with message, `hint` and code
- [ ] Phase, remaining time and cancel

### Cancel, remaining time, preview

Checked in code and by tests (Vitest for remaining time, cancel state and audio detection; Rust for the job registry, the playable outputs and a real cancelled htdemucs run); not checked visually in a browser:

- [x] "Abbrechen" always visible while a job runs, danger color as border and text, no confirmation; `Esc` with focus in the progress cancels
- [x] Elapsed and estimated remaining time as tabular numbers ("Restzeit wird geschätzt …" before the first percent)
- [x] A cancel is shown as status "Trennen abgebrochen", not as an error; other errors keep message, `hint` and code
- [x] Result rows: icon toggle with `aria-label` „Vorhören: Dateiname“ and `aria-pressed`, Phosphor play/pause, one stem at a time, no autoplay
- [x] Phase (decode, load model, blocks, write stems): current phase
- [x] Waveform per stem: SVG in the stem color, `aria-hidden`, duration as text next to it; playback line moves by `transform` only, no transition with `prefers-reduced-motion`; "Wellenform nicht verfügbar" instead of the waveform if the file cannot be read
- [x] "Exportieren als …"

### Model download in the app

Checked in code and by tests (Vitest for the button rules; Rust for license, offline, import-only and unknown models through the Tauri command); not checked visually in a browser:

- [x] "Herunterladen" is a secondary button with a Phosphor icon (`aria-hidden`) next to the license, license note and "nicht kommerziell" badge, so the license is visible before the download
- [x] Disabled with the reason as visible text (`aria-describedby`): offline mode, or a license that needs the "gelesen und akzeptiert" checkbox first
- [x] Import-only models show the `core::Error` hint instead of the button
- [x] Download progress as `role="progressbar"` with whole percents (no `aria-valuenow` without a size from the server), bar moves by `transform` only
- [x] Errors (e.g. checksum) as `role="alert"` with message, `hint` and code; after success the badge reads "installiert" and the status bar counts the model

### Existing outputs

Checked in code and by tests (Vitest for the choices and the result title; Rust for reuse without a model, abort with `output_exists` and overwrite through the Tauri command); not checked visually in a browser:

- [x] "Vorhandene Dateien" as a native select with a visible label next to "Format": "Wiederverwenden, wenn gleich" (default), "Überschreiben", "Abbrechen"; the choice stays for the session
- [x] A reused run reads "Fertig: n Dateien aus früherem Lauf" in the same `role="status"` heading; "Abbrechen" keeps the error with message, `hint` and code

### Separate all files of the queue

Checked in code and by tests (Vitest for the button rule, the queue labels, the batch-to-job mapping and the batch count; Rust for two WAVs plus an unreadable file through the Tauri command, and a real htdemucs batch); not checked visually in a browser:

- [x] "Alle trennen (n)" is a secondary button with a Phosphor icon (`aria-hidden`) left of the primary "Trennen starten"; disabled below two ready files or for the same reasons as the start button, with the reason as visible text (`aria-describedby`)
- [x] Runs through the core batch like MCP `batch_submit`: one sub-folder per file, never overwrites (a visible note says so when "Überschreiben" is chosen); a failing file is marked and the rest goes on
- [x] Every queue row names its state in words (wartet, läuft · n %, fertig, Fehler in danger text), so colour is never the only signal; the status bar shows "Stapel: 3 von 7" as `role="status"`
- [x] Cancelling the whole batch

### Phase per job

Checked in code and by tests (Vitest for the phase wording and the batch-to-job mapping; Rust for the order of the phases in core, `job_status` over MCP, the CLI line and the progress message of the Tauri command); not checked visually in a browser:

- [x] Under the progress bar one line names the current phase as `aria-live="polite"`: "Dekodiere Audio …", "Lade Modell …", "Trenne Block 3 von 12" (just "Trenne Stems …" for a single block), "Schreibe Stems …"; the line keeps its height, so the layout does not shift
- [x] Single files and batch entries show the same phase line
- [ ] A full phase list with ticks per finished phase: open; the current phase covers the "no endless spinner" rule

### Export as

Checked in code and by tests (Vitest for the button rule, the choices and the result title; Rust for format and rate of the targets, refused foreign files and no overwriting through the Tauri command); not checked visually in a browser:

- [x] "Exportieren als …" is a secondary button with a Phosphor icon (`aria-hidden`) and `aria-expanded`; it opens a fieldset below the result list, so "Ordner öffnen" stays the primary action
- [x] Format (WAV 16/24/32f, FLAC) and sample rate ("Wie die Stems" by default) as native selects with visible labels; target folder defaults to a sub-folder next to the stems until one is chosen
- [x] "Exportieren" disabled with the reason as visible text (`aria-describedby`) while an export runs or without audio files
- [x] Result as `role="status"` with the written files, notes and "Ordner öffnen"; errors (e.g. `output_exists`) as `role="alert"` with message, `hint` and code

### Estimate before the start

Checked in code and by tests (Vitest for the wording incl. "Dauer unbekannt" and the FLAC upper bound; Rust for files, bytes and unknown time through the Tauri command, the same values as MCP `estimate_job`); not checked visually in a browser:

- [x] Left of "Alle trennen" and "Trennen starten" one line in tabular numbers as `aria-live="polite"`: "etwa mm:ss · n Dateien · x MB"; "Dauer unbekannt" without a benchmarked or reference real-time factor, never a made-up time; "bis x MB" for FLAC
- [x] Updates after every change of file, model, stems or format; the previous line stays until the new one arrives, so the buttons do not jump
- [x] A failed estimate reads "Keine Schätzung: …" and never disables the start

### Preview 30 s

Checked in code and by tests (Vitest for the titles of a running and a finished preview; Rust for `import_required`, `invalid_output_dir` and the preview sub-folder through the Tauri command); not checked visually in a browser:

- [x] "Vorschau 30 s" is a secondary button with a Phosphor icon (`aria-hidden`) between "Alle trennen" and the primary "Trennen starten"; disabled for the same reasons, with the same visible reason (`aria-describedby`)
- [x] Progress, phase line and cancel (button and Esc) are the same as for a full run; the titles read "Vorschau (30 s) läuft …" and "Vorschau (30 s): n Dateien geschrieben"
- [x] The excerpt and all stems of the model land in `preview/` inside the target folder and can be played per row; full results are never overwritten, an earlier preview is
- [x] Starting the excerpt at the loudest passage: the preview takes the loudest 30 s and the title names the range, e.g. "Vorschau 1:12–1:42: n Dateien geschrieben"

### Choose the device

Checked in code and by tests (Vitest for the device names; Rust for the offered devices from `doctor`, the UI values reaching `SeparateRequest::device` and the fallback taken out of the notes); not checked visually in a browser and not on a GPU:

- [x] "Gerät" is a native select with a visible label in "Ausgabe", next to "Vorhandene Dateien": "CPU" always, "GPU (DirectML)" and "GPU (CUDA)" only if `doctor` reports them available and built in; the choice stays for the session and also feeds the estimate
- [x] A run that fell back to the CPU shows "Lief auf der CPU statt der GPU: …" as a warning card (`role="status"`, warning border and Phosphor icon plus text, so colour is never the only signal) right under the result title, not only in the notes
- [x] The preview runs on the chosen device too; its CPU fallback shows the same warning card
- [x] A run whose model or ensemble member forbids commercial use shows the same warning card: "Nicht für kommerzielle Nutzung: `<model> (Lizenz <license>, <note>)`"; single file, "Alle trennen", preview and reused stems alike; no card when every model allows it

### Cancel the whole batch

Checked in code and by tests (Vitest for the button label and the status text; Rust for a cancelled batch through the Tauri command with a runner that waits for the token, and a second run that reuses the done file); not checked visually in a browser:

- [x] While "Alle trennen" runs, "Stapel abbrechen" is shown for every file of the batch (danger color as border and text, Phosphor icon, no confirmation); `Esc` with focus in the progress cancels, the progress gets the focus at the start
- [x] Cancels through `core::Batch::cancel` like MCP `batch_cancel`: the running and the waiting entries become "abgebrochen" in the queue, done entries keep their files
- [x] The status bar reads "Stapel abgebrochen: n von m fertig" as `role="status"`; a new "Alle trennen" reuses the done files

### Combine

Checked in code and by tests (Vitest for the button rule, the level range, the name suggestion and the clipping note; Rust for the sum and gain of the mix, refused foreign files, plain file names only and no overwriting through the Tauri command); not checked visually in a browser:

- [x] "Kombinieren …" is a secondary button with a Phosphor icon (`aria-hidden`) and `aria-expanded` next to "Exportieren als …"; it opens a fieldset, so "Ordner öffnen" stays the primary action
- [x] Per audio stem a native checkbox with the file name as label and a native number field "Pegel (dB)" (−24 … +6 in 0.5 dB steps, default 0), disabled while the stem is not chosen; arrow keys change the level
- [x] Format as in "Exportieren als …", file name with a suggestion (`<title>_mix`), target folder next to the stems until one is chosen
- [x] "Mischen" disabled with the reason as visible text (`aria-describedby`) without a chosen stem, without a name or while a mix runs
- [x] Result as `role="status"` with file name, peak in dBFS and a clipping warning with text (not color only), plus "Ordner öffnen"; errors (e.g. `output_exists`) as `role="alert"` with message, `hint` and code

### Null test

Checked in code and by tests (Vitest for the verdict in words and the partial-run rule; Rust for a sum that matches the source, a missing stem, refused foreign sources and foreign stems through the Tauri command); not checked visually in a browser:

- [x] "Summe prüfen" is a secondary button with a Phosphor icon (`aria-hidden`) in the result list of a full run; previews (30 s) do not offer it
- [x] Measures through `core::null_test` like the MCP tool, off the main thread; the button reads "Prüfe Summe …" and is disabled while it runs
- [x] Result as one `role="status"` phrase: residual in dB (de-DE, one decimal, tabular figures) plus the verdict in words ("praktisch identisch", "hörbare Abweichung", "deutliche Abweichung"; limits `NULL_LIMITS` in `nulling.ts`); the border color repeats the words and is never the only signal
- [x] A run with only part of the stems shows the note that the sum cannot be complete, linked to the button with `aria-describedby`
- [x] Only the source of a finished run of this session and files this app wrote are accepted; errors as `role="alert"` with message, `hint` and code

### Choose a purpose

Checked in code and by tests (Vitest for taking a recommendation and falling back to "Selbst wählen" on a change of model or stem; Rust for purpose to model and stems like `recommend_preset` and `invalid_parameter` for an unknown purpose through the Tauri command); not checked visually in a browser:

- [x] "Zweck" is a native select with a visible label above model and stems: "Selbst wählen" (default, leaves model and stems as they are), Karaoke, A cappella, Nur Schlagzeug, 4 Stems
- [x] A purpose sets model and stems through `core::recommend` like the MCP tool `recommend_preset`; a model that is not installed shows its existing download card, "Trennen starten" names the reason
- [x] Changing model or a stem by hand sets "Zweck" back to "Selbst wählen"; the line under the select (`aria-describedby`) shows the reason from the core result, or the error message with its `hint`

### Match the loudness

Checked in code and by tests (Vitest for the options and the default "aus"; Rust for a batch through the Tauri command with a stub runner that measures −16 LUFS ± 0.5 and the preview values reaching `PreviewRequest::target_lufs`); not checked visually in a browser:

- [x] "Lautheit angleichen" is a native select with a visible label in "Ausgabe", next to "Vorhandene Dateien": "aus" (default), "−23 LUFS", "−16 LUFS", "−14 LUFS"; the choice stays for the session
- [x] The value goes as `target_lufs` to the core for one file, "Vorschau 30 s" and "Alle trennen"; the estimate does not change
- [x] Hints of the core (stems no longer add up, gain stopped by the peak limit) show up in the notes of the result list

### Phase check per stem

Checked in code and by tests (Vitest for the phrase of a mono-safe, an out-of-phase, a cancelling and a silent stem; Rust for an out-of-phase file giving correlation −1 with a hint and refused foreign files through the Tauri command); not checked visually in a browser:

- [x] Each audio stem in the result list has a secondary button "Phase prüfen" with a Phosphor icon (`aria-hidden`) and an `aria-label` naming the stem; it reads "Prüfe …" and is disabled while it runs
- [x] Measures through `core::stereo_report` like the MCP tool, off the main thread, only for files this app wrote (ADR-0022)
- [x] Result as a `role="status"` phrase: "Korrelation 0,82 · Mono −1,2 dB" (de-DE, tabular figures), "Mono löscht sich aus" for full cancellation, "stumm" for silence
- [x] A negative correlation adds a warning line with icon and text ("Gegenphasig: …"); color is never the only signal; errors as `role="alert"` with message, `hint` and code

### Clicks per stem

Checked in code and by tests (Vitest for the list with 0, 1, 3 and 15 clicks and a count above the listed ones; Rust for a sine with one jump at 1.5 s found by the Tauri command and refused foreign files); not checked visually in a browser:

- [x] Each audio stem in the result list has a secondary button "Klicks suchen" with a Phosphor icon (`aria-hidden`) and an `aria-label` naming the stem; it reads "Suche …" and is disabled while it runs
- [x] Searches through `core::detect_clicks` with its default thresholds like the MCP tool, off the main thread, only for files this app wrote (ADR-0022)
- [x] Result as a `role="status"` phrase: "keine Klicks gefunden" or "n Klicks:" with at most the first ten times (m:ss, tabular figures) and "+ m weitere"
- [x] Each time is a button with an `aria-label` ("… ab 0:12 vorhören") that starts the preview of the stem at that time; errors as `role="alert"` with message, `hint` and code

### Bleed between two stems

Checked in code and by tests (Vitest for the three strongest windows, the floor at −60 dB, 0 dB at full correlation and a silent stem; Rust for a sine leaked into a second stem between 6 s and 9 s found as the strongest window by the Tauri command, and a refused foreign file); not checked visually in a browser:

- [x] Each audio stem with at least one other audio stem in the run has a `select` (`aria-label` "Übersprechen von … mit") for the second stem and a secondary button "Übersprechen prüfen" with a Phosphor icon (`aria-hidden`); it reads "Prüfe …" and is disabled while it runs; changing the second stem clears the old result
- [x] Measures through `core::bleed_report` like the MCP tool, with 3 s windows, off the main thread, only when both files were written by this app (ADR-0022)
- [x] Result as a `role="status"` phrase with the three strongest windows: "1:12–1:15 · −18 dB" (correlation as 20·log10|r|, tabular figures, floor "≤ −60 dB"), "kein Übersprechen messbar" when a stem is silent; errors as `role="alert"` with message, `hint` and code

### Quality level

Checked in code and by tests (Vitest for the levels, the default "Standard" and the time factor text; Rust for overlap and shifts from the UI values reaching `SeparateRequest`, `PreviewRequest` and every file of a batch, and a longer estimate for "Maximal" than for "Hoch" and "Standard"); not checked visually in a browser:

- [x] "Qualität" is a native select with a visible label next to "Gerät": "Standard" (default, overlap 0.25, no shifts), "Hoch" (0.5, 1 shift), "Maximal" (0.75, 2 shifts), all in the constant `QUALITY`; the choice stays for the session
- [x] The line under the select (`aria-describedby`) names the rough time factor relative to "Standard", computed like `estimate_job` scales it ("etwa 3× so lange wie Standard")
- [x] Overlap and shifts go to the core for one file and "Alle trennen"; "Vorschau 30 s" uses the same overlap (the preview has no shifts); the estimate uses both

### Input check

Checked in code and by tests (Vitest for a clean source, clipped peaks with German digit grouping, a cutoff in kHz with decimal comma and both together; Rust for an overdriven sine, content that ends at 4 kHz and clean full-band noise through the Tauri command); not checked visually in a browser:

- [x] After a file is added, the file info shows one line per problem: a `Warning` icon in `text-warning` (`aria-hidden`) plus text, inside a `role="status"` container, never colour alone
- [x] Measures through `core::measure_levels` (clipped peaks) and `core::spectral_cutoff` (same band-limit rule as the MCP tool) in the async Tauri command `check_input`, off the main thread
- [x] A clean source shows nothing; the hint never blocks the start, and a failed check only drops the hint

### Skip nearly silent stems

Checked in code and by tests (Vitest for the default "off" and the label; Rust for `skip_silent` reaching `SeparateRequest` and, through a batch with a stub model that returns silent vocals, only the audible stem written plus the core note, while without the option both stems are written); not checked visually in a browser:

- [x] "Fast stille Stems weglassen" is a native checkbox with a visible label in the output group, off by default (constant `SKIP_SILENT`); the choice stays for the session
- [x] The value goes as `skip_silent` to `core::separate_file` for one file and "Alle trennen"; the preview and the estimate ignore it
- [x] Left-out stems are named by the core `notes` in the result list and are not written as files

### Tempo and key

Checked in code and by tests (Vitest for major and minor with German note names, only tempo, only key and nothing found; Rust for a 120 BPM click track and a file outside the queue through the Tauri command); not checked visually in a browser:

- [x] The file info has a "Tempo und Tonart" button (`Metronome` icon, `aria-hidden`) that is disabled and reads "Analysiere …" while the async command `analyze_source` runs
- [x] The result ("120 BPM · a-Moll", German key names, minor in lower case) sits in a `role="status"` span with tabular digits; nothing found reads "nicht erkennbar"
- [x] `analyze_source` calls `core::analyze_audio` (same as the MCP tool `analyze_audio`) only for files that passed `inspect_file`, i.e. that the user added to the queue; any other path gets `path_not_allowed`, shown in a `role="alert"` line next to the button

### Export active sections

Checked in code and by tests (Vitest for several files, one file and no active section; Rust for two tones with silence between them giving exactly two files in `vocals_regions` and a file the app did not write being refused without a folder); not checked visually in a browser:

- [x] Every audio stem in the result list has an "Abschnitte exportieren" button (`Scissors` icon, `aria-hidden`) that is disabled and reads "Exportiere …" while the async command `stem_regions` runs
- [x] The result ("2 Abschnitte geschrieben", or "keine aktiven Abschnitte") sits in a `role="status"` span next to an "Ordner öffnen" link button with its own `aria-label`; errors show in a `role="alert"` line with message, hint and code
- [x] `stem_regions` calls `core::export_regions` (same as the MCP tool `export_regions`, with its defaults) only for stems this app wrote (asset scope, ADR-0022) and writes into `<stem>_regions` next to the stem; existing files are never overwritten

### Compare with a reference

Checked in code and by tests (Vitest for the score line with German decimal comma and real minus; Rust for a file against itself scoring high and a file the app did not write being refused); not checked visually in a browser:

- [x] Every audio stem in the result list has a "Mit Referenz vergleichen" button (`Target` icon, `aria-hidden`) that opens a file dialog for audio files and is disabled and reads "Vergleiche …" while the async command `stem_reference` runs
- [x] The result ("SDR 7,4 dB · SI-SDR 6,9 dB") sits in a `role="status"` span with tabular digits; errors such as a different sample rate show in a `role="alert"` line with message, hint and code
- [x] `stem_reference` calls `core::compare_to_reference` (same as the MCP tool `compare_to_reference`) only for stems this app wrote (asset scope, ADR-0022); the reference file is only read

### Band filters per stem

Checked in code and by tests (Vitest for empty fields adding no `band_limits` entry, filled fields as numbers only for the given stems, and the field labels; Rust for `band_limits` reaching `SeparateRequest`, every file of "Alle trennen", and the core check reporting `invalid_parameter`); not checked visually in a browser:

- [x] "Übersprechen filtern (Hoch-/Tiefpass)" is a native `details` element in the stems group, closed by default, with one `fieldset` per chosen own model stem (no aliases, no residual) and a helper line that the cut part goes to the residual
- [x] Each stem has two `number` fields with visible labels "Hochpass (Hz)" and "Tiefpass (Hz)", empty by default; empty fields send nothing
- [x] When a field is left, the Tauri command `check_band_limits` runs `core::check_band_limits`; its message shows below the stem's fields in a `role="alert"` paragraph linked by `aria-describedby`, and the fields get `aria-invalid`; the UI has no limits of its own (the Nyquist bound is checked by core when the run starts)
- [x] The values go as `band_limits` to `core::separate_file` for one file and "Alle trennen"; the preview and the estimate ignore them

### Trim silence per stem

Checked in code and by tests (Vitest for the result line with both edges, one edge and nothing cut; Rust for a tone with silence at both ends getting shorter, an existing copy staying untouched and a file the app did not write being refused without writing anything); not checked visually in a browser:

- [x] Every audio stem in the result list has a "Stille abschneiden" button (`ArrowsInLineHorizontal` icon, `aria-hidden`) that is disabled and reads "Schneide …" while the async command `stem_trim` runs
- [x] `stem_trim` calls `core::trim_silence` with the MCP tool's defaults (-60 dBFS, 10 ms pad) only for stems this app wrote (asset scope, ADR-0022) and writes `<stem>_trimmed.wav` next to it; an existing file is never replaced
- [x] The result ("1,2 s vorn · 3,4 s hinten entfernt" or "keine Stille an den Rändern") sits in a `role="status"` span with tabular digits; errors show in a `role="alert"` line with message, hint and code

### Wiener filter as post-processing

Checked in code and by tests (Vitest for the options, the default "aus" and the hint for waveform models; Rust for `wiener_iterations` reaching `SeparateRequest`, every file of a batch and `PreviewRequest`, the default 0 when the field is missing, and a value above the core limit coming back as `invalid_parameter`); not checked visually in a browser:

- [x] "Nachbearbeitung (Wiener-Filter)" is a native select with a visible label next to "Qualität": "aus" (default), "1 Runde", "2 Runden", "3 Runden" (constant `WIENER`, core `MAX_WIENER_ITERATIONS`); the choice stays for the session
- [x] The select is enabled only for spectral models (model has `stft`); otherwise it is disabled (`.btn:disabled`) and a text line linked by `aria-describedby` says "nur für spektrale Modelle wie umx-hq", never colour alone
- [x] The value goes as `wiener_iterations` to `core::separate_file` for one file, "Alle trennen" and "Vorschau 30 s"; while disabled it sends 0; an ensemble with a waveform member gets the core `invalid_parameter` error

### Fade the edges of a stem

Checked in code and by tests (Vitest for the result line; Rust for a full-scale tone whose copy starts and ends at 0 with the middle untouched, an existing copy staying untouched and a file the app did not write being refused without writing anything); not checked visually in a browser:

- [x] Every audio stem in the result list has a "Ränder ausblenden" button (`FadersHorizontal` icon, `aria-hidden`) that is disabled and reads "Blende …" while the async command `stem_fade` runs
- [x] `stem_fade` calls `core::fade_edges` with the MCP tool's defaults (10 ms per edge) only for stems this app wrote (asset scope, ADR-0022) and writes `<stem>_faded.wav` next to it; an existing file is never replaced
- [x] The result "10 ms ein- und ausgeblendet" sits in a `role="status"` span; errors show in a `role="alert"` line with message, hint and code

### Mid/side without a model

Checked in code and by tests (Vitest for the result line with and without core notes; Rust for a stereo tone giving two mono files in the output folder, a file outside the queue being refused with `path_not_allowed` without writing anything and an existing file staying untouched); not checked visually in a browser:

- [x] The detail card of a queued file has a "Mitte/Seite (ohne Modell)" button (`Waveform` icon, `aria-hidden`) under "Tempo und Tonart"; it is disabled and reads "Zerlege …" while the async command `source_mid_side` runs
- [x] `source_mid_side` calls `core::mid_side` (the MCP tool `mid_side`) only for files `inspect_file` checked and writes `<name>_mid` and `<name>_side` into the chosen output folder (or next to the source); an existing file is never replaced
- [x] Both files are listed with a "Vorhören" toggle (`aria-pressed`, label names the file) that uses the one shared player; the result line and core notes such as identical channels sit in a `role="status"` span
- [x] A mono source and every other error show in a `role="alert"` line with message, hint and code

### Hum and noise floor in the input check

Checked in code and by tests (Vitest for the hum note, the noise floor note with a true minus and decimal comma, and a clean source without notes; Rust for a 50 Hz tone before silence giving `hum_hz = 50`, noise around −40 dBFS in the pauses of a loud sine giving that floor, and clean full-band noise giving neither); not checked visually in a browser:

- [x] `check_input` adds `hum_hz` and `noise_floor_dbfs` from `core::measure_levels`; the floor is only reported when `FileLevels::noisy_floor_dbfs` calls it audible (above −50 dBFS and at least 30 dB below the RMS, the same rule as the MCP `notes`)
- [x] The notes "Netzbrummen bei 50 Hz erkannt …" and "Rauschteppich −48,0 dBFS: Rauschen landet in den Stems." sit with the other input notes (same `Warning` icon, `role="status"`, never blocking the start)

### Invert the polarity of a stem

Checked in code and by tests (Vitest for the result line; Rust for a stereo file whose copy holds every sample negated with the original untouched, an existing copy staying untouched and a file the app did not write being refused without writing anything); not checked visually in a browser:

- [x] Every audio stem in the result list has a "Polarität umkehren" button (`ArrowsDownUp` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Kehre um …" while the async command `stem_invert` runs
- [x] `stem_invert` calls `core::invert_polarity` for all channels only for stems this app wrote (asset scope, ADR-0022) and writes `<stem>_inverted.wav` next to it; an existing file is never replaced
- [x] The result "Polarität umgekehrt: `<file>`" sits in a `role="status"` span; errors show in a `role="alert"` line with message, hint and code

### Sum a stem to mono

Checked in code and by tests (Vitest for the result line; Rust for a stereo file whose copy has one channel holding the mean of left and right with the original untouched, an existing copy staying untouched and a file the app did not write being refused without writing anything); not checked visually in a browser:

- [x] Every audio stem in the result list has an "Auf Mono summieren" button (`ArrowsMerge` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Summiere …" while the async command `stem_mono` runs
- [x] `stem_mono` calls `core::remap_channels` with `MonoSum` only for stems this app wrote (asset scope, ADR-0022) and writes `<stem>_mono.wav` next to it; an existing file is never replaced
- [x] The result "Mono-Summe geschrieben: `<file>`" sits in a `role="status"` span; errors (for example a stem that is already mono) show in a `role="alert"` line with message, hint and code

### Offset of a stem against its source

Checked in code and by tests (Vitest for the status line at zero, positive, negative and missing offset; Rust for a stem that starts 100 frames late, a file that is not the source of a run and a stem the app did not write, both refused with `path_not_allowed`); not checked visually in a browser:

- [x] Every audio stem of a full run (not a preview) has a "Versatz zur Quelle prüfen" button (`Timer` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Prüfe …" while the async command `stem_offset` runs
- [x] `stem_offset` calls `core::align_offset` with the source of the run as reference and at most 0.5 s offset, only for sources of finished runs and stems this app wrote (asset scope, ADR-0022)
- [x] The result sits in a `role="status"` span: "sample-genau" at 0 frames, otherwise "+12 Samples (0,3 ms) später" or "−12 Samples (0,3 ms) früher", "kein Versatz messbar" without a result; the `notes` of the report follow as text with a warning icon; errors show in a `role="alert"` line with message, hint and code

### Remove the DC offset of a stem

Checked in code and by tests (Vitest for the result line; Rust for a sine on a constant offset whose copy has a mean of about 0 with the sine kept within 1 LSB and the original untouched, an existing copy staying untouched and a file the app did not write being refused without writing anything); not checked visually in a browser:

- [x] Every audio stem in the result list has a "Gleichanteil entfernen" button (`AlignCenterVertical` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Entferne …" while the async command `stem_dc` runs
- [x] `stem_dc` calls `core::remove_dc` only for stems this app wrote (asset scope, ADR-0022) and writes `<stem>_dc.wav` next to it; an existing file is never replaced
- [x] The result "Gleichanteil entfernt: `<file>`" sits in a `role="status"` span; errors show in a `role="alert"` line with message, hint and code

### Loudness over time of a stem

Checked in code and by tests (Vitest for the loudest and quietest passage, silence as "still", a silent or too short stem and the curve path; Rust for a tone with a quiet and a loud half whose short-term loudness rises by more than 30 LU and a file the app did not write being refused); not checked visually in a browser:

- [x] Every audio stem in the result list has a "Lautheitsverlauf" button (`ChartLine` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Messe …" while the async command `stem_loudness` runs
- [x] `stem_loudness` calls `core::loudness_timeline` with one point a second, only for stems this app wrote (asset scope, ADR-0022)
- [x] The curve is a decorative SVG line (`aria-hidden`, stem color, 0 LUFS at the top, −70 LUFS or silence at the bottom); its text alternative in a `role="status"` span names the loudest and the quietest passage with time and LUFS ("still" for silence), each a button that starts the preview at the start of its 3 s window, by mouse or keyboard; errors show in a `role="alert"` line with message, hint and code

### Measure the speed of a model on this machine

Checked in code and by tests (Vitest for the result line with decimal comma, device and CPU fallback note; Rust for a model that is not installed being refused with `not_installed` without a download and, with the installed htdemucs model, a measurement that the next estimate uses as `measured`); not checked visually in a browser:

- [x] Every installed model in the model list has a "Geschwindigkeit messen" button (`Gauge` icon, `aria-hidden`, `aria-label` with the model name) that is disabled and reads "Misst … (10 s Testsignal)" while the async command `benchmark_model` runs on the chosen device
- [x] `benchmark_model` calls `core::benchmark_model` with the default length of synthetic audio, only for installed models; it never downloads
- [x] The result, for example "4,2 × Echtzeit auf CPU", sits in a `role="status"` span and refreshes the estimate before the start; errors show in a `role="alert"` line with message, hint and code

### Correct the time offset of a stem

Checked in code and by tests (Vitest for the result line when already sample-exact and after moving forward or back; Rust for a stem that starts 100 frames late whose copy is sample-exact against the source again at the same length, a sample-exact stem writing nothing, an existing copy staying untouched and a foreign stem or source being refused without writing anything); not checked visually in a browser:

- [x] Every audio stem of a full run (not a preview) has a "Versatz korrigieren" button (`ArrowsLeftRight` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Korrigiere …" while the async command `stem_align` runs
- [x] `stem_align` measures the offset like `stem_offset` (`core::align_offset`, source of the run, at most 0.5 s) and shifts the stem by the negated offset through `core::shift_audio` into `<stem>_aligned.wav` next to it; an existing file is never replaced, and nothing is written when the stem is already sample-exact or no offset is measurable
- [x] The result, "bereits sample-genau" or "Ausgerichtet: `<file>` (100 Samples nach vorn)", sits in a `role="status"` span; errors show in a `role="alert"` line with message, hint and code

### Pause and resume a running separation

Checked in code and by tests (Vitest for the button label switching between "Pausieren" and "Fortsetzen" and for no pause button during a batch or when nothing runs; Rust for `pause_job`/`resume_job` refusing an unknown or finished job with `unknown_job`, and for a paused run that does not finish until it is resumed and then writes the same stems as a run without pause); not checked visually in a browser:

- [x] While a single file, preview or pipeline runs, a "Pausieren" button (`Pause` icon, `aria-hidden`) sits next to "Abbrechen"; once paused it reads "Fortsetzen" (`Play` icon), with `aria-label` and `aria-pressed`
- [x] `pause_job` and `resume_job` hold and continue the run through the cancellation token of the job (the same pause that core's `JobManager` and MCP `pause_job`/`resume_job` use); the run waits at its next checkpoint without CPU load and keeps its progress; cancelling a paused run still works
- [x] The `role="status"` line under the progress bar reads "Pausiert" while paused
- [ ] A batch ("Alle trennen") can only be cancelled, not paused; the elapsed time and the remaining-time estimate keep counting while paused

### Retry the failed files of a batch

Checked in code and by tests (Vitest for the retry label with its count, no retry while the batch runs or when nothing failed, the status line counting failed files and retried entries replacing their old ones; Rust for a file that fails once being done after the retry while the done file is not separated again, and for no batch or no failed file running nothing and writing no batch file); not checked visually in a browser:

- [x] Once a batch is over with failed files, the queue shows "Fehlgeschlagene erneut versuchen (n)" (`ArrowClockwise` icon, `aria-hidden`); it is disabled while any separation runs
- [x] `retry_failed` reads the batch file in the output folder and runs only its failed entries again through `Batch::retry_failed` (the same call as MCP `batch_retry_failed`) with the settings of the last batch; done entries stay untouched
- [x] The `role="status"` line in the footer reads "Stapel: n von m fertig, k fehlgeschlagen"; a file that fails again shows its error in the `role="alert"` block with message, hint and code
- [ ] The retry uses the settings of the last batch of this session; after a restart of the app the failed files are only retried by "Alle trennen" into the same folder

### Energy per octave band of a stem

Checked in code and by tests (Vitest for the centre labels, the share in dB, the bar height from −60 dB to 0 dB, a silent band as "–", the strongest band in the summary and a silent stem; Rust for a 100 Hz sine landing in the 125 Hz band, a silent file having no band values and a file the app did not write being refused); not checked visually in a browser:

- [x] Every audio stem in the result list has a "Frequenzverteilung" button (`ChartBar` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Messe …" while the async command `stem_bands` runs
- [x] `stem_bands` calls `core::band_energy` (the same call as MCP `band_energy`) only for stems this app wrote (asset scope, ADR-0022)
- [x] The result is a list (`aria-label` "Energie je Oktavband: …") with one bar per octave band in the stem color, labelled with its centre frequency as text; the share in dB is in a screen-reader text and the tooltip of each bar, a silent band shows "–" instead of a bar, so color is not the only carrier
- [x] The `role="status"` line names the strongest band ("Schwerpunkt 125 Hz") or "durchgehend still"; errors show in a `role="alert"` line with message, hint and code
- [ ] The bars have no axis; the dB value of a band is only in the tooltip and the screen-reader text

### Normalize a stem to a peak or loudness target

Checked in code and by tests (Vitest for the result line with the file name and the signed gain with a decimal comma, and for the two targets with "Spitze −1 dBFS" first; Rust for a sine peaking at −20 dBFS whose copy peaks at −1 dBFS with a gain of +19 dB while the original stays unchanged, an existing copy staying untouched, an invalid or missing target being `invalid_parameter` and a foreign stem being refused without writing anything); not checked visually in a browser:

- [x] Every audio stem in the result list has a target select (`aria-label` "Normalisierungsziel: …", default "Spitze −1 dBFS", alternative "−14 LUFS") and a "Normalisieren" button (`SpeakerHigh` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Normalisiere …" while the async command `stem_normalize` runs
- [x] `stem_normalize` calls `core::normalize_file` (the same call as MCP `normalize_file`) only for stems this app wrote (asset scope, ADR-0022) and writes `<stem>_norm.wav` next to it, never replacing a file
- [x] The `role="status"` line names the copy and the applied gain ("Normalisiert: vocals_norm.wav (+19,0 dB)") plus the core note when a loudness target needs samples above full scale; errors show in a `role="alert"` line with message, hint and code
- [ ] Only the two fixed targets are offered; a free value for the peak or loudness target is not available in the app

### System report

Checked in code and by tests (Vitest for the plain-text report with version, CPU, RAM, providers, models, folders and advice, for "Keine Probleme gefunden" without advice and for the advice count; Rust for a missing output folder counting as writable like in the core, a folder below a file being not writable with a problem and advice, and every registry model being in the report); not checked visually in a browser:

- [x] A "Systemdiagnose" button (`Stethoscope` icon, `aria-hidden`, visible text) at the right of the header opens a native modal `<dialog>` (`aria-labelledby` its heading), so focus stays inside, Escape closes it and focus returns to the button; a close button (`X` icon, `aria-label` "Systemdiagnose schließen") is the visible escape route
- [x] `system_report` calls `core::doctor` (the same call as MCP `doctor`) with the model cache and the chosen output folder and returns the report unchanged; without a chosen folder only the cache is checked
- [x] The dialog shows version, CPU, RAM and providers as a definition list, models with their state and folders with write access as lists in text, and the advice as a list under a `role="status"` line that reads "Keine Probleme gefunden" when there is none; errors show in a `role="alert"` line with message, hint and code
- [x] "Bericht kopieren" (`Copy` icon) writes the plain-text report to the clipboard through the WebView clipboard API, without any network transfer, and confirms in a `role="status"` line
- [ ] Without a chosen output folder the folders next to the source files are not checked; the advice texts come from the core in English

### Swap the channels of a stem or put one channel on both

Checked in code and by tests (Vitest for the three modes with "Tauschen" first and for the result line; Rust for a stereo file whose swapped copy has left and right exchanged with the original untouched, `left_to_both` putting left on both sides, an existing copy staying untouched, a mono stem being `invalid_parameter` naming the stereo requirement and a foreign stem being refused without writing anything); not checked visually in a browser:

- [x] Every audio stem in the result list has a mode select (`aria-label` "Kanäle: …", default "Tauschen", alternatives "Links auf beide" and "Rechts auf beide") and a "Kanäle anwenden" button (`ArrowsLeftRight` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Schreibe …" while the async command `stem_channels` runs
- [x] `stem_channels` calls `core::remap_channels` (the same call as MCP `remap_channels`) only for stems this app wrote (asset scope, ADR-0022) and writes `<stem>_swap.wav`, `<stem>_left_to_both.wav` or `<stem>_right_to_both.wav` next to it, never replacing a file
- [x] The result "Kanäle geschrieben: `<file>`" sits in a `role="status"` span; errors (for example a mono stem) show in a `role="alert"` line with message, hint and code
- [ ] The controls show for mono stems too, since the result list does not know the channel count; the command answers with a clear error

### Import a model from a local file

Checked in code and by tests (Vitest for when the import is offered: a missing model without download or after a download answered `import_required`, never for installed or downloadable models, plus the success line and the error hint naming tools/export; Rust for a file with the SHA-256 of a test manifest being installed, a file with a wrong checksum being refused with `checksum` and nothing in the cache, and an unknown model being `unknown_model`); not checked visually in a browser:

- [x] A missing model without download URL (for example `umx-hq`, `htdemucs`) shows its import hint, the license checkbox where the model requires one and an "Aus Datei importieren …" button (`FileArrowUp` icon, `aria-hidden`, `aria-label` with the model name) that opens the native file dialog and reads "Prüfe und importiere …" while the async command `import_model` runs
- [x] `import_model` calls `ModelCache::import` (the same call as MCP `import_model`) after the license check; the file is copied or unpacked only when its SHA-256 matches the manifest, and the command returns the new model entry
- [x] Success shows "`<Modell>` importiert (SHA-256 geprüft)." in a `role="status"` span and the model counts as installed; errors show in a `role="alert"` line with message, hint (pointing to tools/export) and code
- [ ] The file dialog has no extension filter, since a model file can be an ONNX file or an archive

### Active regions of a stem

Checked in code and by tests (Vitest for the time as mm:ss,d with a decimal comma, a region as start–end, the summary with the number of regions and their summed length, and a stem without regions as "durchgehend still"; Rust for a file with 1 s silence, 1 s sine and 1 s silence giving one region from about 1.0 s to 2.0 s, a silent file giving none and a file the app did not write being refused); not checked visually in a browser:

- [x] Every audio stem in the result list has an "Aktive Abschnitte" button (`ListChecks` icon, `aria-hidden`, `aria-label` with the stem name) that is disabled and reads "Suche …" while the async command `stem_activity` runs
- [x] `stem_activity` calls `core::activity_regions` with its default options (the same call as MCP `activity_regions`) only for stems this app wrote (asset scope, ADR-0022)
- [x] The result is a text list (`aria-label` "Aktive Abschnitte: …") of the regions as "mm:ss,d–mm:ss,d"; the `role="status"` line gives "n Abschnitte, zusammen mm:ss,d aktiv" or "durchgehend still"; errors show in a `role="alert"` line with message, hint and code
- [ ] The threshold and minimum lengths are the core defaults and cannot be changed in the app; the regions are text only, not marked on the waveform

### Naming scheme of the stem files

Checked in code and by tests (Vitest for the file name preview with title, stem and extension filled in like core, WAV for every format but FLAC, and the saved scheme or the default being loaded; Rust for schemes without `{title}`/`{stem}`, with an absolute path, `..` or an unknown placeholder being refused with `invalid_naming`, `separate` carrying the scheme into the request and `separate_all` writing `{title}/{stem}.{ext}` into a sub-folder per song); not checked visually in a browser:

- [x] The settings have a "Dateinamen" text field (monospace, default `{title}_{stem}.{ext}`) with the allowed placeholders and an example file name for the current file and the first chosen stem in its hint line
- [x] When the field is left, the Tauri command `check_naming` calls `core::validate_naming` (the rule behind the MCP parameter `naming`); an invalid scheme shows its message in a `role="alert"` line linked by `aria-describedby` and sets `aria-invalid`
- [x] `separate` and `separate_all` hand the scheme to `SeparateRequest.naming`; the scheme is saved in the WebView `localStorage` and loaded at start
- [ ] The other settings are not saved yet; a batch now follows the field instead of the core batch default `{title}/{stem}.{ext}`; multi-stage pipelines and previews keep their own fixed names

### Listen to the stems together

Checked in code and by tests (Vitest for which stems are heard: without solo all but the muted ones, with one or more solo only those, solo winning over mute, and the labels naming switch and stem); not checked visually in a browser:

- [x] A "Zusammen abhören" fieldset above "Kombinieren …" has a "Alle abspielen" / "Stoppen" button (`Play`/`Stop` icon, `aria-hidden`, `aria-pressed`) that starts every audio stem of the run from the start and stops them together; it stops the single-stem preview first; Space toggles it only while it has focus (native button, no global key handler)
- [x] Each stem has "Stumm" and "Solo" buttons with visible text, `aria-pressed` and an `aria-label` with the stem name; a pressed button has the accent border, the raised surface and bold text, and a stem that is not heard is struck through and muted, so the state does not rest on color alone
- [x] Muting and solo take effect while playing; no file is written, saving a mix stays with "Kombinieren …" (`mix_outputs`)
- [ ] The stems play through one `<audio>` element each, started together, so they can drift by a few milliseconds; sample-exact playback with the Web Audio API needs `asset:` in the CSP `connect-src` (open decision); starting a single-stem preview does not stop the joint playback

### System notification when a run ends

Checked in code and by tests (Vitest for the notification text of a finished job with the file name, a failed job with its error code, a batch with "n von m erfolgreich" and the distinct error codes, nothing for a cancelled job or batch, notifying only when switched on and unfocused, and the saved switch defaulting to on); not checked visually or with a real notification:

- [x] The settings have a "Benachrichtigen, wenn fertig" checkbox (native, visible label, accent color), on by default and saved in the WebView `localStorage`
- [x] When a separation, preview, pipeline run or batch ends and the window has no focus (`document.hasFocus()`), the app sends a system notification through `tauri-plugin-notification` (ADR-0023); with focus the status in the window is enough
- [ ] Clicking the notification does not bring the window to the front yet; there is no sound setting

### Load a pipeline from a file

Checked in code and by tests (Rust tests for `validate_pipeline`: a valid file gives the resolved steps with finals and intermediates, an unknown model gives `invalid_pipeline` as MCP `pipeline_validate` does, a file that is no TOML gives `invalid_pipeline` and a missing one `open`; Vitest for the step labels and the entry named after the file); not checked visually in a browser:

- [x] Under the ready-made pipelines of "Mehrstufig" a "Pipeline aus Datei …" button (`FileArrowUp` icon, `aria-hidden`) opens the native dialog filtered to `.toml`; the app calls `validate_pipeline`, the same core check as MCP `pipeline_validate`
- [x] An accepted file appears as the selected radio option "Aus Datei: mine.toml" with its checked steps as a numbered list ("Trennen mit Spleeter 2-Stems (Deezer) in vocals, instrumental (aus mix)", "Hall-Entfernung (aus vocals)"); it starts through the existing `run_pipeline`
- [x] A rejected file shows a `role="alert"` line with message, a hint to the file format in `docs/architecture.md` and the error code; it removes an earlier loaded file, so "Trennen" stays blocked until a check passes
- [ ] A loaded file does not mark missing models or steps without a model before the start: `run_step` downloads a missing model during the run (failing offline or without an accepted license), and `lead_backing` or `dereverb` steps fail with `step_unavailable`

### Volume per stem while listening together

Checked in code and by tests (Vitest for the decibel to `<audio>` volume conversion, capped at 1 above 0 dB, and for the handover to "Kombinieren …": only heard stems of this run with their levels, nothing for stems of another run); not checked visually in a browser:

- [x] In "Zusammen abhören" each stem has a native `input type="range"` with the visible label "Lautstärke", an `aria-label` with the stem name, the range of `MIX_GAIN` (−24 … +6 dB, step 0.5, default 0 dB), the accent color and the value in dB next to it (`tabular-nums`, also as `aria-valuetext`); arrow keys, Page Up/Down, Home and End move it natively
- [x] A change takes effect at once while playing; mute and solo still win, because a stem that is not heard stays muted whatever its level
- [x] "In Kombinieren übernehmen" (secondary button, `Stack` icon, `aria-hidden`, disabled while no stem is heard) opens "Kombinieren …" with the heard stems chosen and their levels set, so the heard mix is saved with `mix_outputs`
- [ ] `<audio>` cannot amplify, so above 0 dB the stem plays at 0 dB; a muted note says so while any level is above 0 dB, the saved mix applies the full gain

### Open earlier runs of an output folder

Checked in code and by tests (Rust tests for `list_runs`: the run of a test folder with its sidecar, source and stems, a missing folder gives `open`; for `run_files`: only the existing audio files of that run inside the folder, not a missing stem, a text file, a `..` path or an absolute path outside it, and `path_not_allowed` for a sidecar that is no run of the folder; Vitest for the labels: models and time, stems with "(fehlt)", empty folder and unreadable sidecars); not checked visually in a browser:

- [x] Below the queue a section "Frühere Läufe" with a "Frühere Läufe …" button (`ClockCounterClockwise` icon, `aria-hidden`) opens the native folder dialog; the runs come from `list_runs`, the same core function as the MCP tool, newest first as core sorts them (the UI does not sort)
- [x] Each run is a button like a queue entry: source, models and time (`de-DE`, tabular figures), stems with missing ones marked "(fehlt)"; the opened run has `aria-current` with the accent border
- [x] An empty folder shows a hint on the sidecar file the runs leave; unreadable sidecars are counted; a folder that cannot be read shows a `role="alert"` with message, hint and error code
- [x] Opening a run shows a section "Früherer Lauf: song" (the source title) above the main area with preview (play/pause, `aria-pressed`), waveform per stem, "Ordner öffnen" and a close button (`X`, `aria-label`); the asset scope covers only the files of this run (ADR-0022 addendum)
- [ ] The opened run shows preview, waveform and folder only; the analysis and edit tools of the result list, "Zusammen abhören" and "Kombinieren" stay with the run of the current queue file
