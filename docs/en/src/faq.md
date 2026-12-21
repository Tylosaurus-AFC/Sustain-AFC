# Frequently asked questions (FAQ)

### Is Sustain-AFC iTunes or made by Apple?
No. Sustain-AFC is an independent open-source project (`GPL-3.0-or-later`), with no affiliation with Apple Inc. It brings back the classic local library and iPod sync workflow on Linux.

### What is the difference between Sustain and Sustain-AFC?
Sustain (`open-sustain/sustain`) is the original project created by AnnoyingTechnology and contributors. Sustain-AFC starts from its commit `b3a41491b0eb2cf8845c718fce49b2284da2032a` (November 25, 2026) and adds two-way iPod sync (Classic, nano 6G, shuffle 4G), offline Genius and Genius Mixes, Cover Flow, album ratings, built-in Last.fm, VoiceOver, and Debian 13 packaging. See `ORIGIN.md` for full details.

### Will there be a Windows or macOS version?
No. Sustain-AFC is Linux-only (GTK4 + GStreamer, with Debian 13 `amd64` as the reference platform). Windows and macOS are out of scope.

### Does Sustain-AFC modify or delete my music files?
By default, **no**. With **Organize my library** off, which is the default, it never moves, renames, or copies files. Listening statistics (play counts, skips, and dates) live only in SQLite; star ratings are editable metadata that can be written back to file tags if you enable tag writing. Writing to iPods is also disabled by default.

### Can I sync an iPhone, iPad, or iPod touch?
No. Those devices use completely different protocols from classic USB Mass Storage iPods.

### Does it include iPod games or Apple firmware?
No. Sustain-AFC never distributes firmware, cryptographic keys, or commercial iPod games.

### Do I need an internet connection or an account to use it?
No. It works 100% offline. Online services (Last.fm, MusicBrainz, AcoustID, LRClib) are optional and stay disabled until you configure them.
