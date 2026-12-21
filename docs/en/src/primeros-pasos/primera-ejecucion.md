# First run

When you open Sustain-AFC for the first time, you will see a clean window: the sidebar on the left, the main area in the center, and the playback controls at the top. The library stays empty until you tell it where your music is.

![First run screen of Sustain-AFC](../assets/capturas/primera-ejecucion.png)

## Step 1: Choose your library folder

1. Open **Preferences** with the settings button or `Ctrl+,`.
2. Go to the **Advanced** tab.
3. Under **Library path**, click the folder picker and choose where you store your audio files.

## Step 2: Understand the two library modes

The **Organize my library** switch (in **Preferences → Advanced**) defines how Sustain-AFC treats your files:

- **Off** *(default)*: reads and indexes your songs where they already are, without moving or renaming them. Writing tags has a separate permission, also disabled by default. This is the safest option if you already have your own folder layout or if your music is on a read-only drive.
- **On**: copies new files into the library folder using the `Artist/Album/NN Title.ext` layout and reorganizes existing ones in the background.

If in doubt, leave it off. You can change it later.

## Step 3: Scan for the first time

Click **Scan** in **Preferences → Advanced**. Scanning runs in the background so it does not freeze the interface; you will see progress in the bottom bar and can cancel it if needed.

While scanning:

- It reads tags (title, artist, album, year, genre, track number, embedded cover art) and technical properties (duration, bitrate).
- It saves everything in the local SQLite database.
- It automatically skips excluded folders (by default `iTunes/iTunes Media/Downloads` and `iTunes/iTunes Media/Podcasts`).

When it finishes, your songs will appear in **Library → Songs** and your albums in **Library → Albums**.
