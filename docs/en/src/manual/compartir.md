# Library sharing and Google Cast

Sustain-AFC works completely offline, but includes two optional features to listen to your library on other devices on your local network.

## Local network library sharing (DAAP)

You can share your library with other **DAAP**-compatible clients on your home network, with automatic discovery via **Avahi** / mDNS.

1. Open **Preferences → Sharing**.
2. Enable **Share my library on the local network**.
3. Choose whether to share the entire library or only specific playlists, and whether you want to protect it with a password.
4. Click **Apply sharing settings**.

For network discovery, install `avahi-daemon` and `avahi-utils` (they are suggested packages, not mandatory dependencies).

The Avahi publisher follows Sustain-AFC's lifecycle: when you close the app, the announcement disappears automatically from the network.

## Output to Google Cast / Android TV

Sustain-AFC can stream audio directly to **Google Cast** or **Android TV** receivers on your local network:

1. Click the **Audio output (Google Cast)** button in the top bar.
2. Choose a receiver discovered on your network (you can also set a default one).
3. Sustain-AFC starts a temporary local server only to deliver the track to the chosen receiver. From the main window you can control pause, skip, and volume.

> **Evidence note:** Google Cast support is implemented and covered by automated tests, but on physical hardware it may vary depending on the receiver and your local firewall configuration.
