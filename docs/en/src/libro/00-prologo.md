# 00. Prologue: Why on Earth Are We Still Using iPods?

It is a fair question in 2026. Any modern phone has more storage than an iPod Classic, plays lossless audio, and streams nearly the entire recorded history of music for a monthly fee. Why bother keeping a click-wheel player, a tiny touch square, or a screenless clip alive?

The answer is not cheap nostalgia — though there is affection in it. The answer is control.

An iPod has no notifications, never asks you to sign in every thirty days, never removes an album because a regional license expired, and never silently swaps your 1994 master for a loud remaster. When you press *Play* on an iPod Classic, a 6th-generation nano, or a 4th-generation shuffle, it plays the exact file you put there, with the rating you gave it, inside the smart playlist you built ten years ago.

The hardware was never the problem. The ecosystem around it aged out: iTunes disappeared on macOS and ossified on Windows, and on Linux most classic players either stalled or never solved modern two-way sync (reading play counts and ratings back, transcoding FLAC on the fly without touching originals, generating VoiceOver for a shuffle, or signing a nano 6G database).

This project began on **November 26, 2026**, with a concrete goal: give a real music library and three real iPods (**Classic**, **nano 6G**, and **shuffle 4G**) a reliable home on Linux — Debian 13 running on a modest Lenovo 300e laptop with a Celeron N5100, 8 GB of RAM, and a 1366×768 touchscreen.

This book documents that journey honestly: the real Rust architecture, the dead ends, the physical hardware tests, and the limitations that still remain.
