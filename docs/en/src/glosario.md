# Glossary

- **ALAC (Apple Lossless Audio Codec):** lossless audio compression format, compatible with iPod Classic and other players.
- **Cover Flow:** visual album view that shows the selected cover centered with a reflection and neighboring covers tilted to the sides.
- **DAAP (Digital Audio Access Protocol):** local network protocol for sharing music libraries between computers.
- **DRM (Digital Rights Management):** usage-restriction encryption (such as FairPlay in `.m4p` files). Sustain-AFC does not play or sync DRM-protected files.
- **FLAC (Free Lossless Audio Codec):** free lossless audio compression format. Sustain-AFC plays it natively and can transcode it on the fly to AAC when syncing to an iPod.
- **Gapless:** continuous playback between consecutive tracks, without artificial silence.
- **Genius / Genius Mixes:** Sustain-AFC's local engine that suggests playlists and continuous mixes based on acoustic and metadata affinity, with no external servers.
- **HashAB:** signature used by nano 6G and 7G to validate their catalogue. Sharing this signature does not mean both models have the same level of testing; check the matrix.
- **iTunesDB / iTunesCDB / iTunesSD:** internal database formats used by different iPod generations (Classic, nano 6G, shuffle 4G).
- **MPRIS:** standard Linux interface (D-Bus) that lets the desktop display the current track, lyrics, and media controls.
- **ReplayGain / Sound Check:** perceived loudness leveling mechanisms. Classic and nano use catalogue fields; shuffle can receive gain baked into the audio copy without modifying the original.
- **Scrobble:** play record of a listened track sent to Last.fm.
- **SQLite (WAL mode):** local database engine where Sustain-AFC stores the library, playlists, and statistics. While operating in WAL mode it creates auxiliary `-wal` and `-shm` files.
- **VoiceOver (iPod shuffle 4G):** locally generated audio clips so the iPod shuffle can announce the track title, artist, and playlist name by voice.
