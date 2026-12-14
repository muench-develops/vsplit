# ADR-0007: Desktop UI with Tauri 2

- Status: Accepted
- Date: 2026-12-12

## Context

The UI should look good and follow the design system from ui-ux-pro-max, which mainly supports web stacks.

## Decision

Tauri 2 with a TypeScript frontend (React + Vite + Tailwind). The UI calls `vsplit-core` through Tauri commands. The alternative egui was rejected because styling and design system tooling are much better in the web stack. The UI comes only once core, MCP and CLI are in place.

## Consequences

- Small binary thanks to the system WebView (WebView2 on Windows).
- Design system from ui-ux-pro-max in `docs/ui/design-system.md`.
