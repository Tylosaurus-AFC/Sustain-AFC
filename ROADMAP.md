# Roadmap

Sustain-AFC prioritizes stability, data safety, and real-world daily usability on Linux over rapid feature churn.

## Current Focus (`1.0.0` betas)

- Stabilize the first public Debian 13 (`amd64`) `.deb` release.
- Complete bilingual documentation (User Manual + Technical Book) and replace placeholder screenshots with clean, synthetic-library captures.
- Expand automated tests and hardware verification notes in the Compatibility Matrix.
- Polish edge cases in iPod Classic, nano 6G, and shuffle 4G synchronization reported by early testers.

## Near-Term Goals

- **iPod hardware breadth:** Community-verified reports for additional iPod Classic / Video / nano revisions, strictly gated by evidence.
- **Packaging:** Cleaner Debian dependency hygiene and reproducible release builds; explore Flatpak or AppImage only if USB/iPod mount access remains reliable.
- **Technical debt:** review advisories against the locked dependency graph before each release and evaluate dependency replacements as needed; physically verify open items listed in the Compatibility Matrix.
- **Library & UI refinements:** Continued accessibility, keyboard navigation, and touch ergonomics improvements for compact laptop screens (1366×768 and up).

## Explicitly Out of Scope

- **Windows and macOS builds:** Sustain-AFC is a Linux-native GTK4/GStreamer application.
- **iOS devices (iPhone, iPad, iPod touch):** Different protocols and sandboxing; out of scope.
- **DRM circumvention or Apple Music streaming:** Sustain-AFC only manages DRM-free local files.
- **Telemetry, mandatory accounts, or cloud lock-in:** Out of scope. Optional services such as Last.fm use their own accounts.
