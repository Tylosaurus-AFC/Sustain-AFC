# Library Sharing and Google Cast

## Local Network Sharing (DAAP)

Enable **Share my library on the local network** in **Preferences → Sharing**. Discovery uses **Avahi** (mDNS), and the publisher automatically shuts down when Sustain-AFC exits.

## Google Cast / Android TV

Click the **Audio Output / Cast** button in the top bar to stream tracks to discovered Google Cast or Android TV receivers on your local network via a temporary local server.

> *Evidence note:* Google Cast output is implemented and covered by automated tests; real-world behavior may vary depending on receiver firmware and local firewall rules.
