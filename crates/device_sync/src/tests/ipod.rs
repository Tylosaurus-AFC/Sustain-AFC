// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! The iPod layout through the engine: which iPods are refused before
//! anything is written, where the audio goes, and the catalogue a sync
//! publishes.

use super::*;
use crate::transport::VolumeFacts;

/// An iPod classic 120 GB, which needs a signed catalogue.
const CLASSIC_SYSINFO: &str = "ModelNumStr: xB562\nBuildID: 0x00000000\n";
/// A 5th-generation iPod with video, whose catalogue is unsigned.
const VIDEO_SYSINFO: &str = "ModelNumStr: xA002\n";
/// A classic's USB serial number: its FireWire GUID.
const CLASSIC_SERIAL: &str = "000A27001A2B3C4D";

/// A scratch volume posing as an iPod: `facts` stand for what the
/// filesystem would report.
struct FakeIpod {
    root: DeviceRoot,
    facts: VolumeFacts,
}

impl DeviceTransport for FakeIpod {
    fn capacity(&self) -> io::Result<DeviceCapacity> {
        self.root.capacity()
    }

    fn volume_facts(&self) -> io::Result<VolumeFacts> {
        Ok(self.facts.clone())
    }

    fn ensure_dir_all(&self, path: &DeviceRelativePath) -> io::Result<()> {
        self.root.ensure_dir_all(path)
    }

    fn is_regular_file(&self, path: &DeviceRelativePath) -> io::Result<bool> {
        self.root.is_regular_file(path)
    }

    fn regular_file_len(&self, path: &DeviceRelativePath) -> io::Result<Option<u64>> {
        self.root.regular_file_len(path)
    }

    fn read_file(&self, path: &DeviceRelativePath, limit: u64) -> io::Result<Vec<u8>> {
        self.root.read_file(path, limit)
    }

    fn write_file(&self, path: &DeviceRelativePath, bytes: &[u8]) -> io::Result<()> {
        self.root.write_file(path, bytes)
    }

    fn copy_file(
        &self,
        source_path: &Path,
        path: &DeviceRelativePath,
        expected: &SourceFileStat,
    ) -> io::Result<()> {
        self.root.copy_file(source_path, path, expected)
    }

    fn remove_file_if_exists(&self, path: &DeviceRelativePath) -> io::Result<bool> {
        self.root.remove_file_if_exists(path)
    }

    fn remove_dir_if_empty(&self, path: &DeviceRelativePath) -> io::Result<bool> {
        self.root.remove_dir_if_empty(path)
    }

    fn remove_tree_if_exists(
        &self,
        path: &DeviceRelativePath,
        cancel: &dyn Fn() -> bool,
    ) -> io::Result<bool> {
        self.root.remove_tree_if_exists(path, cancel)
    }

    fn cleanup_stale_temporary_files(
        &self,
        path: &DeviceRelativePath,
        cancel: &dyn Fn() -> bool,
    ) -> io::Result<()> {
        self.root.cleanup_stale_temporary_files(path, cancel)
    }
}

/// A FAT32 classic plugged in over USB, at `dest`, with `sysinfo`.
fn ipod(dest: &Path, sysinfo: Option<&str>) -> FakeIpod {
    if let Some(sysinfo) = sysinfo {
        let device = dest.join("iPod_Control/Device");
        std::fs::create_dir_all(&device).expect("create the Device folder");
        std::fs::write(device.join("SysInfo"), sysinfo).expect("write SysInfo");
    }
    FakeIpod {
        root: transport(dest),
        facts: VolumeFacts {
            usb_serial: Some(CLASSIC_SERIAL.to_owned()),
            ..VolumeFacts::default()
        },
    }
}

fn ipod_request(fx: &Fixture) -> SyncRequest {
    let mut req = request(fx, DeviceLayout::Ipod, Vec::new(), false);
    req.device.kind = DeviceKind::Ipod;
    req
}

fn itunesdb(dest: &Path) -> Vec<u8> {
    std::fs::read(dest.join(sustain_ipod::ITUNESDB_RELATIVE_PATH)).expect("read iTunesDB")
}

fn sync_ipod(device: &FakeIpod, req: &SyncRequest) -> Result<SyncOutcome, Box<SyncFailure>> {
    journaled_sync(device, &prepared(req), &mut |_| {}, &|| false)
}

/// What `device` says of `req` before a sync: the blocker the panel shows.
fn blocker(device: &FakeIpod, req: &SyncRequest) -> Option<SyncBlocker> {
    plan(device, req).expect("plan").blocker
}

/// Refused before the drive was changed in any way: no marker, no audio.
fn assert_untouched(dest: &Path, failure: &SyncFailure, expected: SyncBlocker) {
    assert!(
        matches!(failure.error, SyncError::Blocked(blocker) if blocker == expected),
        "refused with {expected:?}, got {}",
        failure.error
    );
    assert!(!dest.join(crate::identity::MARKER_FILE).exists());
    assert!(!dest.join("iPod_Control/Music").exists());
}

#[test]
fn a_restored_classic_gets_its_audio_and_a_signed_catalogue_of_it() {
    let fx = fixture(3);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let req = ipod_request(&fx);
    assert_eq!(blocker(&device, &req), None);

    let outcome = sync_ipod(&device, &req).expect("sync");

    assert_eq!(outcome.copied, 3);
    let mut paths: Vec<_> = outcome
        .manifest
        .iter()
        .map(|entry| entry.on_device_path.as_str().to_owned())
        .collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            "iPod_Control/Music/F01/S000001.mp3",
            "iPod_Control/Music/F02/S000002.mp3",
            "iPod_Control/Music/F03/S000003.mp3",
        ]
    );
    for path in &paths {
        assert!(fx.dest.path().join(path).is_file());
    }
    let catalogue = itunesdb(fx.dest.path());
    assert_eq!(sustain_ipod::track_count(&catalogue), Some(3));
    assert_eq!(
        outcome.catalogue.databases,
        std::collections::BTreeSet::from([crate::catalogue::identity(&catalogue)]),
        "the record vouches for exactly the catalogue on the iPod"
    );
}

#[test]
fn a_track_id_names_its_file_in_base_36_across_fifty_folders() {
    let mut fx = fixture(1);
    fx.tracks[0].track_id = TrackId::new(36 * 36 + 51).expect("id");
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let outcome = sync_ipod(&device, &ipod_request(&fx)).expect("sync");
    // 1347 is 50 × 26 + 47, and 1 × 36² + 1 × 36 + 15 in base 36; the name
    // is padded to six digits, so it is never one of iTunes' four letters.
    assert_eq!(
        outcome.manifest[0].on_device_path.as_str(),
        "iPod_Control/Music/F47/S00011F.mp3"
    );
}

#[test]
fn podcast_export_ids_leave_the_manifest_after_confirmed_removal() {
    // Sustain300e: los ids de podcast siguen el mismo ciclo que la música;
    // quitar un episodio escuchado no debe volver a anunciarlo al sincronizar.
    let mut fx = fixture(2);
    fx.tracks[1].track_id = TrackId::new((1_i64 << 62) + 1).expect("id podcast");
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let first = sync_ipod(&device, &ipod_request(&fx)).expect("primera sincronización");
    let again = SyncRequest {
        device: ipod_request(&fx).device,
        ..resync_request(&fx, DeviceLayout::Ipod, &first, true)
    };
    assert!(
        plan(&device, &again)
            .expect("plan sin cambios")
            .to_remove
            .is_empty()
    );
    let fewer = SyncRequest {
        tracks: fx.tracks[..1].to_vec(),
        playlists: Vec::new(),
        ..again
    };
    let removals = plan(&device, &fewer).expect("plan de retirada").to_remove;
    assert_eq!(removals.len(), 1);
    let second = sync_ipod(&device, &fewer).expect("retirada confirmada");
    assert_eq!(second.removed, removals.len());
    assert_eq!(second.manifest.len(), 1);
    assert!(!fx.dest.path().join(removals[0].as_str()).exists());
    let next = SyncRequest {
        previous_manifest: second.manifest,
        previous_catalogue: second.catalogue,
        ..fewer
    };
    assert!(
        plan(&device, &next)
            .expect("plan siguiente")
            .to_remove
            .is_empty()
    );
}

#[test]
fn a_resync_writes_over_its_own_catalogue() {
    let fx = fixture(2);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let first = sync_ipod(&device, &ipod_request(&fx)).expect("first sync");

    let mut fewer = fx.tracks.clone();
    fewer.truncate(1);
    let req = SyncRequest {
        tracks: fewer,
        playlists: Vec::new(),
        ..resync_request(&fx, DeviceLayout::Ipod, &first, true)
    };
    let req = SyncRequest {
        device: ipod_request(&fx).device,
        ..req
    };
    assert_eq!(blocker(&device, &req), None);
    let second = sync_ipod(&device, &req).expect("second sync");

    assert_eq!((second.unchanged, second.removed), (1, 1));
    assert_eq!(
        sustain_ipod::track_count(&itunesdb(fx.dest.path())),
        Some(1)
    );
    assert!(!fx.dest.path().join("iPod_Control/Music/F02").exists());
}

#[test]
fn an_empty_catalogue_sustain_did_not_write_is_replaced() {
    let fx = fixture(1);
    let device = ipod(fx.dest.path(), Some(VIDEO_SYSINFO));
    let restored = sustain_ipod::write(
        &sustain_ipod::IpodLibrary {
            genius_mixes: Vec::new(),
            name: "iPod".into(),
            library_id: 1,
            master_playlist_id: 2,
            genius: None,
            tracks: Vec::new(),
            playlists: Vec::new(),
        },
        sustain_ipod::Family::Video1.profile(),
        None,
    )
    .expect("write an empty catalogue");
    device
        .write_file(
            &device_path(sustain_ipod::ITUNESDB_RELATIVE_PATH),
            &restored,
        )
        .expect("write the restored catalogue");

    let req = ipod_request(&fx);
    assert_eq!(blocker(&device, &req), None);
    sync_ipod(&device, &req).expect("sync");
    assert_eq!(
        sustain_ipod::track_count(&itunesdb(fx.dest.path())),
        Some(1)
    );
}

#[test]
fn a_library_sustain_did_not_write_is_left_as_it_is() {
    let fx = fixture(2);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let first = sync_ipod(&device, &ipod_request(&fx)).expect("first sync");
    // iTunes synced the iPod since: a catalogue listing tracks that no
    // record names.
    let path = fx.dest.path().join(sustain_ipod::ITUNESDB_RELATIVE_PATH);
    let mut foreign = itunesdb(fx.dest.path());
    let last = foreign.len() - 1;
    foreign[last] ^= 0xff;
    std::fs::write(&path, &foreign).expect("write the foreign catalogue");
    std::fs::remove_file(fx.dest.path().join(crate::identity::MARKER_FILE))
        .expect("remove the marker");

    let req = SyncRequest {
        device: ipod_request(&fx).device,
        ..resync_request(&fx, DeviceLayout::Ipod, &first, true)
    };
    assert_eq!(
        blocker(&device, &req),
        Some(SyncBlocker::ForeignIpodLibrary)
    );
    let failure = sync_ipod(&device, &req).expect_err("refused");
    assert!(matches!(
        failure.error,
        SyncError::Blocked(SyncBlocker::ForeignIpodLibrary)
    ));
    assert!(!fx.dest.path().join(crate::identity::MARKER_FILE).exists());
    assert_eq!(std::fs::read(&path).expect("read"), foreign);
}

#[test]
fn a_mac_formatted_ipod_is_refused_before_anything_is_written() {
    let fx = fixture(1);
    let mut device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    // Mounted read-only too, as Linux mounts a journaled HFS+ volume: the
    // format is what the user must fix.
    device.facts.hfs_plus = true;
    device.facts.read_only = true;
    let req = ipod_request(&fx);
    assert_eq!(blocker(&device, &req), Some(SyncBlocker::MacFormattedIpod));
    let failure = sync_ipod(&device, &req).expect_err("refused");
    assert_untouched(fx.dest.path(), &failure, SyncBlocker::MacFormattedIpod);
}

#[test]
fn a_read_only_ipod_is_refused_before_anything_is_written() {
    let fx = fixture(1);
    let mut device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    device.facts.read_only = true;
    let failure = sync_ipod(&device, &ipod_request(&fx)).expect_err("refused");
    assert_untouched(fx.dest.path(), &failure, SyncBlocker::ReadOnlyDevice);
}

#[test]
fn an_ipod_of_unknown_model_is_refused_before_anything_is_written() {
    for sysinfo in [None, Some("ModelNumStr: xZ999\n")] {
        let fx = fixture(1);
        let device = ipod(fx.dest.path(), sysinfo);
        let req = ipod_request(&fx);
        assert_eq!(blocker(&device, &req), Some(SyncBlocker::UnsupportedIpod));
        let failure = sync_ipod(&device, &req).expect_err("refused");
        assert_untouched(fx.dest.path(), &failure, SyncBlocker::UnsupportedIpod);
    }
}

#[test]
fn a_classic_without_a_readable_serial_is_refused_and_an_unsigned_model_is_not() {
    let fx = fixture(1);
    let mut device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    device.facts.usb_serial = None;
    let failure = sync_ipod(&device, &ipod_request(&fx)).expect_err("refused");
    assert_untouched(fx.dest.path(), &failure, SyncBlocker::UnidentifiedIpod);

    let fx = fixture(1);
    let mut device = ipod(fx.dest.path(), Some(VIDEO_SYSINFO));
    device.facts.usb_serial = None;
    sync_ipod(&device, &ipod_request(&fx)).expect("an unsigned catalogue needs no serial");
}

#[test]
fn the_serial_in_sysinfo_signs_when_the_usb_serial_is_unreadable() {
    let fx = fixture(1);
    let sysinfo = format!("{CLASSIC_SYSINFO}FirewireGuid: 0x{CLASSIC_SERIAL}\n");
    let mut device = ipod(fx.dest.path(), Some(&sysinfo));
    device.facts.usb_serial = None;
    sync_ipod(&device, &ipod_request(&fx)).expect("sync");
}

#[test]
fn tracks_an_ipod_cannot_play_are_left_off_and_counted() {
    let mut fx = fixture(3);
    fx.tracks[0].extension = "flac".into();
    fx.tracks[1].sample_rate_hz = 96_000;
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let outcome = sync_ipod(&device, &ipod_request(&fx)).expect("sync");
    assert_eq!((outcome.copied, outcome.unplayable), (1, 2));
    assert_eq!(
        sustain_ipod::track_count(&itunesdb(fx.dest.path())),
        Some(1)
    );
}

#[test]
fn the_firmware_event_files_go_before_the_new_catalogue() {
    let fx = fixture(1);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let itunes = fx.dest.path().join("iPod_Control/iTunes");
    std::fs::create_dir_all(&itunes).expect("create the iTunes folder");
    for name in ["Play Counts", "OTGPlaylistInfo", "OTGPlaylistInfo_1"] {
        std::fs::write(itunes.join(name), b"rows").expect("write an event file");
    }
    sync_ipod(&device, &ipod_request(&fx)).expect("sync");
    assert!(!itunes.join("Play Counts").exists());
    assert!(!itunes.join("OTGPlaylistInfo").exists());
    assert!(
        itunes.join("OTGPlaylistInfo_1").exists(),
        "the numbered siblings are the firmware's to drop"
    );
}

#[test]
fn a_cancelled_run_publishes_no_catalogue() {
    let fx = fixture(2);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    // Stop once the first track is on the iPod.
    let copied = std::cell::Cell::new(false);
    let outcome = journaled_sync(
        &device,
        &prepared(&ipod_request(&fx)),
        &mut |progress| copied.set(copied.get() || progress.stage == SyncStage::Copying),
        &|| copied.get(),
    )
    .expect("cancelled sync");
    assert!(outcome.cancelled);
    assert!(
        !fx.dest
            .path()
            .join(sustain_ipod::ITUNESDB_RELATIVE_PATH)
            .exists()
    );
    assert!(outcome.catalogue.databases.is_empty());
}

/// `req` prepared with `cover` embedded in every track, or none.
fn prepared_with_cover(req: &SyncRequest, cover: Option<&[u8]>) -> PreparedSyncRequest {
    let mut covers = PreparedIpodCovers::new();
    for _ in &req.tracks {
        covers.push_track(cover);
    }
    PreparedSyncRequest::new(req.clone(), PreparedAssets::Ipod(covers)).expect("prepared")
}

fn artwork_files(dest: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dest.join(sustain_ipod::ARTWORK_DIRECTORY))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn a_classic_gets_its_covers_in_three_sizes_beside_their_artwork_db() {
    let fx = fixture(2);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let outcome = journaled_sync(
        &device,
        &prepared_with_cover(&ipod_request(&fx), Some(COVER_PNG)),
        &mut |_| {},
        &|| false,
    )
    .expect("sync");

    assert_eq!(
        artwork_files(fx.dest.path()),
        [
            "ArtworkDB",
            "F1055_1.ithmb",
            "F1060_1.ithmb",
            "F1061_1.ithmb"
        ]
    );
    // Both tracks share the one cover: one image per format.
    let artwork = fx.dest.path().join(sustain_ipod::ARTWORK_DIRECTORY);
    for (name, bytes) in [
        ("F1061_1.ithmb", 55 * 112),
        ("F1055_1.ithmb", 128 * 128 * 2),
        ("F1060_1.ithmb", 320 * 320 * 2),
    ] {
        let len = std::fs::metadata(artwork.join(name))
            .expect("cover file")
            .len();
        assert_eq!(len, bytes, "{name}");
    }
    let recorded: Vec<&str> = outcome
        .catalogue
        .artwork
        .iter()
        .map(DeviceRelativePath::as_str)
        .collect();
    assert_eq!(
        recorded,
        [
            "iPod_Control/Artwork/F1055_1.ithmb",
            "iPod_Control/Artwork/F1060_1.ithmb",
            "iPod_Control/Artwork/F1061_1.ithmb",
        ]
    );
}

#[test]
fn podcast_ya_copiado_recibe_portada_sin_recopiar_audio() {
    // Sustain300e: Classic y nano 6G simulados; solo volúmenes temporales.
    for sysinfo in [CLASSIC_SYSINFO, "ModelNumStr: xC525\n"] {
        let mut fx = fixture(1);
        fx.tracks[0].track_id = TrackId::new((1_i64 << 62) + 1).expect("id podcast");
        fx.tracks[0].podcast = Some(sustain_ipod::PodcastInfo {
            media_url: "https://example.org/episode.mp3".into(),
            feed_url: "https://example.org/rss".into(),
            guid: "one".into(),
            bookmark_ms: 0,
            listened: false,
            published_at: None,
        });
        let device = ipod(fx.dest.path(), Some(sysinfo));
        let first = journaled_sync(
            &device,
            &prepared_with_cover(&ipod_request(&fx), None),
            &mut |_| {},
            &|| false,
        )
        .expect("primera sincronización");
        assert_eq!(first.copied, 1);
        let audio = fx
            .dest
            .path()
            .join(first.manifest[0].on_device_path.as_str());
        let before = source_file_stat(&audio).expect("estado audio");
        let bytes = std::fs::read(&audio).expect("audio");
        let req = SyncRequest {
            device: ipod_request(&fx).device,
            ..resync_request(&fx, DeviceLayout::Ipod, &first, false)
        };
        let second = journaled_sync(
            &device,
            &prepared_with_cover(&req, Some(COVER_PNG)),
            &mut |_| {},
            &|| false,
        )
        .expect("agregar portada");
        assert_eq!(second.copied, 0);
        assert!(!second.catalogue.artwork.is_empty());
        assert_eq!(std::fs::read(&audio).expect("audio intacto"), bytes);
        assert_eq!(source_file_stat(&audio).expect("estado intacto"), before);
    }
}

#[test]
fn nano_publica_caratulas_y_las_retira_al_quitarlas_de_las_pistas() {
    // Sustain300e: volumen temporal; nunca se accede a un dispositivo real.
    for (model, family) in [
        ("C525", sustain_ipod::Family::Nano6),
        ("D475", sustain_ipod::Family::Nano7),
    ] {
        let fx = fixture(2);
        let device = ipod(fx.dest.path(), Some(&format!("ModelNumStr: x{model}\n")));
        let first = journaled_sync(
            &device,
            &prepared_with_cover(&ipod_request(&fx), Some(COVER_PNG)),
            &mut |_| {},
            &|| false,
        )
        .expect("sincronizar nano");
        let profile = family.profile();
        assert_eq!(artwork_files(fx.dest.path()).len(), 5);
        assert_eq!(first.catalogue.artwork.len(), 4);
        for format in profile.cover_formats {
            let path = fx
                .dest
                .path()
                .join(sustain_ipod::ARTWORK_DIRECTORY)
                .join(format!("F{}_1.ithmb", format.id));
            assert_eq!(
                std::fs::metadata(path).expect("ithmb").len(),
                u64::from(format.image_bytes())
            );
        }
        assert!(
            fx.dest
                .path()
                .join(sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH)
                .is_file()
        );
        assert!(
            fx.dest
                .path()
                .join(sustain_ipod::nano::ITLP_RELATIVE_DIR)
                .join("Library.itdb")
                .is_file()
        );
        let req = SyncRequest {
            device: ipod_request(&fx).device,
            ..resync_request(&fx, DeviceLayout::Ipod, &first, false)
        };
        let second = journaled_sync(
            &device,
            &prepared_with_cover(&req, None),
            &mut |_| {},
            &|| false,
        )
        .expect("retirar portadas");
        assert!(second.catalogue.artwork.is_empty());
        assert_eq!(artwork_files(fx.dest.path()), ["ArtworkDB"]);
        // Sustain300e: una CDB cambiada fuera de Sustain sigue protegida.
        let req = SyncRequest {
            device: ipod_request(&fx).device,
            ..resync_request(&fx, DeviceLayout::Ipod, &second, false)
        };
        let path = fx
            .dest
            .path()
            .join(sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH);
        let mut bytes = std::fs::read(&path).expect("CDB");
        bytes[0x18] ^= 1;
        std::fs::write(path, bytes).expect("cambiar identidad");
        assert_eq!(
            blocker(&device, &req),
            Some(SyncBlocker::ForeignIpodLibrary)
        );
    }
}

#[test]
fn the_cover_files_of_covers_gone_from_the_library_are_removed() {
    let fx = fixture(1);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let first = journaled_sync(
        &device,
        &prepared_with_cover(&ipod_request(&fx), Some(COVER_PNG)),
        &mut |_| {},
        &|| false,
    )
    .expect("first sync");
    let req = SyncRequest {
        device: ipod_request(&fx).device,
        ..resync_request(&fx, DeviceLayout::Ipod, &first, false)
    };
    let second = journaled_sync(
        &device,
        &prepared_with_cover(&req, None),
        &mut |_| {},
        &|| false,
    )
    .expect("second sync");

    assert!(second.catalogue.artwork.is_empty());
    assert_eq!(artwork_files(fx.dest.path()), ["ArtworkDB"]);
}

#[test]
fn an_ipod_without_a_colour_screen_gets_no_artwork() {
    let fx = fixture(1);
    let device = ipod(fx.dest.path(), Some("ModelNumStr: M9282\n"));
    let outcome = journaled_sync(
        &device,
        &prepared_with_cover(&ipod_request(&fx), Some(COVER_PNG)),
        &mut |_| {},
        &|| false,
    )
    .expect("sync");
    assert!(outcome.catalogue.artwork.is_empty());
    assert!(artwork_files(fx.dest.path()).is_empty());
}

#[test]
fn the_plan_counts_the_space_covers_need_beyond_those_on_the_ipod() {
    let fx = fixture(2);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let req = ipod_request(&fx);
    let audio: u64 = fx
        .tracks
        .iter()
        .map(|track| track.source.stat.size_bytes)
        .sum();
    let per_cover = sustain_ipod::Family::Classic2.profile().bytes_per_cover();
    // The fixture's two tracks are on two albums.
    assert_eq!(
        plan(&device, &req).expect("plan").bytes_to_copy,
        audio + 2 * per_cover
    );

    let first = journaled_sync(
        &device,
        &prepared_with_cover(&req, Some(COVER_PNG)),
        &mut |_| {},
        &|| false,
    )
    .expect("sync");
    let again = SyncRequest {
        device: req.device.clone(),
        ..resync_request(&fx, DeviceLayout::Ipod, &first, false)
    };
    // One cover is on the iPod already; the audio is too.
    assert_eq!(
        plan(&device, &again).expect("plan").bytes_to_copy,
        per_cover
    );
}

/// Sustain300e: con Genius preparado, el `Extras.itdb` llega al iPod y la
/// iTunesDB nombra el id Genius de cada pista, con 25/10 y el dataset 9.
#[test]
fn genius_publica_extras_e_ids_con_la_itunesdb() {
    let fx = fixture(2);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let mut req = ipod_request(&fx);
    // Sustain300e: Genius real: la fila de la canción presente (42_245) nombra una ausente (7); la fila 99 es de
    // una canción que no va al iPod. Sin marca de afinidad ni 15 candidatas,
    // esta biblioteca parcial publica los ids pero no ofrece listas para la semilla.
    let extras =
        sustain_ipod::genius_poda::tablas_de_prueba(&[(42_245, &[7, 42_245]), (99, &[42_245])]);
    let cuid = *b"0123456789abcdef0123456789abcdef";
    req.ipod_genius = Some(crate::IpodGenius {
        header: sustain_ipod::GeniusHeader {
            target: 25,
            minimum: 10,
            cuid,
        },
        track_genius_ids: std::collections::HashMap::from([(req.tracks[0].track_id, 42_245)]),
        extras_itdb: extras,
        mixes: Vec::new(),
    });

    sync_ipod(&device, &req).expect("sync");

    let written =
        std::fs::read(fx.dest.path().join("iPod_Control/iTunes/Extras.itdb")).expect("Extras");
    assert!(
        sustain_ipod::genius_poda::leer(&written)
            .expect("Genius")
            .is_empty()
    );
    let catalogue = itunesdb(fx.dest.path());
    assert_eq!(
        u32::from_le_bytes(catalogue[0x14..0x18].try_into().expect("4")),
        9
    );
    assert_eq!(&catalogue[0xa4..0xa8], &[25, 0, 10, 0]);
    let ids: Vec<u64> = catalogue
        .windows(4)
        .enumerate()
        .filter(|(_, w)| *w == b"mhit")
        .map(|(at, _)| u64::from_le_bytes(catalogue[at + 0x1e4..at + 0x1ec].try_into().expect("8")))
        .collect();
    assert_eq!(ids.iter().filter(|&&id| id == 42_245).count(), 1);
    assert_eq!(ids.len(), 2);
}

/// Sin Genius preparado no se toca el `Extras.itdb` que haya en el iPod.
#[test]
fn sin_genius_el_extras_del_ipod_se_queda() {
    let fx = fixture(1);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let itunes = fx.dest.path().join("iPod_Control/iTunes");
    std::fs::create_dir_all(&itunes).expect("create the iTunes folder");
    std::fs::write(itunes.join("Extras.itdb"), b"de iTunes").expect("write Extras");
    sync_ipod(&device, &ipod_request(&fx)).expect("sync");
    assert_eq!(
        std::fs::read(itunes.join("Extras.itdb")).expect("Extras"),
        b"de iTunes"
    );
}

/// Sustain300e: las Mezclas Genius llegan a la iTunesDB como `mhyp` con `+0x52 = 32` y MHOD 2 de artistas; una
/// mezcla con menos de 10 canciones presentes con Genius id no se publica.
#[test]
fn mezclas_genius_en_la_itunesdb() {
    let fx = fixture(12);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let mut req = ipod_request(&fx);
    let extras = sustain_ipod::genius_poda::tablas_de_prueba(&[]);
    let ids: Vec<_> = req.tracks.iter().map(|t| t.track_id).collect();
    req.ipod_genius = Some(crate::IpodGenius {
        header: sustain_ipod::GeniusHeader {
            target: 25,
            minimum: 10,
            cuid: *b"0123456789abcdef0123456789abcdef",
        },
        track_genius_ids: ids
            .iter()
            .enumerate()
            .map(|(n, id)| (*id, 1000 + n as u64))
            .collect(),
        extras_itdb: extras,
        mixes: vec![
            crate::GeniusMixInput {
                id: 0xba41_250c_8da0_6080,
                name: "En español".into(),
                description: "A,,,B,,,C".into(),
                track_ids: ids.clone(),
            },
            crate::GeniusMixInput {
                id: 7,
                name: "Sola".into(),
                description: String::new(),
                track_ids: vec![ids[0]],
            },
        ],
    });

    sync_ipod(&device, &req).expect("sync");

    let catalogue = itunesdb(fx.dest.path());
    let name: Vec<u8> = "En español"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let at = catalogue
        .windows(name.len())
        .position(|w| w == name.as_slice())
        .expect("la mezcla está");
    let mhyp = catalogue[..at]
        .windows(4)
        .rposition(|w| w == b"mhyp")
        .expect("mhyp");
    assert_eq!(
        u16::from_le_bytes([catalogue[mhyp + 0x52], catalogue[mhyp + 0x53]]),
        32
    );
    assert_eq!(
        u32::from_le_bytes(catalogue[mhyp + 0x10..mhyp + 0x14].try_into().expect("4")),
        12
    );
    assert_eq!(
        &catalogue[mhyp + 0x1c..mhyp + 0x24],
        &0xba41_250c_8da0_6080_u64.to_le_bytes()
    );
    let artists: Vec<u8> = "A,,,B,,,C"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert!(
        catalogue
            .windows(artists.len())
            .any(|w| w == artists.as_slice())
    );
    let sola: Vec<u8> = "Sola".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(
        !catalogue.windows(sola.len()).any(|w| w == sola.as_slice()),
        "con menos de 10 no se publica"
    );
}

/// Sustain300e (docs/IPOD-GAMES.md): sincronizar música —primera vez y una resincronización que quita pistas—
/// no altera los juegos (`Games_RO`), las partidas (`GameData_RW`, `GameStats_WO`) ni la autorización
/// (`iTunes/IC-Info.sidb`), ni archivos ajenos en la raíz.
#[test]
fn la_musica_no_toca_juegos_partidas_ni_autorizacion() {
    let fx = fixture(3);
    let dest = fx.dest.path();
    for (path, bytes) in [
        (
            "iPod_Control/Games_RO/1D000/Manifest.plist",
            &b"<plist/>"[..],
        ),
        (
            "iPod_Control/Games_RO/1D000/Executables/Phase_3168002.bin",
            b"bin",
        ),
        (
            "iPod_Control/Games_RO/1D000/Executables/Phase_3168002.bin.sinf",
            b"sinf",
        ),
        ("iPod_Control/Games_RO/22020/iTunesArtwork", b"jpg"),
        (
            "iPod_Control/GameData_RW/1D000/Phase Data/Phase Library",
            b"mhfd",
        ),
        (
            "iPod_Control/GameData_RW/1D000/Phase Data/F001/00000000000000AA",
            b"pha\x02",
        ),
        ("iPod_Control/GameStats_WO/22020/stats", b"st"),
        (
            "iPod_Control/iTunes/IC-Info.sidb",
            b"\x00\x06\x00\x03llaves",
        ),
        ("ajeno.txt", b"no tocar"),
    ] {
        std::fs::create_dir_all(dest.join(path).parent().expect("parent")).expect("mkdir");
        std::fs::write(dest.join(path), bytes).expect("write");
    }
    std::fs::create_dir_all(dest.join("iPod_Control/GameStats_WO/vacia")).expect("mkdir");
    let zonas = [
        sustain_ipod_games::GAMES_RO,
        sustain_ipod_games::GAMEDATA_RW,
        sustain_ipod_games::GAMESTATS_WO,
        sustain_ipod_games::IC_INFO,
        "ajeno.txt",
    ];
    let antes = sustain_ipod_games::huella::tomar_zonas(dest, &zonas).expect("huella");
    assert_eq!(antes.len(), 10);

    let device = ipod(dest, Some(CLASSIC_SYSINFO));
    let first = sync_ipod(&device, &ipod_request(&fx)).expect("first sync");
    assert_eq!(first.copied, 3);
    let tras_primera = sustain_ipod_games::huella::tomar_zonas(dest, &zonas).expect("huella");
    assert_eq!(
        sustain_ipod_games::huella::diferencias(&antes, &tras_primera),
        Vec::<String>::new()
    );

    let mut fewer = fx.tracks.clone();
    fewer.truncate(1);
    let req = SyncRequest {
        tracks: fewer,
        playlists: Vec::new(),
        ..resync_request(&fx, DeviceLayout::Ipod, &first, true)
    };
    let req = SyncRequest {
        device: ipod_request(&fx).device,
        ..req
    };
    let second = sync_ipod(&device, &req).expect("second sync");
    assert_eq!(second.removed, 2);
    let tras_segunda = sustain_ipod_games::huella::tomar_zonas(dest, &zonas).expect("huella");
    assert_eq!(
        sustain_ipod_games::huella::diferencias(&antes, &tras_segunda),
        Vec::<String>::new()
    );
}

/// Sustain300e: traduce `Rating >= 4`, `DateInLast`, `DateBefore`, `DateAfter`, `Bool(Checked)` y
/// `checked_only` hacia `iTunesDB` sin usar el operador `NOT | LESS` ni duplicar `to_date`.
#[test]
fn smart_playlists_traducen_reglas_classic_y_checked_only() {
    use std::num::NonZeroU32;
    use sustain_domain::{
        CalendarDate, Rating, SmartPlaylistBoolField, SmartPlaylistBoolRule,
        SmartPlaylistDateField, SmartPlaylistMatchKind, SmartPlaylistNumberOperator,
        SmartPlaylistRule, SmartPlaylistRuleSet,
    };

    let fx = fixture(3);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let mut req = ipod_request(&fx);
    // Sustain300e: el catálogo contiene un podcast, pero los miembros ya
    // resueltos por Sustain siguen siendo las dos pistas musicales.
    req.tracks[2].podcast = Some(sustain_ipod::PodcastInfo {
        media_url: "https://example.org/episodio.mp3".into(),
        feed_url: "https://example.org/feed".into(),
        guid: "episodio-de-prueba".into(),
        bookmark_ms: 0,
        listened: false,
        published_at: None,
    });
    req.playlists = vec![SyncInputPlaylist {
        name: "Recién llegadas".into(),
        track_indices: vec![0, 1],
        smart: Some(SmartPlaylistRuleSet {
            frozen_track_ids: None,
            checked_only: true,
            match_kind: SmartPlaylistMatchKind::All,
            rules: vec![
                SmartPlaylistRule::DateInLast {
                    field: SmartPlaylistDateField::DateAdded,
                    days: NonZeroU32::new(14).expect("14"),
                },
                SmartPlaylistRule::Rating {
                    operator: SmartPlaylistNumberOperator::GreaterThanOrEqual,
                    value: Rating::new(4).expect("4"),
                },
                SmartPlaylistRule::Bool(SmartPlaylistBoolRule {
                    field: SmartPlaylistBoolField::Checked,
                    equals: true,
                }),
                SmartPlaylistRule::DateAfter {
                    field: SmartPlaylistDateField::LastPlayed,
                    date: CalendarDate::new(2026, 1, 1).expect("fecha"),
                },
                SmartPlaylistRule::MediaKind {
                    mask: 33,
                    equals: true,
                },
            ],
            limit: None,
        }),
    }];

    sync_ipod(&device, &req).expect("sync");

    let catalogue = itunesdb(fx.dest.path());
    let contents = sustain_ipod::read_contents(&catalogue).expect("catálogo de prueba");
    let playlist = contents
        .playlists
        .iter()
        .find(|p| p.name == "Recién llegadas")
        .expect("lista");
    assert_eq!(playlist.track_ids.len(), 2);
    let podcast = contents
        .tracks
        .iter()
        .find(|t| t.media_kind == sustain_ipod::DeviceMediaKind::Podcast)
        .expect("podcast en catálogo");
    assert!(!playlist.track_ids.contains(&podcast.track_id));
    let slst = catalogue
        .windows(4)
        .position(|w| w == b"SLst")
        .expect("SLst");
    let pref = slst - 24 - 0x60;
    assert_eq!(catalogue[pref + 0x24], 1, "checked_only");
    let rule_count = u32::from_be_bytes(catalogue[slst + 8..slst + 12].try_into().expect("4"));
    assert_eq!(rule_count, 5);

    // Regla 1 (DateInLast 14): to_date == 0.
    let r1 = slst + 136;
    assert_eq!(
        u32::from_be_bytes(catalogue[r1..r1 + 4].try_into().expect("4")),
        0x10
    );
    assert_eq!(
        u32::from_be_bytes(catalogue[r1 + 4..r1 + 8].try_into().expect("4")),
        0x0200
    );
    assert_eq!(
        i64::from_be_bytes(catalogue[r1 + 56 + 32..r1 + 56 + 40].try_into().expect("8")),
        0
    );

    // Regla 2 (Rating >= 4): GREATER (0x10) con 79.
    let r2 = r1 + 56 + 0x44;
    assert_eq!(
        u32::from_be_bytes(catalogue[r2..r2 + 4].try_into().expect("4")),
        0x19
    );
    assert_eq!(
        u32::from_be_bytes(catalogue[r2 + 4..r2 + 8].try_into().expect("4")),
        0x10
    );
    assert_eq!(
        u64::from_be_bytes(catalogue[r2 + 56..r2 + 56 + 8].try_into().expect("8")),
        79
    );

    // Regla 3 (Checked == true): campo 0x1d, acción 1 (IS_INT), operando 0.
    let r3 = r2 + 56 + 0x44;
    assert_eq!(
        u32::from_be_bytes(catalogue[r3..r3 + 4].try_into().expect("4")),
        0x1d
    );
    assert_eq!(
        u32::from_be_bytes(catalogue[r3 + 4..r3 + 8].try_into().expect("4")),
        1
    );
    assert_eq!(
        u64::from_be_bytes(catalogue[r3 + 56..r3 + 56 + 8].try_into().expect("8")),
        0
    );

    // Regla 4 (DateAfter 2026-01-01): GREATER (0x10) con fin del día Mac.
    let r4 = r3 + 56 + 0x44;
    assert_eq!(
        u32::from_be_bytes(catalogue[r4..r4 + 4].try_into().expect("4")),
        0x17
    );
    assert_eq!(
        u32::from_be_bytes(catalogue[r4 + 4..r4 + 8].try_into().expect("4")),
        0x10
    );
    let mac_end = u64::from_be_bytes(catalogue[r4 + 56..r4 + 56 + 8].try_into().expect("8"));
    assert!(mac_end > 2_082_844_800);
    // Sustain300e: OR música/video musical en campo tipo de medio, dentro del AND.
    assert_eq!(
        u32::from_be_bytes(catalogue[slst + 12..slst + 16].try_into().expect("4")),
        0
    );
    let r5 = r4 + 56 + 0x44;
    assert_eq!(
        u32::from_be_bytes(catalogue[r5..r5 + 4].try_into().expect("4")),
        0x3c
    );
    assert_eq!(
        u32::from_be_bytes(catalogue[r5 + 4..r5 + 8].try_into().expect("4")),
        1
    );
    assert_eq!(
        u64::from_be_bytes(catalogue[r5 + 56..r5 + 64].try_into().expect("8")),
        33
    );
}

/// Sustain300e: una sincronización de Classic con Mezclas Genius y portadas genera `F1069_1.ithmb`,
/// enlaza el `mix.id` en `ArtworkDB` y retira el archivo al quitar las mezclas.
#[test]
fn mezclas_genius_classic_publica_mosaicos_f1069_y_los_limpia_al_quitarlos() {
    let fx = fixture(10);
    let device = ipod(fx.dest.path(), Some(CLASSIC_SYSINFO));
    let mut req = ipod_request(&fx);
    let ids: Vec<_> = req.tracks.iter().map(|t| t.track_id).collect();
    let mix_id = 0xba41_250c_8da0_6080_u64;
    req.ipod_genius = Some(crate::IpodGenius {
        header: sustain_ipod::GeniusHeader {
            target: 25,
            minimum: 10,
            cuid: *b"0123456789abcdef0123456789abcdef",
        },
        track_genius_ids: ids
            .iter()
            .enumerate()
            .map(|(n, id)| (*id, 1000 + n as u64))
            .collect(),
        extras_itdb: sustain_ipod::genius_poda::tablas_de_prueba(&[]),
        mixes: vec![crate::GeniusMixInput {
            id: mix_id,
            name: "En español".into(),
            description: "A,,,B,,,C".into(),
            track_ids: ids,
        }],
    });

    let first = journaled_sync(
        &device,
        &prepared_with_cover(&req, Some(COVER_PNG)),
        &mut |_| {},
        &|| false,
    )
    .expect("sync");

    let f1069 = fx
        .dest
        .path()
        .join(sustain_ipod::ARTWORK_DIRECTORY)
        .join("F1069_1.ithmb");
    assert_eq!(std::fs::metadata(&f1069).expect("F1069").len(), 40_328);
    assert!(
        first
            .catalogue
            .artwork
            .iter()
            .any(|p| p.as_str() == "iPod_Control/Artwork/F1069_1.ithmb")
    );
    let artwork_db = std::fs::read(fx.dest.path().join(sustain_ipod::ARTWORK_DB_RELATIVE_PATH))
        .expect("ArtworkDB");
    assert!(
        artwork_db
            .windows(4)
            .enumerate()
            .filter(|(_, w)| *w == b"mhii")
            .any(|(at, _)| {
                u64::from_le_bytes(artwork_db[at + 0x14..at + 0x1c].try_into().expect("8"))
                    == mix_id
            }),
        "ArtworkDB debe enlazar mix.id"
    );

    // Al resincronizar sin mezclas, F1069_1.ithmb desaparece.
    let mut no_mixes = SyncRequest {
        device: req.device.clone(),
        ..resync_request(&fx, DeviceLayout::Ipod, &first, false)
    };
    no_mixes.ipod_genius = None;
    let second = journaled_sync(
        &device,
        &prepared_with_cover(&no_mixes, Some(COVER_PNG)),
        &mut |_| {},
        &|| false,
    )
    .expect("resync sin mezclas");
    assert!(!f1069.exists());
    assert!(
        !second
            .catalogue
            .artwork
            .iter()
            .any(|p| p.as_str() == "iPod_Control/Artwork/F1069_1.ithmb")
    );
}

#[path = "ipod_disconnections.rs"]
mod disconnections;
