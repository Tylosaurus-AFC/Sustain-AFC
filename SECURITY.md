# Security Policy

## Supported Versions

Security fixes are applied to the latest published release of Sustain-AFC on Debian 13 (`amd64`).

| Version | Supported |
|---|---|
| `1.0.0-beta.1` (latest beta) | Yes |
| Older snapshots | No |

## Reporting a Vulnerability

If you discover a security vulnerability (for example: path traversal during library import or iPod sync, unsafe handling of untrusted metadata/DAAP/podcast feeds, credential leakage in Last.fm integration, or memory safety issues in FFI wrappers):

1. **Do not open a public GitHub issue** with exploit details.
2. If the repository has Private Vulnerability Reporting enabled, use `Security` → `Advisories` → `Report a vulnerability`. If that action is unavailable, open an issue requesting a private reporting channel, without exploit details or sensitive data.
3. Include a clear description, affected component/file if known, steps to reproduce, and potential impact.

## Scope & Threat Model

Sustain-AFC is a local-first desktop application. Key security boundaries include:

- **Filesystem integrity:** Validate library organization and iPod write paths against their intended roots; treat user-selected source files and symlinked media separately.
- **Untrusted media & feeds:** Parsing audio tags, iTunes XML files, RSS podcast feeds, and DAAP responses must fail safely without panics or arbitrary file writes.
- **Credentials:** Last.fm session keys are stored via the system secret service (`libsecret` / `secret-tool`), never logged or written to plain-text reports.
- **Unsafe code:** Restricted to minimal, audited FFI boundaries (`crates/hashab`, `crates/i18n`, `crates/app_runtime::priority`).
