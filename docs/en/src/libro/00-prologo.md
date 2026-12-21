# 00. Prologue: Why on earth are we still using iPods?

The question seems fair in 2026. A modern phone has more storage than an iPod Classic, plays lossless audio, and carries the entire music industry catalogue in your pocket for a monthly fee. Why bother reviving a player with a click wheel, a modified solid-state drive, or a screenless clip?

The answer is not cheap nostalgia, though there is affection in it. It is control.

An iPod has no notifications, does not ask you to sign in every thirty days, does not delete an album because a license expired in your country, and does not swap a 1994 album for a remastered version without telling you. When you press *Play*, it plays locally stored files. Features vary by model: the shuffle has no star ratings or smart-rule engine, so it receives already evaluated playlists.

The problem was never the iPods. The problem was that the ecosystem keeping them alive aged or disappeared:

- A workflow built around iTunes does not carry over to Linux automatically.
- We needed to bring together in a single app counter reading, ratings (where they exist), conversion without touching originals, VoiceOver for the shuffle, and nano 6G catalogue signing.
- Anyone migrating to Linux faced an uncomfortable choice: keep a virtual machine just to plug in the iPod, or accept losing years of listening history.

This project began on **November 26, 2026**, with a concrete goal: give a real music library and three real iPods that still had plenty of life left—a **Classic**, a **nano 6G**, and a **shuffle 4G**—a worthy home on Linux (Debian 13 on a modest laptop, a Lenovo 300e with a Celeron N5100, 8 GB of RAM, and a 1366×768 touchscreen).

What started as "let's see if we can adapt a free player so we don't lose iPod play counts" turned into a deep dive into SQLite databases, Apple binary formats, cryptographic signatures, loudness psychoacoustics, speech synthesis, a local Genius engine, and Debian packaging.

This book documents that journey without sugarcoating it. Each chapter distinguishes between implementation, automated tests, file validation, and physical tests. The [compatibility matrix](../compatibilidad.md) defines the evidence by model and feature. If you have ever pried open an iPod with a plastic spudger or lost data because an update wiped your play counts, you are home.
