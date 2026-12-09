# First Run

On first launch, Sustain-AFC opens with an empty library until you point it to your music folder.

![First run screen of Sustain-AFC](../assets/capturas/primera-ejecucion.png)

1. Open **Preferences** with the settings button or press `Ctrl+,`.
2. Go to the **Advanced** tab and pick your **Library path**.
3. Choose your library mode:
   - **Don't touch my files** *(default)* — indexes files in place; does not move or rename files as part of organization. Tag writing requires a separate opt-in permission.
   - **Organize my library** — copies new files into `Artist/Album/NN Title.ext` and organizes existing ones safely in the background.
4. Click **Scan**. Scanning runs in the background off the UI thread; progress and a Cancel button appear in the status bar.
