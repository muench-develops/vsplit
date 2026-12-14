# ADR-0022: UI preview plays written stems over the Tauri asset protocol

- Status: Accepted
- Date: 2026-12-13

## Context

The app needs previewing single stems in the result list. The webview cannot read local files on its own. Options: send the file bytes over a Tauri command (whole WAV files through the IPC, no seeking without loading everything), or play them over the Tauri asset protocol (`asset://`, streamed with range requests). The asset protocol, once enabled, lets the webview read every file inside its scope, so the scope is the security boundary.

## Decision

- The asset protocol is enabled with an **empty static scope** (`tauri.conf.json`), and the Cargo feature `protocol-asset` is on.
- After a successful `separate`, the command adds exactly the written **audio** outputs (`commands::playable`, extensions from `AUDIO_EXTENSIONS`) to the scope with `allow_file`. Sidecars such as `run_info.json` and every other path stay unreadable.
- The CSP allows `media-src asset: http://asset.localhost` only; images, scripts and fetches keep their old sources.
- The frontend has one `<audio preload="none">` element: one stem at a time, no autoplay, stopped when the file changes or a new run starts.

## Consequences

- Seeking and long files work without copying the audio through the IPC.
- Scope entries live as long as the app process; they only ever cover audio files of vsplit runs: files the app wrote itself, or the files of an earlier run the user opened (below).
- A file the user deletes or replaces after the run fails to play with a visible notice; nothing else is affected.

## Addendum: opening an earlier run

"Frühere Läufe" opens a run that a `<title>.vsplit.json` sidecar records in a folder the user chose in the native dialog. The `open_run` command finds the run again through `core::list_runs` and adds to the scope only that run's stem files that exist, have an audio extension and lie inside the chosen folder after canonicalization; a `..` or absolute path in a sidecar that points outside the folder is not added. Sidecars and all other files stay unreadable.
