# Frequently Asked Questions (FAQ)

### Is Sustain-AFC affiliated with Apple or iTunes?
No. Sustain-AFC is an independent `GPL-3.0-or-later` project with no affiliation with Apple Inc.

### What is the difference between Sustain and Sustain-AFC?
Sustain (`open-sustain/sustain`) is the upstream project by AnnoyingTechnology and contributors. Sustain-AFC starts from commit `b3a41491b0eb2cf8845c718fce49b2284da2032a` (Nov 25, 2026) and adds two-way iPod sync (Classic, nano 6G, shuffle 4G), offline Genius & Genius Mixes, Cover Flow, album ratings, built-in Last.fm, VoiceOver, and Debian 13 packaging. See `ORIGIN.md`.

### Will there be a Windows or macOS build?
No. Linux only (Debian 13 `amd64` reference).

### Does Sustain-AFC modify or delete my music files?
Not by default. The default mode is *Don't touch my files*, and listening statistics live in SQLite. Ratings may be mirrored to file tags if you explicitly enable tag writing. iPod writing is also disabled by default.

### Are iPhone, iPad, or iPod touch supported?
No. Only USB Mass Storage classic iPods listed in the Compatibility Matrix.

### Does it include Apple firmware or iPod games?
No. Sustain-AFC never distributes proprietary firmware, keys, or commercial games.
