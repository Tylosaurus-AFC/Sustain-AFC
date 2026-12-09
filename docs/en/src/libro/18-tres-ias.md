# 18. Three AIs and a Human

Since private development began on November 26, 2026, the project has combined human decisions with work by Claude, Codex, and Gemini. These tools contributed code, tests, diagnostics, and documentation. That does not make every implemented feature physically verified.

## Division of work

The human author set product priorities, connected devices, supplied observations, and decided what to keep. Claude acted as lead developer and coordinator, assigning tasks, reviewing changes, and integrating branches. Codex and Gemini received complete engineering tasks, including investigation, implementation, builds, and tests.

The history records work on synchronization, volume, audio recovery, interface, and documentation. We avoid assigning an entire subsystem to one agent: changes were shared and reviewed later.

## Worktrees and cross-review

Git worktrees separated tasks, with separate build copies in a Debian 13 chroot. This prevents tasks from writing the same working files simultaneously, but does not itself prevent integration errors.

The intended workflow included investigation, automated tests, diff review, and integration. Physical verification was a separate stage and remains open for several features. The [Compatibility Matrix](../compatibilidad.md) identifies them.

## Documented mistakes

The private history and development plan record specific cases:

- On December 2, Last.fm work was left partial when Codex exhausted its quota. A later change completed the migration 45 correction and batch sending.
- Suspend audio recovery needed a missing field added before it compiled.
- Classic video preparation received a correction measuring the final AAC true peak. File-generation evidence does not replace listening on the device.
- The incoming folder on CIFS needed periodic checks because changes from another computer did not generate the expected events.
- The Avahi publisher needed its lifetime tied to the application process to avoid lingering announcements after an abnormal exit.

These records establish specific changes and problems; they do not show that every branch received complete human testing before integration.

## Responsibility and evidence

AIs helped write and review; product decisions and acceptance belonged to the author. Automated tests verify the cases they execute. Simulations, generated files, and physical checks have different scopes. Documenting those differences is part of the work.
