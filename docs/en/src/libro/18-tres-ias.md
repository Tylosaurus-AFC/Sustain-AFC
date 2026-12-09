# 18. Three AIs and a Human

This project was not built in the traditional way, and hiding that would be dishonest. Between November 26 and December 2026, Sustain-AFC was developed by **one human product owner and hardware tester** coordinating **three AI coding agents** with distinct roles.

## Division of Labor

- **The project author (human):** defined the problem, chose every product and UX priority, plugged in the physical iPods, listened to albums, caught audio clipping on real hardware, tested the 1366×768 touchscreen, and accepted or rejected every change.
- **Claude:** served as lead developer and technical coordinator — planning phases, splitting tasks, reviewing diffs, merging branches into `master`, building Debian 13 `.deb` packages in a chroot, and enforcing data-safety rules.
- **Codex:** handled heavy engineering tasks in isolated Git worktrees — much of the iPod sync engine, Sound Check projection, nano 6G space substitution, automated test suites, Genius fixes, and the core technical chapters of this book.
- **Gemini:** took complete UI, utility, and editorial tasks in its own worktree — the optimized Visualizer, initial Google Cast output, Voice Memos media kind, finishing Last.fm when another agent hit its weekly quota, and the public documentation, website, and narrative chapters.

## Real Mistakes Along the Way

This was not a flawless machine. Real agent failures had to be caught and fixed:

- **Mid-task quota exhaustion:** on December 2, Codex hit its weekly limit mid-way through built-in Last.fm (`94003c6`), leaving SQLite migration 45 incomplete until another agent picked up the branch and finished batching (`2b72e55`).
- **Merge breakages:** fast concurrent merges occasionally dropped a struct field (such as `01053d6` in suspend audio recovery).
- **Hardware reality checks:** unit tests passed while real iPod Classic video audio clipped above `0 dBTP` (`910852a`), while CIFS network folders failed to emit `inotify` events (`ebecc9a`), and while Avahi publishers lingered after unclean exits (`a505081`).

## What the AIs Did Not Decide

The AIs typed Rust, CSS, tests, and Markdown at high speed, but they did **not** make the human decisions: rescuing 745 iPod-only songs before touching anything, dropping Windows to focus on Debian 13, choosing the clean vinyl icon (`921d7ef`), or judging whether the app actually felt right during an hour of real listening. Responsibility for data and final physical verification stayed human from start to finish.
