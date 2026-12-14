# CLAUDE.md

Project: **vsplit**, a local stem splitter (vocals, instrumental, drums, bass, …) in **Rust** with open ONNX models. **MCP-first**: every function is available first as a library function in `core` and as a tool in the native MCP server, then in the CLI and UI.

Docs: `docs/architecture.md`, ADRs in `docs/adr/`, models and licenses in `docs/models.md`, feature scope in `docs/feature-reference.md`.

## Original work (binding)

- All code, constants and designs are written for this project.
- The technical basis is exclusively open sources: papers, open models with a documented license (see `docs/models.md`), documentation of crates/libraries.
- No decompiling, disassembling or reverse engineering of third-party software.
- If it is unclear whether a source is permitted: **do not use it**, ask the maintainer.

## Way of working (binding)

1. Documentation, code, comments, commits, issues and PRs: **English** (Conventional Commits).
2. **TDD**: first a failing test, then the smallest code that makes it pass, then refactoring. No feature without a test.
3. **Clean code**, small functions, clear names, no dead abstractions (Ponytail: smallest correct change).
4. **MCP-first**: new capability = `core` API + MCP tool (+ test through the MCP server). CLI and UI are thin layers over `core`.
5. Fundamental decisions as an ADR in `docs/adr/` (next free number, same format as the existing ADRs).
6. One feature branch per ticket (`feat/<nr>-<short-name>`, `fix/...`). Never commit or push to `main`. PR with `Closes #<nr>`.
7. Models are **never** committed to the repo. Download at runtime with SHA-256 check; the license of every model is in `docs/models.md` and in the registry manifest.
8. Be economical with tokens: use Graphify/RTK, no huge outputs, run tests selectively.

## UI and design

For **every** UI or design task (concept, colors, typography, components, screens) the globally installed skill **ui-ux-pro-max** (`~/.claude/skills/ui-ux-pro-max`) is mandatory: first generate a design system from it (product type: audio/creator tool, desktop app), result in `docs/ui/design-system.md`, then implement it and tick off the pre-delivery checklist. Also available: `design-system`, `ui-styling`. Own design, no borrowing from the layout of third-party products.

## Commands (Windows, pwsh)

```powershell
$env:PATH += ";$env:USERPROFILE\.cargo\bin"
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo deny check                        # cargo install --locked cargo-deny
npx --yes editorconfig-checker
npx --yes markdownlint-cli2 "**/*.md" "#target" "#node_modules"
node --test tools/ui/                   # contrast check of the UI design tokens
cd ui; npm ci; npm test; npm run build; cd ..   # UI frontend (Vitest, tsc, Vite)
cargo test --manifest-path ui/src-tauri/Cargo.toml   # UI crate is outside the workspace (ADR-0018); same for clippy/fmt/deny
docker run --rm -v "${PWD}:/src" aquasec/trivy:latest fs --scanners vuln,secret,misconfig --severity HIGH,CRITICAL /src   # only when Docker is running
```

## CI

`.github/workflows/ci.yml`: editorconfig-checker, Trivy (fs), MegaLinter, plus the Rust job (build/test/clippy/fmt).

## Security

- No secrets in the repo. Downloads only over HTTPS and with a checksum.
- MCP HTTP transport only on `127.0.0.1`, off by default.
- Validate paths from MCP calls (no path traversal, only permitted input/output folders).
