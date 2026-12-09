# iPod Synchronization

Sustain-AFC uses **conservative defaults**: it never writes to an iPod on plug-in and always presents a preview before applying changes.

> Check the [Compatibility Matrix](../compatibilidad.md) before connecting your model, and always keep an external backup of your music.

1. **Connect:** plug in your iPod via USB and let Linux mount it. It appears under **Devices** in the sidebar.
2. **Read-only stats import:** pull back play counts, skip counts, and star ratings from the iPod into SQLite without modifying the device.
3. **Configure sync:** choose music/playlists, optional on-the-fly transcoding (e.g., FLAC/ALAC → AAC with local cache), Sound Check projection, VoiceOver (shuffle 4G), podcasts, audiobooks, videos (Classic), and Info (contacts/calendars/notes).
4. **Preview:** inspect exact additions, transcodes, removals, and space usage (including space-aware substitution on tight devices like nano 6G).
5. **Automatic backup & Sync:** before writing, Sustain-AFC saves a pre-sync backup of the iPod database. Always click **Eject** before unplugging.

![iPod device panel in Sustain-AFC](../assets/capturas/panel-ipod.png)
