// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: pruebas de desconexión simulada y recuperación para iPod
//! Classic, nano 6G y shuffle 4G (solo carpetas temporales, sin dispositivos reales).

use std::cell::Cell;
use std::path::Path;

use super::*;

const NANO6_SYSINFO: &str = "ModelNumStr: xC525\n";
const SHUFFLE4_SYSINFO: &str = "ModelNumStr: xC584\n";

#[test]
fn shuffle_recupera_espacio_al_sustituir_aac_y_conserva_la_copia_si_falla() {
    for cut in [None, Some(0)] {
        let mut fx = fixture(4);
        for track in &mut fx.tracks {
            track.extension = "m4a".into();
            std::fs::write(&track.source_path, vec![b'A'; 1024 * 1024]).unwrap();
            track.source = SourceSnapshot::resolved(
                resolve_source_fingerprint(&track.source_path, None).unwrap(),
            );
        }
        let dest = fx.dest.path();
        let mut device = ipod(dest, Some(SHUFFLE4_SYSINFO));
        device.facts.usb_product_id = Some(0x1303);
        let first = sync_ipod(&device, &ipod_request(&fx)).expect("carga AAC");
        let mut files = Vec::new();
        collect_files_recursive(dest, &mut files);
        let used: u64 = files.iter().map(|p| p.metadata().unwrap().len()).sum();
        for track in &mut fx.tracks {
            track.extension = "m4a".into();
            std::fs::write(&track.source_path, vec![b'B'; 1024 * 1024]).unwrap();
            track.source = SourceSnapshot::resolved(
                resolve_source_fingerprint(&track.source_path, None).unwrap(),
            );
        }
        let req = outcome_resync_request(&fx, &first);
        let mut limited = DisconnectingIpod::on_copy(&device, dest, cut.unwrap_or(usize::MAX));
        limited.capacity_limit = Some(used + 2 * 1024 * 1024);
        let planned = plan(&limited, &req).expect("plan");
        assert!(planned.bytes_to_copy > limited.capacity().unwrap().available_bytes);
        assert!(planned.space_required <= limited.capacity().unwrap().available_bytes);
        let mut changed_extension = req.clone();
        for track in &mut changed_extension.tracks {
            track.extension = "mp3".into();
        }
        assert!(
            plan(&limited, &changed_extension).unwrap().space_required
                > limited.capacity().unwrap().available_bytes,
            "no liberar audio aún nombrado por la base antes de publicarla"
        );
        let result = journaled_sync(&limited, &prepared(&req), &mut |_| {}, &|| false);
        if cut.is_some() {
            assert!(result.is_err());
            for entry in &first.manifest {
                assert!(
                    dest.join(entry.on_device_path.as_str()).is_file(),
                    "conserva AAC si falla la copia"
                );
            }
        } else {
            let outcome = result.expect("sustituye con espacio limitado");
            for entry in &first.manifest {
                assert_eq!(
                    std::fs::read(dest.join(entry.on_device_path.as_str())).unwrap(),
                    vec![b'B'; 1024 * 1024]
                );
            }
            assert_eq!(outcome.manifest.len(), 4);
            for entry in &outcome.manifest {
                assert!(dest.join(entry.on_device_path.as_str()).is_file());
            }
        }
    }
}

/// Envuelve `FakeIpod` y simula una desconexión (`BrokenPipe`) cuando se intenta
/// copiar o escribir una ruta concreta, dejando opcionalmente un `.sustain-write-*.tmp`
/// parcial en el directorio padre como haría un corte brusco antes del `rename`.
struct DisconnectingIpod<'a> {
    inner: &'a FakeIpod,
    root_path: &'a Path,
    fail_on_copy_index: Option<usize>,
    copies_seen: Cell<usize>,
    fail_on_write_suffix: Option<&'static str>,
    leave_partial_tmp: bool,
    triggered: Cell<bool>,
    capacity_limit: Option<u64>,
}

impl<'a> DisconnectingIpod<'a> {
    fn on_copy(inner: &'a FakeIpod, root_path: &'a Path, copy_index: usize) -> Self {
        Self {
            inner,
            root_path,
            fail_on_copy_index: Some(copy_index),
            copies_seen: Cell::new(0),
            fail_on_write_suffix: None,
            leave_partial_tmp: true,
            triggered: Cell::new(false),
            capacity_limit: None,
        }
    }

    fn on_write(inner: &'a FakeIpod, root_path: &'a Path, suffix: &'static str) -> Self {
        Self {
            inner,
            root_path,
            fail_on_copy_index: None,
            copies_seen: Cell::new(0),
            fail_on_write_suffix: Some(suffix),
            leave_partial_tmp: true,
            triggered: Cell::new(false),
            capacity_limit: None,
        }
    }

    fn plant_partial_tmp(&self, target: &DeviceRelativePath) {
        if !self.leave_partial_tmp {
            return;
        }
        let full = self.root_path.join(target.as_str());
        if let Some(parent) = full.parent() {
            let _ = std::fs::create_dir_all(parent);
            let _ = std::fs::write(parent.join(".sustain-write-99999-1.tmp"), b"parcial");
        }
    }

    // Sustain300e: incluye el temporal completo antes de liberar el destino.
    fn check_space(&self, bytes: u64) -> io::Result<()> {
        if self.capacity_limit.is_some() && bytes > self.capacity()?.available_bytes {
            return Err(io::Error::other("capacidad simulada agotada"));
        }
        Ok(())
    }
}

impl DeviceTransport for DisconnectingIpod<'_> {
    fn capacity(&self) -> io::Result<DeviceCapacity> {
        if let Some(total_bytes) = self.capacity_limit {
            let mut files = Vec::new();
            collect_files_recursive(self.root_path, &mut files);
            let used: u64 = files.iter().map(|p| p.metadata().unwrap().len()).sum();
            return Ok(DeviceCapacity {
                total_bytes,
                available_bytes: total_bytes.saturating_sub(used),
            });
        }
        self.inner.capacity()
    }

    fn volume_facts(&self) -> io::Result<VolumeFacts> {
        self.inner.volume_facts()
    }

    fn ensure_dir_all(&self, path: &DeviceRelativePath) -> io::Result<()> {
        self.inner.ensure_dir_all(path)
    }

    fn is_regular_file(&self, path: &DeviceRelativePath) -> io::Result<bool> {
        self.inner.is_regular_file(path)
    }

    fn regular_file_len(&self, path: &DeviceRelativePath) -> io::Result<Option<u64>> {
        self.inner.regular_file_len(path)
    }

    fn read_file(&self, path: &DeviceRelativePath, limit: u64) -> io::Result<Vec<u8>> {
        self.inner.read_file(path, limit)
    }

    fn write_file(&self, path: &DeviceRelativePath, bytes: &[u8]) -> io::Result<()> {
        self.check_space(bytes.len() as u64)?;
        if let Some(suffix) = self.fail_on_write_suffix
            && path.as_str().ends_with(suffix)
        {
            self.triggered.set(true);
            self.plant_partial_tmp(path);
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "simulated iPod disconnect during write",
            ));
        }
        self.inner.write_file(path, bytes)
    }

    fn copy_file(
        &self,
        source_path: &Path,
        path: &DeviceRelativePath,
        expected: &SourceFileStat,
    ) -> io::Result<()> {
        self.check_space(expected.size_bytes)?;
        let index = self.copies_seen.get();
        self.copies_seen.set(index + 1);
        if self.fail_on_copy_index == Some(index) {
            self.triggered.set(true);
            self.plant_partial_tmp(path);
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "simulated iPod disconnect during copy",
            ));
        }
        self.inner.copy_file(source_path, path, expected)
    }

    fn remove_file_if_exists(&self, path: &DeviceRelativePath) -> io::Result<bool> {
        self.inner.remove_file_if_exists(path)
    }

    fn remove_dir_if_empty(&self, path: &DeviceRelativePath) -> io::Result<bool> {
        self.inner.remove_dir_if_empty(path)
    }

    fn remove_tree_if_exists(
        &self,
        path: &DeviceRelativePath,
        cancel: &dyn Fn() -> bool,
    ) -> io::Result<bool> {
        self.inner.remove_tree_if_exists(path, cancel)
    }

    fn cleanup_stale_temporary_files(
        &self,
        path: &DeviceRelativePath,
        cancel: &dyn Fn() -> bool,
    ) -> io::Result<()> {
        self.inner.cleanup_stale_temporary_files(path, cancel)
    }
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn find_sustain_tmps(root: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    collect_files_recursive(root, &mut files);
    files
        .into_iter()
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(".sustain-write-") && n.ends_with(".tmp"))
        })
        .collect()
}

fn music_files(root: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    collect_files_recursive(&root.join("iPod_Control/Music"), &mut files);
    files
}

fn failure_resync_request(fx: &Fixture, failure: &SyncFailure) -> SyncRequest {
    let mut req = ipod_request(fx);
    req.previous_manifest = failure.manifest.clone();
    req.previous_playlist_files = failure.playlist_files.clone();
    req.previous_catalogue = failure.catalogue.clone();
    req
}

fn outcome_resync_request(fx: &Fixture, outcome: &SyncOutcome) -> SyncRequest {
    let mut req = ipod_request(fx);
    req.previous_manifest = outcome.manifest.clone();
    req.previous_playlist_files = outcome.playlist_files.clone();
    req.previous_catalogue = outcome.catalogue.clone();
    req
}

#[test]
fn nano_reemplaza_con_capacidad_limitada_y_recupera_cada_corte() {
    // Sustain300e: cuatro AAC del mismo tamaño y ruta, como un cambio de receta.
    // No caben todas juntas; sí una copia temporal. Cada corte deja bases
    // recuperables que siguen nombrando archivos completos en las mismas rutas.
    for cut in 0..=6 {
        let mut fx = fixture(4);
        for track in &mut fx.tracks {
            track.extension = "m4a".into();
            track.plays.play_count = 17;
            track.plays.skip_count = 3;
            std::fs::write(&track.source_path, vec![b'A'; 1024 * 1024]).unwrap();
            track.source = SourceSnapshot::resolved(
                resolve_source_fingerprint(&track.source_path, None).unwrap(),
            );
        }
        let dest = fx.dest.path();
        let device = ipod(dest, Some(NANO6_SYSINFO));
        let first = sync_ipod(&device, &ipod_request(&fx)).expect("carga inicial");
        let protected = dest.join("iPod_Control/iTunes/IC-Info.sidb");
        std::fs::write(&protected, b"autorizacion de prueba").unwrap();
        let db_path = dest.join(sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH);
        let old_db = std::fs::read(&db_path).unwrap();
        let events = dest.join("iPod_Control/iTunes/Play Counts");
        std::fs::write(&events, b"reproducciones pendientes de prueba").unwrap();
        let mut files = Vec::new();
        collect_files_recursive(dest, &mut files);
        let used: u64 = files.iter().map(|p| p.metadata().unwrap().len()).sum();
        for track in &mut fx.tracks {
            std::fs::write(&track.source_path, vec![b'B'; 1024 * 1024]).unwrap();
            track.source = SourceSnapshot::resolved(
                resolve_source_fingerprint(&track.source_path, None).unwrap(),
            );
        }
        let req = outcome_resync_request(&fx, &first);
        let roomy = plan(&device, &req).unwrap();
        assert_eq!(roomy.space_required, roomy.bytes_to_copy);
        let mut limited = if cut < 4 {
            DisconnectingIpod::on_copy(&device, dest, cut)
        } else {
            DisconnectingIpod::on_write(
                &device,
                dest,
                ["Library.itdb", "Locations.itdb.cbk", "iTunesCDB"][cut - 4],
            )
        };
        limited.capacity_limit = Some(used + 3 * 1024 * 1024);
        let planned = plan(&limited, &req).expect("plan limitado");
        assert_eq!(planned.to_update, 4);
        assert!(planned.bytes_to_copy > limited.capacity().unwrap().available_bytes);
        assert!(planned.space_required <= limited.capacity().unwrap().available_bytes);
        let mut growing = req.clone();
        for track in &mut growing.tracks {
            track.source.stat.size_bytes *= 2;
        }
        assert!(
            plan(&limited, &growing).unwrap().space_required
                > limited.capacity().unwrap().available_bytes
        );
        let mut other_paths = req.clone();
        for track in &mut other_paths.tracks {
            track.extension = "mp3".into();
        }
        assert!(
            plan(&limited, &other_paths).unwrap().space_required
                > limited.capacity().unwrap().available_bytes
        );
        // Ni siquiera una copia temporal cabe: el plan debe seguir bloqueando.
        limited.capacity_limit = Some(used + 512 * 1024);
        assert!(
            plan(&limited, &req).unwrap().space_required
                > limited.capacity().unwrap().available_bytes
        );
        limited.capacity_limit = Some(used + 3 * 1024 * 1024);
        let failure = journaled_sync(&limited, &prepared(&req), &mut |_| {}, &|| false)
            .expect_err("corte inyectado");
        assert!(limited.triggered.get());
        assert_eq!(std::fs::read(&db_path).unwrap(), old_db);
        let contents = sustain_ipod::read_contents(&old_db).expect("CDB recuperable");
        assert_eq!(contents.tracks.len(), 4);
        for track in contents.tracks {
            assert_eq!(track.plays, 17);
            assert_eq!(track.skips, 3);
            assert!(
                dest.join(track.path.trim_start_matches(':').replace(':', "/"))
                    .is_file()
            );
        }
        assert_eq!(failure.manifest.len(), 4);
        for (index, entry) in first.manifest.iter().enumerate() {
            let bytes = std::fs::read(dest.join(entry.on_device_path.as_str())).unwrap();
            assert_eq!(bytes.len(), 1024 * 1024);
            assert!(
                bytes
                    .iter()
                    .all(|b| *b == if index < cut { b'B' } else { b'A' })
            );
        }
        if cut < 4 {
            assert_eq!(
                std::fs::read(&events).unwrap(),
                b"reproducciones pendientes de prueba"
            );
        }
        // Reconexión: transporte nuevo, como en el aparato (la limpieza de temporales es una vez por conexión).
        let device = ipod(dest, Some(NANO6_SYSINFO));
        let mut limited = DisconnectingIpod::on_copy(&device, dest, usize::MAX);
        limited.capacity_limit = Some(used + 3 * 1024 * 1024);
        let recovered = journaled_sync(
            &limited,
            &prepared(&failure_resync_request(&fx, &failure)),
            &mut |_| {},
            &|| false,
        )
        .expect("reanudar con la misma capacidad");
        assert_eq!(recovered.manifest.len(), 4);
        assert_eq!(
            music_files(dest).len(),
            4,
            "corte {cut}: {:?}",
            music_files(dest)
        );
        assert_eq!(
            std::fs::read(&protected).unwrap(),
            b"autorizacion de prueba"
        );
        let contents = sustain_ipod::read_contents(&std::fs::read(&db_path).unwrap()).unwrap();
        assert!(
            contents
                .tracks
                .iter()
                .all(|track| track.plays == 17 && track.skips == 3)
        );
        for entry in &recovered.manifest {
            assert!(
                std::fs::read(dest.join(entry.on_device_path.as_str()))
                    .unwrap()
                    .iter()
                    .all(|b| *b == b'B')
            );
        }
    }
}

#[test]
fn desconexion_al_copiar_audio_en_classic_nano_y_shuffle() {
    let models = [
        (
            "classic",
            CLASSIC_SYSINFO,
            sustain_ipod::ITUNESDB_RELATIVE_PATH,
        ),
        (
            "nano6",
            NANO6_SYSINFO,
            sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH,
        ),
        (
            "shuffle4",
            SHUFFLE4_SYSINFO,
            sustain_ipod::shuffle::ITUNES_SD_RELATIVE_PATH,
        ),
    ];

    for (name, sysinfo, db_rel_path) in models {
        let fx = fixture(3);
        let dest = fx.dest.path();
        let device = ipod(dest, Some(sysinfo));

        // 1. Sincronización inicial con 1 pista para tener una base válida previa.
        let mut req1 = ipod_request(&fx);
        req1.tracks.truncate(1);
        let first = sync_ipod(&device, &req1).expect("initial sync");
        assert_eq!(first.copied, 1);
        let initial_db = std::fs::read(dest.join(db_rel_path)).expect("read initial db");

        // 2. Sincronizar las 3 pistas; desconectar al copiar la 2ª pista nueva (índice 1).
        let req2 = outcome_resync_request(&fx, &first);
        let disconnected = DisconnectingIpod::on_copy(&device, dest, 1);
        let failure = journaled_sync(&disconnected, &prepared(&req2), &mut |_| {}, &|| false)
            .expect_err("sync must fail on disconnect");
        assert!(disconnected.triggered.get(), "{name}: disconnect triggered");
        // La base previa debe seguir intacta byte a byte.
        assert_eq!(
            std::fs::read(dest.join(db_rel_path)).expect("read db after disconnect"),
            initial_db,
            "{name}: previous database must stay intact"
        );
        assert_eq!(
            find_sustain_tmps(dest).len(),
            1,
            "{name}: partial tmp left behind"
        );

        // 3. Reconectar (nuevo DeviceRoot) y completar la sincronización.
        let reconnected = ipod(dest, None);
        let req3 = failure_resync_request(&fx, &failure);
        let recovered = sync_ipod(&reconnected, &req3).expect("recovery sync");
        assert_eq!(
            recovered.unchanged, 2,
            "{name}: already-copied tracks are not recopied"
        );
        assert_eq!(
            recovered.copied, 1,
            "{name}: only the missing track is copied"
        );
        assert!(
            find_sustain_tmps(dest).is_empty(),
            "{name}: stale tmp files cleaned"
        );
        assert_eq!(
            music_files(dest).len(),
            3,
            "{name}: no duplicate audio files"
        );
        assert_ne!(
            std::fs::read(dest.join(db_rel_path)).expect("read recovered db"),
            initial_db,
            "{name}: database updated after recovery"
        );
    }
}

#[test]
fn desconexion_al_escribir_base_principal_classic_nano_y_shuffle() {
    let cases = [
        (
            "classic-itunesdb",
            CLASSIC_SYSINFO,
            sustain_ipod::ITUNESDB_RELATIVE_PATH,
            "iTunesDB",
        ),
        (
            "nano6-itunescdb",
            NANO6_SYSINFO,
            sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH,
            "iTunesCDB",
        ),
        (
            "nano6-sqlite",
            NANO6_SYSINFO,
            sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH,
            "Library.itdb",
        ),
        (
            "shuffle4-itunessd",
            SHUFFLE4_SYSINFO,
            sustain_ipod::shuffle::ITUNES_SD_RELATIVE_PATH,
            "iTunesSD",
        ),
    ];

    for (name, sysinfo, db_rel_path, fail_suffix) in cases {
        let fx = fixture(2);
        let dest = fx.dest.path();
        let device = ipod(dest, Some(sysinfo));

        let mut req1 = ipod_request(&fx);
        req1.tracks.truncate(1);
        let first = sync_ipod(&device, &req1).expect("initial sync");
        let initial_db = std::fs::read(dest.join(db_rel_path)).expect("read initial db");

        // Desconexión al escribir la base.
        let req2 = outcome_resync_request(&fx, &first);
        let disconnected = DisconnectingIpod::on_write(&device, dest, fail_suffix);
        let failure = journaled_sync(&disconnected, &prepared(&req2), &mut |_| {}, &|| false)
            .expect_err("sync must fail on db write");
        assert!(disconnected.triggered.get(), "{name}: disconnect triggered");
        assert_eq!(
            std::fs::read(dest.join(db_rel_path)).expect("read db after disconnect"),
            initial_db,
            "{name}: previous database must stay intact"
        );
        assert_eq!(find_sustain_tmps(dest).len(), 1);

        // Reconectar (nuevo DeviceRoot) y completar: el audio ya estaba copiado, no se recopia ni duplica.
        let reconnected = ipod(dest, None);
        let req3 = failure_resync_request(&fx, &failure);
        let recovered = sync_ipod(&reconnected, &req3).expect("recovery sync");
        assert_eq!(recovered.copied, 0, "{name}: audio not recopied");
        assert_eq!(recovered.unchanged, 2, "{name}: both tracks kept");
        assert!(find_sustain_tmps(dest).is_empty(), "{name}: tmps cleaned");
        assert_eq!(music_files(dest).len(), 2, "{name}: no duplicate audio");
        assert_ne!(
            std::fs::read(dest.join(db_rel_path)).expect("read recovered db"),
            initial_db,
            "{name}: database updated"
        );
    }
}

#[test]
fn desconexion_al_escribir_caratulas_classic_y_nano() {
    let models = [
        (
            "classic",
            CLASSIC_SYSINFO,
            sustain_ipod::ITUNESDB_RELATIVE_PATH,
        ),
        (
            "nano6",
            NANO6_SYSINFO,
            sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH,
        ),
    ];

    for (name, sysinfo, db_rel_path) in models {
        let fx = fixture(2);
        let dest = fx.dest.path();
        let device = ipod(dest, Some(sysinfo));

        let first = sync_ipod(&device, &ipod_request(&fx)).expect("initial sync without covers");
        let initial_db = std::fs::read(dest.join(db_rel_path)).expect("read initial db");

        // Desconexión al escribir ArtworkDB.
        let req2 = outcome_resync_request(&fx, &first);
        let disconnected = DisconnectingIpod::on_write(&device, dest, "ArtworkDB");
        let failure = journaled_sync(
            &disconnected,
            &prepared_with_cover(&req2, Some(COVER_PNG)),
            &mut |_| {},
            &|| false,
        )
        .expect_err("sync must fail on ArtworkDB");
        assert!(disconnected.triggered.get(), "{name}: disconnect triggered");
        assert_eq!(
            std::fs::read(dest.join(db_rel_path)).expect("read db"),
            initial_db,
            "{name}: previous database intact when artwork fails"
        );
        assert_eq!(find_sustain_tmps(dest).len(), 1);

        // Reconectar (nuevo DeviceRoot) y completar carátulas + catálogo.
        let reconnected = ipod(dest, None);
        let req3 = failure_resync_request(&fx, &failure);
        let recovered = journaled_sync(
            &reconnected,
            &prepared_with_cover(&req3, Some(COVER_PNG)),
            &mut |_| {},
            &|| false,
        )
        .expect("recovery sync with covers");
        assert_eq!(recovered.copied, 0);
        assert_eq!(recovered.unchanged, 2);
        assert!(find_sustain_tmps(dest).is_empty(), "{name}: tmps cleaned");
        assert!(
            artwork_files(dest).iter().any(|f| f == "ArtworkDB"),
            "{name}: ArtworkDB published"
        );
        assert_eq!(music_files(dest).len(), 2);
    }
}

#[test]
fn desconexion_al_escribir_genius_classic_y_nano() {
    let models = [
        (
            "classic",
            CLASSIC_SYSINFO,
            sustain_ipod::ITUNESDB_RELATIVE_PATH,
            "Extras.itdb",
            "iPod_Control/iTunes/Extras.itdb",
        ),
        (
            "nano6",
            NANO6_SYSINFO,
            sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH,
            "Genius.itdb",
            "iPod_Control/iTunes/iTunes Library.itlp/Genius.itdb",
        ),
    ];

    for (name, sysinfo, db_rel_path, fail_suffix, genius_rel_path) in models {
        let fx = fixture(2);
        let dest = fx.dest.path();
        let device = ipod(dest, Some(sysinfo));

        let first = sync_ipod(&device, &ipod_request(&fx)).expect("initial sync");
        let initial_db = std::fs::read(dest.join(db_rel_path)).expect("read initial db");

        let extras = sustain_ipod::genius_poda::tablas_de_prueba(&[(42_245, &[42_245])]);
        let mut req2 = outcome_resync_request(&fx, &first);
        req2.ipod_genius = Some(crate::IpodGenius {
            header: sustain_ipod::GeniusHeader {
                target: 25,
                minimum: 10,
                cuid: *b"0123456789abcdef0123456789abcdef",
            },
            track_genius_ids: std::collections::HashMap::from([(req2.tracks[0].track_id, 42_245)]),
            extras_itdb: extras,
            mixes: Vec::new(),
        });

        let disconnected = DisconnectingIpod::on_write(&device, dest, fail_suffix);
        let failure = journaled_sync(&disconnected, &prepared(&req2), &mut |_| {}, &|| false)
            .expect_err("sync must fail on Genius write");
        assert!(disconnected.triggered.get(), "{name}: disconnect triggered");
        assert_eq!(
            std::fs::read(dest.join(db_rel_path)).expect("read db"),
            initial_db,
            "{name}: previous database intact when Genius fails"
        );
        assert_eq!(find_sustain_tmps(dest).len(), 1);

        // Reconectar (nuevo DeviceRoot) y completar Genius + catálogo.
        let reconnected = ipod(dest, None);
        let mut req3 = failure_resync_request(&fx, &failure);
        req3.ipod_genius = req2.ipod_genius.clone();
        let recovered = sync_ipod(&reconnected, &req3).expect("recovery sync with Genius");
        assert_eq!(recovered.copied, 0);
        assert_eq!(recovered.unchanged, 2);
        assert!(find_sustain_tmps(dest).is_empty(), "{name}: tmps cleaned");
        assert!(
            dest.join(genius_rel_path).is_file(),
            "{name}: Genius written"
        );
        assert_eq!(music_files(dest).len(), 2);
    }
}

#[test]
fn limpieza_de_huerfanos_en_carpetas_sin_escritura_posterior() {
    let fx = fixture(1);
    let dest = fx.dest.path();
    let device = ipod(dest, Some(CLASSIC_SYSINFO));

    let orphan_dirs = [
        "iPod_Control/Music/F17",
        "iPod_Control/Artwork",
        "iPod_Control/iTunes",
        "iPod_Control/Speakable/Tracks",
    ];
    for dir in orphan_dirs {
        let full = dest.join(dir);
        std::fs::create_dir_all(&full).expect("mkdir");
        std::fs::write(full.join(".sustain-write-99999-10.tmp"), b"huerfano").expect("write tmp");
    }
    let foreign = dest.join("iPod_Control/Music/F17/ajeno.tmp");
    std::fs::write(&foreign, b"no tocar").expect("write foreign");

    sync_ipod(&device, &ipod_request(&fx)).expect("sync");

    assert!(
        find_sustain_tmps(dest).is_empty(),
        "todos los .sustain-write-*.tmp huérfanos deben limpiarse"
    );
    assert_eq!(
        std::fs::read(&foreign).expect("read foreign"),
        b"no tocar",
        "los archivos temporales ajenos no se tocan"
    );
}
