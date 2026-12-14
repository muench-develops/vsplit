# Contributing

Thanks for helping. Please read this page and the [code of conduct](CODE_OF_CONDUCT.md) first. Security issues go through [SECURITY.md](SECURITY.md), not public issues.

## Ground rules

- **Original work.** Contribute only your own code. Technical sources are papers, open models with a documented license and library documentation; no code, constants or designs copied from other products, no reverse engineering (`docs/adr/0001-original-work.md`).
- **MCP-first.** A new capability is a `vsplit-core` function plus an MCP tool with a test through the MCP server; the CLI and the desktop app are thin layers over `core` (`docs/adr/0004-mcp-first.md`).
- **Tests first.** Write a failing test, then the smallest code that passes it. No feature without a test.
- **No model weights in the repo.** Models are downloaded at runtime with a SHA-256 check or exported locally. A new model needs its source and license in `docs/models.md` and a fixed SHA-256 in `models.toml`.
- Fundamental decisions get an ADR in `docs/adr/` (next free number, same format).

## Build and test (Windows, PowerShell)

Requirements: Rust (stable, via rustup), a current Node.js LTS, and for the desktop app the Tauri 2 prerequisites.

```powershell
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo deny check                        # cargo install --locked cargo-deny
npx --yes editorconfig-checker
npx --yes markdownlint-cli2 "**/*.md" "#target" "#node_modules"
node --test tools/ui/ tools/notices/
cd ui; npm ci; npm test; npm run build; cd ..
cargo test --manifest-path ui/src-tauri/Cargo.toml   # the UI crate is outside the workspace (ADR-0018)
```

Tests that need downloaded models are marked `#[ignore]`; run them with `cargo test --workspace -- --ignored` once the models are installed.

After changing dependencies, regenerate `THIRD_PARTY_NOTICES.md` with `node tools/notices/generate.mjs`.

## Exporting models

Some models have no trustworthy ONNX download and are exported locally with [uv](https://docs.astral.sh/uv/) (`tools/export/README.md`):

```powershell
uv run tools/export/umx_hq.py                               # Open-Unmix UMX-HQ, MIT
uv run tools/export/htdemucs.py --model htdemucs --accept-license   # research-only weights, never redistribute
vsplit models import umx-hq <file.onnx>
```

The exported files must never be committed or attached to issues and pull requests.

## Branches, commits and pull requests

- Branch from `main`: `feat/<issue>-<short-name>` or `fix/<issue>-<short-name>`. Never push to `main`.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org/) in English (`feat(core): …`, `fix(ui): …`).
- Code, comments and documentation are in English.
- Open a pull request with `Closes #<issue>`, a short summary and the result of the checks above. CI must be green and a maintainer must approve before merge.
