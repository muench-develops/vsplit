# vsplit

[![CI](https://github.com/muench-develops/vsplit/actions/workflows/ci.yml/badge.svg)](https://github.com/muench-develops/vsplit/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Local stem splitter (vocals, instrumental, drums, bass, …) in Rust with open ONNX models. MCP-first: AI agents use every function natively through the MCP server, alongside a CLI and a desktop app. Everything runs on your machine; no audio leaves it.

Original work built only on open sources, see `docs/adr/0001-original-work.md`.

![The vsplit desktop app](docs/ui/app-21.png)

## Installation

Windows 10/11 x64. From a release: run the NSIS setup or the MSI for the desktop app, or unpack the CLI zip (`vsplit.exe`, `vsplit-mcp.exe`) and check it against `SHA256SUMS.txt`. From source: install Rust (rustup) and Node.js, then build as described under [MCP server](#mcp-server), [CLI](#cli) and in `CONTRIBUTING.md`.

No model is bundled. `vsplit models download spleeter-2stems` (or the model step in the app) fetches a model over HTTPS and checks its SHA-256. **Model licenses differ from the MIT license of the code** (`docs/models.md`, `THIRD_PARTY_NOTICES.md`): the HT-Demucs weights are for research use only and are never distributed; you export them yourself with `tools/export/htdemucs.py --accept-license`.

## Documentation

- Architecture: `docs/architecture.md`
- Decisions: `docs/adr/`
- Models and licenses: `docs/models.md`
- Feature scope: `docs/feature-reference.md`
- Privacy and offline mode: `docs/privacy.md`

## MCP server

`cargo build --release -p vsplit-mcp` builds `target/release/vsplit-mcp`; without arguments it speaks MCP over stdio, with `--http <port>` over Streamable HTTP on `127.0.0.1` only (see the security section in `docs/architecture.md`).

Tools: `list_models` (stems, license, `commercial_use`, installed, default model), `list_stems`, `download_model` (HTTPS, SHA-256 check), `select_model` (default model for the session), `list_output_formats`, `separate_file` (starts a job, returns `job_id`), `job_status`, `wait_job` (waits with progress notifications), `cancel_job`, `pause_job`, `resume_job`.

Every agent host below starts the same stdio server; adjust the paths. `VSPLIT_ALLOWED_DIRS` must name the folders the agent may read songs from and write stems to.

### Claude Code

`.mcp.json` in the project root (or `claude mcp add vsplit --env VSPLIT_ALLOWED_DIRS=C:/Users/<name>/Music -- C:/path/to/vsplit-mcp.exe`):

```json
{
  "mcpServers": {
    "vsplit": {
      "command": "C:/path/to/vsplit/target/release/vsplit-mcp.exe",
      "args": [],
      "env": { "VSPLIT_OFFLINE": "0", "VSPLIT_ALLOWED_DIRS": "C:/Users/<name>/Music" }
    }
  }
}
```

### Pi

Pi has no built-in MCP client; the community extension [pi-mcp-adapter](https://github.com/nicobailon/pi-mcp-adapter) adds one (`pi install npm:pi-mcp-adapter`, review its source first, then restart Pi). It reads the same `mcpServers` format from `.mcp.json` in the project root or from `~/.pi/agent/mcp.json`:

```json
{
  "mcpServers": {
    "vsplit": {
      "command": "C:/path/to/vsplit/target/release/vsplit-mcp.exe",
      "args": [],
      "env": { "VSPLIT_ALLOWED_DIRS": "C:/Users/<name>/Music" }
    }
  }
}
```

### Microsoft Agent Framework

Python, with `MCPStdioTool` ([local MCP tools](https://learn.microsoft.com/agent-framework/agents/tools/local-mcp-tools)); the agent can use any chat client, including a model deployed in Foundry:

```python
from agent_framework import MCPStdioTool

async with MCPStdioTool(
    name="vsplit",
    command="C:/path/to/vsplit/target/release/vsplit-mcp.exe",
    args=[],
    env={"VSPLIT_ALLOWED_DIRS": "C:/Users/<name>/Music"},
) as vsplit:
    result = await agent.run("Split C:/Users/<name>/Music/song.mp3 into vocals and instrumental", tools=vsplit)
```

### Foundry

Agents hosted in the Foundry Agent Service only call remote MCP servers by URL. vsplit-mcp never listens on anything but `127.0.0.1` (off by default), so it is not reachable from there and must not be exposed publicly. Run the agent locally with the Agent Framework as above and point its chat client at the Foundry model; the audio and the separation stay on the machine.

Environment variables: `VSPLIT_OFFLINE=1` blocks every download, `VSPLIT_CACHE_DIR` sets the model cache (default: `%LOCALAPPDATA%\vsplit\cache\models`), `VSPLIT_ALLOWED_DIRS` names the folders `separate_file` reads from and writes to (several separated by `;`; if unset, every path is rejected, ADR-0013).

## CLI

`cargo build --release -p vsplit` builds `target/release/vsplit`, a thin layer over `vsplit-core` (same environment variables `VSPLIT_CACHE_DIR` and `VSPLIT_OFFLINE`; `VSPLIT_ALLOWED_DIRS` applies to the MCP server only).

```powershell
vsplit models list                      # id, stems, license, installed; default model marked "(default)"; an installed htdemucs is the default (ADR-0021)
vsplit models download spleeter-2stems  # HTTPS download with SHA-256 check
vsplit formats                          # wav16, wav24, wav32f, flac
vsplit doctor --out stems [--json]      # CPU, RAM, ONNX providers, model cache, write access, recommendations
vsplit separate song.mp3 --model spleeter-2stems --stems vocals,instrumental --format flac --out stems
vsplit batch "songs/*.mp3" --out stems --naming "{title}/{stem}.{ext}" --jobs 1
vsplit runs stems                       # earlier runs in stems/ and its sub-folders, newest first; deleted stems marked (missing)
```

`batch` takes a folder, a pattern or an M3U/M3U8 playlist, stores the queue as `vsplit-batch.json` in `--out` and, when called again, resumes only unfinished files. Existing files are never overwritten; an error does not stop the remaining files. At the end the JSON report is printed to stdout, exit code `1` if a file failed.

GPU: build with `--features directml` (or `cuda`) and pass `--device directml`; without a matching device it runs on the CPU with `note: …` on stderr (`docs/gpu.md`).

`separate` shows progress on stderr and prints the written files (stems and sidecar) line by line to stdout. Without `--model`, `--stems`, `--format` the default model, all stems of the model and the bit depth of the source apply; `--out` (default `.`) is created if needed, existing files are replaced only with `--overwrite`.

Exit codes: `0` success, `1` command failed (message on stderr, e.g. missing file, unknown model, offline), `2` invalid arguments. With `1` the message is followed by a `hint: …` line with the recommended action.

Desktop app (Tauri 2, `ui/`): `cd ui; npm ci; npm run tauri dev` starts it, `npm test` tests the selection logic, `cargo test --manifest-path ui/src-tauri/Cargo.toml` the commands (separate Cargo package, ADR-0018).

## Release

Releases are published by the maintainer. A release consists of:

| Artifact | Built with | Output |
| --- | --- | --- |
| Desktop app, MSI | `cd ui; npm ci; npm run tauri build` | `ui/src-tauri/target/release/bundle/msi/vsplit_<version>_x64_en-US.msi` |
| Desktop app, NSIS setup | same build | `ui/src-tauri/target/release/bundle/nsis/vsplit_<version>_x64-setup.exe` |
| CLI and MCP server | `cargo build --release -p vsplit -p vsplit-mcp` | `vsplit-<version>-windows-x64.zip` with `target/release/vsplit.exe`, `target/release/vsplit-mcp.exe`, `LICENSE`, `docs/models.md` |

Each artifact is listed with its SHA-256 (`Get-FileHash -Algorithm SHA256`) in `SHA256SUMS.txt`. The installers are not code-signed, so Windows SmartScreen warns on first start. ONNX Runtime is linked statically; no model is bundled, models are downloaded at runtime with SHA-256 check (`docs/models.md`). The executables need the Microsoft Visual C++ Redistributable x64 (`MSVCP140.dll`) installed and load `DirectML.dll` from `System32` of current Windows 10/11; the installers ship neither. The NSIS setup and the MSI install the WebView2 runtime if it is missing.

## Workflow

- Contributions: `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`; security reports: `SECURITY.md`.
- Feature branches with pull requests, never directly on `main`, no merge without approval.
- CI: MegaLinter, Trivy (fs), editorconfig-checker, Rust (build/test/clippy/fmt/deny), UI.
- Rules for coding agents: `CLAUDE.md`.

## License

The code is licensed under the MIT License, see [`LICENSE`](LICENSE). Model weights are not part of it and carry their own licenses, see [`docs/models.md`](docs/models.md). The HT-Demucs weights (`htdemucs`, `htdemucs-6s`) are released for research purposes only; they are never distributed with this repository or its releases.
