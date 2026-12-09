// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: integración del diario SQLite con desconexiones de un iPod en tmp.
use super::*;
use std::{cell::Cell, io};
use sustain_device_sync::{DeviceRoot, DeviceTransport, VolumeFacts, engine};
use sustain_domain::SourceFileStat;

struct IpodInterrumpido {
    root: DeviceRoot,
    copies: Cell<usize>,
    fail_copy: Option<usize>,
    fail_database: bool,
}

impl DeviceTransport for IpodInterrumpido {
    fn capacity(&self) -> io::Result<DeviceCapacity> {
        self.root.capacity()
    }
    fn volume_facts(&self) -> io::Result<VolumeFacts> {
        Ok(VolumeFacts::default())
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
        if self.fail_database && path.as_str().ends_with("iTunesDB") {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "desconexión simulada al escribir base",
            ));
        }
        self.root.write_file(path, bytes)
    }
    fn copy_file(
        &self,
        source: &Path,
        path: &DeviceRelativePath,
        stat: &SourceFileStat,
    ) -> io::Result<()> {
        let index = self.copies.get();
        self.copies.set(index + 1);
        if self.fail_copy == Some(index) {
            // Un corte deja un temporal parcial, nunca un audio publicado a medias.
            let parent = Path::new(path.as_str())
                .parent()
                .expect("directorio de audio");
            let partial =
                DeviceRelativePath::new(format!("{}/.sustain-write-99999-1.tmp", parent.display()))
                    .expect("temporal");
            self.root.write_file(&partial, b"parcial")?;
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "desconexión simulada al copiar",
            ));
        }
        self.root.copy_file(source, path, stat)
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

fn prepared(request: SyncRequest) -> sustain_device_sync::PreparedSyncRequest {
    let mut request = request;
    let mut covers = sustain_device_sync::PreparedIpodCovers::new();
    for track in &mut request.tracks {
        track.source = SourceSnapshot::resolved(
            sustain_device_sync::resolve_source_fingerprint(&track.source_path, None)
                .expect("huella"),
        );
        covers.push_track(None);
    }
    sustain_device_sync::PreparedSyncRequest::new(
        request,
        sustain_device_sync::PreparedAssets::Ipod(covers),
    )
    .expect("preparación")
}

#[test]
fn reconexion_reutiliza_el_diario_sqlite_tras_corte_de_copia_o_base() {
    // El crate del motor es una dependencia sin cfg(test): habilitar su candado
    // solo en un subproceso aislado, sin mutar el entorno del resto de pruebas.
    if std::env::var_os("SUSTAIN300E_PRUEBA_DESCONEXION").is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("ejecutable"))
            .args(["--exact", "device_sync::tests::disconnections::reconexion_reutiliza_el_diario_sqlite_tras_corte_de_copia_o_base", "--nocapture"])
            .env("SUSTAIN300E_PRUEBA_DESCONEXION", "1")
            .env("SUSTAIN300E_PERMITIR_ESCRIBIR_IPOD", "1")
            .output().expect("subproceso aislado");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    for fail_database in [false, true] {
        let temp = tempfile::tempdir().expect("tmp");
        let mount = temp.path().join("ipod");
        std::fs::create_dir_all(mount.join("iPod_Control/Device")).expect("dispositivo simulado");
        std::fs::write(
            mount.join("iPod_Control/Device/SysInfo"),
            "ModelNumStr: xA002\n",
        )
        .expect("modelo video sin firma");
        let sources: Vec<_> = (1..=3)
            .map(|n| {
                let path = temp.path().join(format!("{n}.mp3"));
                std::fs::write(&path, format!("audio de prueba {n}")).expect("audio");
                path
            })
            .collect();
        let mut request = pioneer_request(&sources.iter().map(|p| p.as_path()).collect::<Vec<_>>());
        request.device.kind = DeviceKind::Ipod;
        request.device.layout = DeviceLayout::Ipod;
        let db = temp.path().join("prueba.sqlite");
        let cache = temp.path().join("cache");
        let store = SqliteLibraryStore::open(&db, &cache).expect("SQLite sintética");
        store
            .save_sync_device(&request.device)
            .expect("dispositivo");
        for track in &request.tracks {
            store
                .save_track(library_track(
                    track.track_id.get(),
                    &format!("{}.mp3", track.track_id.get()),
                    "Artist",
                ))
                .expect("pista");
        }
        let device_id = request.device.id.clone();
        // Base previa válida: el fallo posterior debe conservarla byte por byte.
        let mut initial_request = request.clone();
        initial_request.tracks.truncate(1);
        let initial = IpodInterrumpido {
            root: DeviceRoot::open(&mount).expect("raíz"),
            copies: Cell::new(0),
            fail_copy: None,
            fail_database: false,
        };
        let mut journal = StoreManifestJournal {
            store: &store,
            device_id: &device_id,
        };
        let outcome = engine::sync(
            &initial,
            &prepared(initial_request),
            &mut journal,
            &mut |_| {},
            &|| false,
        );
        save_synced_manifest(&store, &device_id, outcome).expect("sincronización inicial");
        let old_db =
            std::fs::read(mount.join("iPod_Control/iTunes/iTunesDB")).expect("base previa");
        request.previous_manifest = store.device_manifest(&device_id).expect("diario inicial");
        request.previous_catalogue = store
            .device_catalogue(&device_id)
            .expect("catálogo inicial");
        let interrupted = IpodInterrumpido {
            root: DeviceRoot::open(&mount).expect("raíz"),
            copies: Cell::new(0),
            fail_copy: (!fail_database).then_some(1),
            fail_database,
        };
        let failure = engine::sync(
            &interrupted,
            &prepared(request.clone()),
            &mut journal,
            &mut |_| {},
            &|| false,
        )
        .expect_err("corte");
        assert!(
            failure.error.to_string().contains("desconexión simulada"),
            "{}",
            failure.error
        );
        assert_eq!(
            std::fs::read(mount.join("iPod_Control/iTunes/iTunesDB")).expect("base tras corte"),
            old_db
        );
        let expected = if fail_database { 3 } else { 2 };
        assert_eq!(
            store
                .device_manifest(&device_id)
                .expect("diario incremental")
                .len(),
            expected
        );
        // Se pierde incluso el resultado del worker: solo queda el diario persistido.
        drop(failure);
        drop(store);
        let store = SqliteLibraryStore::open(&db, &cache).expect("reabrir SQLite");
        request.previous_manifest = store.device_manifest(&device_id).expect("recuperar diario");
        request.previous_catalogue = store
            .device_catalogue(&device_id)
            .expect("recuperar catálogo");
        let reconnected = IpodInterrumpido {
            root: DeviceRoot::open(&mount).expect("reconectar"),
            copies: Cell::new(0),
            fail_copy: None,
            fail_database: false,
        };
        let mut journal = StoreManifestJournal {
            store: &store,
            device_id: &device_id,
        };
        let outcome = engine::sync(
            &reconnected,
            &prepared(request),
            &mut journal,
            &mut |_| {},
            &|| false,
        );
        let recovered = save_synced_manifest(&store, &device_id, outcome).expect("recuperación");
        assert_eq!(recovered.unchanged, expected);
        assert_eq!(recovered.copied, 3 - expected);
        assert_eq!(reconnected.copies.get(), 3 - expected);
        assert_eq!(
            store
                .device_manifest(&device_id)
                .expect("manifiesto final")
                .len(),
            3
        );
    }
}

#[test]
fn el_diario_no_hace_checkpoint_y_el_checkpoint_final_no_aborta() {
    let (backing, device_id) = store_with_manifest();
    let store = crate::test_store::FaultyStore::new(std::sync::Arc::new(backing));
    store.set_fail_flush_durable(true);
    let mut journal = StoreManifestJournal {
        store: &store,
        device_id: &device_id,
    };
    journal
        .record(&manifest_entry(3, "c.mp3"))
        .expect("commit de copia");
    journal
        .forget(&DeviceRelativePath::new("a.mp3").expect("ruta"))
        .expect("commit de borrado");
    assert_eq!(store.flush_durable_calls(), 0);
    let manifest = vec![manifest_entry(2, "b.mp3"), manifest_entry(3, "c.mp3")];
    assert_eq!(
        store.device_manifest(&device_id).expect("manifiesto"),
        manifest
    );
    let outcome = SyncOutcome {
        manifest: manifest.clone(),
        ..SyncOutcome::default()
    };
    assert_eq!(
        save_synced_manifest(&store, &device_id, Ok(outcome.clone()))
            .expect("un checkpoint fallido no aborta"),
        outcome
    );
    assert_eq!(store.flush_durable_calls(), 1);
    assert_eq!(
        store.device_manifest(&device_id).expect("manifiesto"),
        manifest
    );

    let failure = SyncFailure {
        error: SyncError::Empty,
        manifest: manifest.clone(),
        playlist_files: Vec::new(),
        catalogue: CatalogueRecord::default(),
    };
    let failed = save_synced_manifest(&store, &device_id, Err(Box::new(failure)))
        .expect_err("conserva el error original");
    assert_eq!(failed.message, "the selection contains no tracks");
    assert_eq!(store.flush_durable_calls(), 2);
    assert_eq!(
        store.device_manifest(&device_id).expect("manifiesto"),
        manifest
    );
}
