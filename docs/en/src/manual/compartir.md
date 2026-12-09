# Library Sharing and Google Cast

## Local Network Sharing (DAAP)

Enable **Share my library on the local network** in **Preferences → Sharing**. Choose the entire library or selected playlists, optionally require a password, then click **Apply sharing settings**. Install `avahi-daemon` and `avahi-utils` for discovery; these are optional package suggestions. Discovery uses **Avahi** (mDNS), and the publisher automatically shuts down when Sustain-AFC exits.

## Google Cast / Android TV

Click the **Audio output (Google Cast)** button in the top bar to stream tracks to discovered Google Cast or Android TV receivers on your local network via a temporary local server.

> *Evidence note:* Google Cast output is implemented and covered by automated tests; real-world behavior may vary depending on receiver firmware and local firewall rules.
