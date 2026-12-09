# Contributing to Sustain-AFC

Thank you for your interest in contributing to Sustain-AFC! Bug reports, hardware compatibility reports, translations, documentation improvements, and code pull requests are all welcome.

## How Development and Public Releases Flow

Sustain-AFC is maintained through a private development repository (`Sustain300e`) and published cleanly to this public repository (`Sustain-AFC`).

When you submit a Pull Request here on GitHub:

1. Maintainers review and test your PR in the public repository.
2. Once approved, your commits are integrated into the private development branch **preserving your original Git authorship (`Author:` name and email)** and then published back to `Sustain-AFC` in the next release or synchronization.
3. You are never asked to sign away copyright; all contributions are accepted under the project's **GPL-3.0-or-later** license.

## Ways to Contribute

- **Report bugs:** Open an issue with your Linux distribution, Sustain-AFC version, steps to reproduce, and expected vs. actual behavior. Never attach personal credentials or copyrighted audio files.
- **Hardware reports:** If you test an iPod model, tell us the exact model/generation, capacity, firmware version, and what worked or failed. Distinguish between *read-only* tests and *write* tests.
- **Documentation & translations:** Help improve the manual, the technical book (`docs/es/` and `docs/en/`), or UI translations in `po/`.
- **Code:** Fix bugs or implement features aligned with the [ROADMAP.md](ROADMAP.md).

## Code Guidelines

- **Platform scope:** Linux only (Debian 13 `amd64` is the reference target). Windows and macOS support are out of scope.
- **Safety & lints:** `unsafe` code is denied across the workspace (`unsafe_code = "deny"`). Run the locked workspace tests in an isolated display/session bus and Clippy with `-D warnings`, as shown in the build guide.
- **Privacy & defaults:** Never add telemetry, phone-home behavior, or destructive defaults. iPod writing must remain disabled by default, with explicit enablement, preview confirmation, and a complete verified backup before synchronization.
- **UI & i18n:** User-facing strings in Rust code must be in English wrapped in `gettext(...)` (or `tr_format!(gettext("..."), ...)`), with Spanish translations updated in `po/es.po` without duplicate `msgid` entries.
- **No DRM / proprietary blobs:** Do not submit DRM bypasses, proprietary firmware, keys, or copyrighted assets.

## Building Locally

See [Building from Source](docs/en/src/desarrollo.md) for Debian 13 build dependencies and Cargo commands.

## Code of Conduct

Participation in this project is governed by our [Code of Conduct](CODE_OF_CONDUCT.md).
