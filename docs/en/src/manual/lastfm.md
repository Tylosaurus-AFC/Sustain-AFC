# Built-in Last.fm

Sustain-AFC includes native support for **Last.fm**, with no external daemons or scripts. It is completely optional: if you do not connect an account, the app never communicates with Last.fm.

To save the session you need to install `libsecret-tools` and a compatible keyring (for example, `gnome-keyring`). These are optional requirements for this integration.

## Set up your account

1. Open **Preferences → Online** (**Last.fm** section).
2. Click **Connect**. Your browser will open to authorize the app on the official Last.fm site.
3. Once you authorize access, return to Sustain-AFC and click **I have authorized** to complete linking. The session key is stored in the system keyring (`libsecret` / `secret-tool`), never in plain text.

![Last.fm section in Preferences → Online](../assets/capturas/preferencias-lastfm.png)

## What it sends and how it works

- **Now Playing:** optional; tells Last.fm which song is currently playing.
- **Immediate scrobble:** records the song once it passes the usual listening threshold.
- **Offline queue (SQLite):** if you listen to music without internet, plays are saved in a local queue and sent automatically in batches of up to 50 when the connection returns.
- **iPod plays:** when reading statistics from your iPod, new plays are also queued for Last.fm without duplicate submissions.
- **Skip local mute and voice memos:** you can skip plays while volume is muted; in addition, *Voice Memos* and *Podcasts* are never sent.

In **Preferences → Online** you will see the connection status, how many scrobbles are pending, the last submission sent, and the **Disconnect** button if you want to unlink your account.
