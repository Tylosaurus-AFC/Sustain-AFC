# Security Policy

## Supported Versions

Security fixes are applied to the latest published release of Sustain-AFC on Debian 13 (`amd64`).

| Version | Supported |
|---|---|
| `0.11.x` (latest beta) | Yes |
| Older snapshots | No |

## Reporting a Vulnerability

If you discover a security vulnerability (for example: path traversal during library import or iPod sync, unsafe handling of untrusted metadata/DAAP/podcast feeds, credential leakage in Last.fm integration, or memory safety issues in FFI wrappers):

1. **Do not open a public GitHub issue** with exploit details.
2. Use **GitHub Private Vulnerability Reporting** on the repository (`Security` → `Advisories` → `Report a vulnerability`).
3. Include a clear description, affected component/file if known, steps to reproduce, and potential impact.

## Scope & Threat Model

Sustain-AFC is a local-first desktop application. Key security boundaries include:

- **Filesystem integrity:** Hard-link moves, tag mirroring, and iPod writes must never escape the configured library or mount root.
- **Untrusted media & feeds:** Parsing audio tags, iTunes XML files, RSS podcast feeds, and DAAP responses must fail safely without panics or arbitrary file writes.
- **Credentials:** Last.fm session keys are stored via the system secret service (`libsecret` / `secret-tool`), never logged or written to plain-text reports.
- **Unsafe code:** Restricted to minimal, audited FFI boundaries (`crates/hashab`, `crates/i18n`, `crates/app_runtime::priority`).
