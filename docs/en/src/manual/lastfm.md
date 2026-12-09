# Built-in Last.fm

Last.fm scrobbling is built into Sustain-AFC and strictly opt-in.

1. Open **Preferences → Online** and click **Connect to Last.fm**.
2. Authorize in your browser; the session key is stored securely in your desktop keyring (`libsecret` / `secret-tool`).
3. Supports optional **Now Playing**, immediate scrobbling, an offline **SQLite queue** (batched up to 50 scrobbles when back online), and iPod play-count scrobbling with duplicate protection.
4. Voice Memos, Podcasts, and optionally muted local playback are excluded.

![Last.fm section in Preferences → Online](../assets/capturas/preferencias-lastfm.png)
