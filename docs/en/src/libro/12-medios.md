# Podcasts, Audiobooks, Videos, and Photos

A song, a spoken podcast episode, and a book chapter can all use the same codec. That does not mean they should behave alike. A podcast needs subscriptions and played status; a book needs bookmarks and ordering; a video needs a compatible picture profile; a photo needs a database completely separate from music. Giving them those behaviors took far more work than adding four menu entries.

This chapter separates all four paths. The code is implemented within the scopes noted; format tests and simulations do not close physical firmware validation. To avoid over-extrapolating, consult the [per-model compatibility matrix](../compatibilidad.md).

## Podcasts: A Subscription Is Not a Song Playlist

Implementation separates networking from UI. `crates/metadata_remote/src/podcasts.rs` resolves sources and parses feeds; `crates/app_runtime/src/podcasts.rs` (`PodcastWorker`) runs search, refresh, downloads, and retention off the GTK thread; `crates/library_store/src/podcasts.rs` stores subscriptions, episodes, progress, and per-device policy.

An episode is identified by `(subscription_id, guid)`, not by title alone. Refreshing a feed must not spawn a second "Episode 12" when metadata changes. Storage uses dedicated tables: episodes do not turn into library songs or leak into music smart playlists. The music-playlist filter was fixed specifically so "Recently Added" would not fill up with podcasts.

Sources include RSS feeds with `enclosure`, Apple's public search returning a feed URL, and YouTube channels/playlists via `yt-dlp`. Finding a show in Apple Podcasts or Spotify does not grant access to platform-exclusive audio. When an open RSS feed exists, that RSS is used; there is no decryption of exclusives. YouTube downloads follow an **audio** policy even when the source has video.

Automatic refresh waits two initial idle minutes and then follows the configured interval (zero disables it). Per-subscription download settings allow manual, latest, three, five, or all (`0, 1, 3, 5, −1`). Retention is a separate setting: `keep_limit = −1` removes played downloads; a positive number keeps only that many recent feed entries; zero disables pruning. Day-based expiration also exists. These policies apply only to **owned recorded downloads** under their stored root, never to arbitrary music.

`delete_download` checks that the file belongs inside the permitted download directory. Changing the preferences directory does not authorize deleting an external file or claim ownership of a manually pointed file. Tests cover external paths and download failures clearing the progress indicator. Unsubscribing and deleting files have distinct scopes; the UI must keep that difference visible.

### Playback, Bookmarks, and Artwork

`play_podcast_episode` reads current progress, builds an episode queue, and uses the existing playback service. On resume it waits for preroll before seeking to the saved position. Played status triggers at 90% of known duration. Podcast listening never scrobbles to Last.fm, nor should it be confused with a song's play threshold.

Artwork can come from `<itunes:image href>` or `<image><url>`, at show or episode level. The December 3 fix separated image and audio: embedded art first, then episode RSS image, then show image, and finally `cover.jpg`. Images are downloaded and normalized into a cache without rewriting the original episode's tags. A cover can be added to an already-synced iPod catalog without recopying the audio.

Fictional example: subscription "Ciencia en bicicleta" delivers three episodes. "El sonido del hielo" plays to 600 of 1,800 seconds, the app closes, and playback resumes at 600. At 1,620 seconds it hits 90%. If retention keeps the two most recent and this episode slips to third, its download can be pruned under that policy while its identity and played state stay in the catalog. Review that setting before an offline trip.

### From Podcast to iPod

| Target | Representation |
|---|---|
| Classic / nano, audio | Media kind `0x04`, podcast playlist and flags, remember position, skip in shuffle |
| Classic, video | Media kind `0x06`, H.264/AAC picture and podcast flags |
| nano 6G and shuffle | Audio-only extraction from video episodes; keeps podcast semantics and bookmark |
| shuffle | `iTunesSD` catalog, dedicated playlist, remember/skip flags; no podcast screen |

RSS feeds can carry video: downloads inspect streams with `ffprobe`, not by file extension or MIME type. Attached cover art does not count as moving video. Real video keeps the `.m4v` extension without re-encoding on download; device preparation handles transcoding. A video episode with no audio stream fails explicitly when a device needs audio extraction—it never publishes a silent track pretending to succeed.

Per-device policies allow sending no podcasts, all, or a count of recent ones. Only downloaded and prepared episodes can copy; subscribing does not guarantee offline availability.

## Audiobooks: Picking Up Where You Left Off

Initial classification recognizes `.m4b` files and Audiobook/Audiolibro genres. After that, the media kind stored in `SongOptions` wins: changing it in Get Info → Options persists, and rescanning will not overwrite it from tags.

The view groups by author and album, sorts files by disc/track, and displays cover art. `read_audiobook_chapters` in `crates/app_runtime/src/audiobooks.rs` queries chapters from `ffprobe` in the background. `parse_chapters` keeps valid fractional timestamps, drops negative or non-finite values, and sorts by start time. A file without a chapter table is still an audiobook—it simply lacks internal chapter jumps.

Playing a file resumes from its bookmark; picking a chapter seeks to its start. The GStreamer backend preserves pitch across 0.75×, 1×, 1.25×, 1.5×, and 2× speeds. Other media kinds reset to normal speed. Playback speed applies on desktop and is **not exported** to the iPod.

Books remember position, skip shuffle and crossfade, and are filtered out of per-song Genius and exported mixes. That last point matters: a development test result did not claim to alter the external local-mixes catalog. Book semantics must be verified in every consumer, not assumed from a sidebar icon.

Classic and nano receive media kind `0x08` and bookmarks; shuffle receives the matching flags in its catalog. M4B is recognized as an MPEG-4 container and is not re-encoded merely for its extension. Protected files do not become playable by renaming their extension.

Fictional example: "Bitácora del desierto" by "Irene del Viento" is an M4B with chapters at 0, 725.5, and 1,490 seconds. The reader displays those three points; with a bookmark at 811 seconds, clicking the file resumes there, and clicking chapter two seeks to 725.5. Working in GStreamer does not prove firmware interprets chapters or bookmarks identically.

## Videos: An Extension Cannot Rescue an Incompatible Profile

The domain distinguishes music video, movie, TV show, home video, and video podcast. Sync adds movies and shows according to device options and selections; music should not absorb them just for sharing a folder.

`convert_video_for_ipod_with_cancel` targets Classic: H.264 Baseline level 3.0, up to 640×480 preserving aspect ratio with even dimensions, YUV420p, 1,500 kb/s target video, 2,500 kb/s max, and 4,000 kb buffer. Audio transcodes to 160 kb/s stereo AAC-LC at 48 kHz with PNS and Intensity Stereo disabled. `+faststart` moves playback metadata to the front of the container.

All videos on this path pass through the `video-v3-tp` cache recipe; an arbitrary M4V is not reused just because its picture looks compatible. Audio gain starts at −3 dB and decoded true peak is measured. Up to four attempts run; peak must land `< −0.3 dBTP`. Overshoots subtract `peak + 0.5 dB`. A genuinely silent video is valid on the video path; a measurement error never turns it into "no audio".

This recipe is separate from shuffle AAC normalization (whose active ceiling is −1 dBTP). Applying the other path's number to video would misdescribe the code. Nano 6G and shuffle fall back to compact audio mode and do not display video. Do not extrapolate nano 6G's limit to every nano: other generations need their own identification and tests.

Fictional example: a 1920×1080 multichannel clip scales down to fit 640×480 while preserving aspect ratio, with stereo audio. The source stays untouched. The copy loses resolution, detail, and channels: compatibility is not lossless preservation.

### An iPod Video 5G Is a Different Case

A private rescue log from November 28 describes a unit tentatively identified as a 5G/5.5G stuck on the logo and failing USB enumeration. The initial read-only attempt saw neither disk nor partition table; the user confirmed it would not enter Disk Mode cleanly either. Neither sync, playback, nor successful recovery can be claimed for that unit. The Classic recipe is not physical evidence for a Video 5G.

## Photos: Another Database, Different Pixels

`crates/ipod/src/photos.rs` builds `Photos/Photo Database` and `.ithmb` files under `Photos/Thumbs`. Its structure follows records documented by `libgpod` without linking its writer. It writes `mhfd`, `mhsd`, image/album/file lists, and thumbnail references—never inserting photos as songs in `iTunesDB`.

Classic gets two little-endian RGB565 formats: 64×64 grid (`F1066`) and 320×240 screen (`F1024`). Each shard caps at 32 MiB. The library includes a master album plus subfolder albums. Image and album IDs start at `0x64`.

Collection reads files from the root and one level of subfolders, sorted; subfolders become albums, and specific folders can be chosen. Candidate extensions: JPEG, PNG, BMP, GIF, WebP, and TIFF, subject to decoding by the available image reader. Accepting GIF does not promise animation. Source folders are never modified or deleted.

`write_catalogue` in `crates/device_sync/src/ipod_library.rs` calls `write_classic_photos` **only** when `family.is_classic()` and a photo folder is configured. Having a nano with a screen or seeing `PhotoLibrary` code does not prove photo sync to a nano. The existing path builds Classic sizes; nano needs its own formats and integration before claiming support.

Thumbnails are written before the Photo Database that references them. If zero photos are collected, the routine succeeds without writing an empty database: an empty selection does not prove old albums were cleared. Keep that limitation in mind when explaining regeneration and recovery.

```mermaid
flowchart LR
    A[Chosen photo folder] --> B[Root and selected subfolders]
    B --> C[Decode images]
    C --> D[RGB565 64x64 and 320x240]
    D --> E[ithmb shards]
    E --> F[Photo Database with refs and albums]
    F --> G[Verify on Classic screen]
```

## Evidence by Path

| Path | Available evidence | Limit |
|---|---|---|
| RSS, progress, and retention | Tests with synthetic feeds/files; external path rejections | Cannot guarantee future availability of live feeds |
| Video podcasts | Detection, download, and type-projection tests; later integrated build logged | First dev note hit blocked WSL; later logs confirm integrated build |
| Episode artwork | Dec 3 temp-dir tests: priority order, untouched originals, second sync with zero audio recopies on Classic/nano | On-device screen check still pending |
| Audiobooks | Synthetic M4B with chapters, classification/rescan, bookmarks, Classic bytes, nano SQLite, measured playback rate | Not an on-iPod listening/resume session |
| Classic 7G video | Seven transcoded copies on Dec 2; peaks −8.6 to −2.9 dBTP | Physical playback and picture check still pending |
| Classic photos | Serialization and sync covered by automated tests | No recorded physical on-screen album check |
| Rescue Video 5G/5.5G | Physical observation of failed USB enumeration | Storage access was never obtained |

To test without mixing outcomes, use one owned/free audio episode and one video episode, a synthetic two-chapter M4B, and two test images in distinct albums. Verify on desktop first, then on **each model**, with backup, eject, and reconnect. Log menus, playback, position, artwork, and ordering. If the database is valid yet the menu stays blank, the result is still partial.

Code references: `crates/metadata_remote/src/podcasts.rs` (`parse_feed`, `subscription_source`); `crates/library_store/src/podcasts.rs` (`PodcastStoreCommand`, `PodcastSubscription`); `crates/app_runtime/src/podcasts.rs` (`PodcastWorker`, `play_podcast_episode`, `podcast_video_duration_from_probe`, `delete_download`); `crates/app_runtime/src/audiobooks.rs` (`read_audiobook_chapters`); `crates/ui_gtk/src/audiobooks.rs` (`collect_books`, `RATES`); `crates/app_runtime/src/ipod_transcode.rs` (`apply_conversion`, `transcode_video_with_cancel`); `crates/device_sync/src/ipod_library.rs` (`collect_classic_photos`, `write_classic_photos`); `crates/ipod/src/photos.rs` (`PhotoLibrary`, `CLASSIC_PHOTO_FORMATS`). Private historical sources: `PODCASTS.md`, `IPOD-VIDEO-5G.md`, `PLAN.md`, and audiobook/podcast test results, used without publishing personal libraries or locations.
