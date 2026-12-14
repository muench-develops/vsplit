# ADR-0023: System notifications through the official Tauri notification plugin

- Status: Accepted
- Date: 2026-12-13

## Context

Users want a local system notification when a separation or a batch ends while the app window has no focus. The webview's own `Notification` API is not reliable in a Tauri window (WebView2, WKWebView and WebKitGTK handle permissions and app identity differently). The official plugin `tauri-plugin-notification` (Tauri project, `Apache-2.0 OR MIT`) shows native notifications on Windows, macOS and Linux and replaces `window.Notification` in the webview with a call to its `notify` command.

## Decision

- The UI crate uses `tauri-plugin-notification` 2 and the frontend `@tauri-apps/plugin-notification` 2. `cargo deny check` stays green.
- The capability `default.json` grants only `notification:allow-notify` and `notification:allow-is-permission-granted` (the latter is called by the plugin's webview script on macOS and Linux). Scheduling, channels, actions and listeners stay denied.
- The frontend sends a notification only when the setting "Benachrichtigen, wenn fertig" is on (saved in `localStorage`, default on) and `document.hasFocus()` is false. A cancelled job or batch sends nothing.
- No network connection is involved; the plugin talks to the operating system's notification service only.

## Consequences

- On Linux the plugin pulls in `notify-rust` and `zbus` (D-Bus), which grows the lock file but not the Windows build.
- MCP clients are unaffected; they learn about the end through `wait_job`, `job_status` and `batch_status`.
- An unsigned development build may show the notification under a generic app name on Windows until the app is installed.
