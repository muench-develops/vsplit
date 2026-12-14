# Security policy

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub: open the repository's **Security** tab and choose **Report a vulnerability** (private vulnerability reporting). Do not open a public issue, pull request or discussion for a suspected vulnerability.

Please include the affected version or commit, the steps to reproduce and the impact you expect. You will get an answer in the advisory thread; fixes are released as soon as they are ready and credited if you wish.

## Supported versions

Only the latest release and the `main` branch receive security fixes.

## Scope

In scope are the code in this repository (`vsplit-core`, the CLI, the MCP server, the desktop app) and its build and release workflow. Notable boundaries the project defends (`docs/architecture.md`):

- The MCP server only reads and writes inside `VSPLIT_ALLOWED_DIRS` (no path traversal).
- The MCP HTTP transport listens on `127.0.0.1` only and is off by default.
- Models are downloaded over HTTPS only and installed only if the SHA-256 matches the manifest.

Out of scope: vulnerabilities in third-party models or dependencies themselves (report them upstream), and attacks that need an already compromised local account.
