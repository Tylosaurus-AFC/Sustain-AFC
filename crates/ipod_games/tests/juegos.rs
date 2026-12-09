//! Pruebas con iPods simulados (árboles temporales) y paquetes sintéticos.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use flate2::Crc;
use sustain_ipod_games::biblioteca::{Biblioteca, Filtro, Importacion};
use sustain_ipod_games::compat::Familia;
use sustain_ipod_games::operaciones::{self, Opciones};
use sustain_ipod_games::{Error, GAMEDATA_RW, GAMES_RO, IC_INFO, dispositivo, huella, paquete};

/// ZIP "guardado" (método 0) mínimo. `cifrado` marca la bandera 0 de la entrada; `crc_malo` la corrompe.
fn zip(entradas: &[(&str, &[u8])], cifrado: bool, crc_malo: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (nombre, datos) in entradas {
        let mut c = Crc::new();
        c.update(datos);
        let crc = if crc_malo { c.sum() ^ 1 } else { c.sum() };
        let off = out.len() as u32;
        let flags: u16 = u16::from(cifrado);
        let mut h = Vec::new();
        h.extend(0x0403_4b50u32.to_le_bytes());
        h.extend(20u16.to_le_bytes());
        h.extend(flags.to_le_bytes());
        h.extend(0u16.to_le_bytes()); // método
        h.extend([0u8; 4]); // hora/fecha
        h.extend(crc.to_le_bytes());
        h.extend((datos.len() as u32).to_le_bytes());
        h.extend((datos.len() as u32).to_le_bytes());
        h.extend((nombre.len() as u16).to_le_bytes());
        h.extend(0u16.to_le_bytes());
        out.extend(&h);
        out.extend(nombre.as_bytes());
        out.extend(*datos);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(flags.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend([0u8; 4]);
        central.extend(crc.to_le_bytes());
        central.extend((datos.len() as u32).to_le_bytes());
        central.extend((datos.len() as u32).to_le_bytes());
        central.extend((nombre.len() as u16).to_le_bytes());
        central.extend([0u8; 8]); // extra, comentario, disco, atributos internos
        central.extend(0u32.to_le_bytes()); // externos
        central.extend(off.to_le_bytes());
        central.extend(nombre.as_bytes());
    }
    let off_dir = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((entradas.len() as u16).to_le_bytes());
    out.extend((entradas.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(off_dir.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

fn manifest(guid: &str, nombre: &str, version: &str, plataformas: &[u32]) -> Vec<u8> {
    let plats: String = plataformas
        .iter()
        .map(|p| {
            format!(
                "<dict><key>PlatformID</key><integer>{p}</integer><key>PlatformVersion</key><integer>1</integer>\
                 <key>BuildID</key><integer>100{p}</integer><key>ExecutablePath</key><string>Executables/j_{p}.bin</string>\
                 <key>Size</key><integer>4</integer></dict>"
            )
        })
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>GUID</key><string>{guid}</string>\
         <key>Name</key><string>{nombre}</string><key>Version</key><string>{version}</string>\
         <key>Platforms</key><array>{plats}</array><key>Files</key><array><dict><key>Path</key><string>datos.dat</string>\
         <key>Digest</key><string>X</string></dict></array></dict></plist>"
    )
    .into_bytes()
}

fn sinf(cuenta: [u8; 4]) -> Vec<u8> {
    let mut user = vec![0, 0, 0, 12];
    user.extend(b"user");
    user.extend(cuenta);
    let mut schi = ((8 + user.len()) as u32).to_be_bytes().to_vec();
    schi.extend(b"schi");
    schi.extend(&user);
    let schm = [
        &[0, 0, 0, 20][..],
        b"schm",
        &[0, 0, 0, 0],
        b"itun",
        &[0, 0, 0, 0],
    ]
    .concat();
    let mut s = ((8 + schm.len() + schi.len()) as u32)
        .to_be_bytes()
        .to_vec();
    s.extend(b"sinf");
    s.extend(schm);
    s.extend(schi);
    s
}

struct Juego {
    guid: &'static str,
    nombre: &'static str,
    version: &'static str,
    plataformas: Vec<u32>,
    prefijo: Option<&'static str>,
}

fn ipg(dir: &Path, j: &Juego) -> PathBuf {
    let man = manifest(j.guid, j.nombre, j.version, &j.plataformas);
    let s = sinf([1, 2, 3, 4]);
    let mut nombres: Vec<(String, Vec<u8>)> = vec![
        ("datos.dat".into(), vec![7; 3000]),
        ("Resources/es/Description.xml".into(), b"<x/>".to_vec()),
        ("iTunesArtwork".into(), vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2]),
        ("iTunesMetaData".into(), meta()),
        ("Manifest.plist".into(), man),
        ("Manifest.plist.p7b".into(), vec![1; 10]),
    ];
    for p in &j.plataformas {
        nombres.push((format!("Executables/j_{p}.bin"), b"BIN!".to_vec()));
        nombres.push((format!("Executables/j_{p}.bin.sinf"), s.clone()));
    }
    let nombres: Vec<(String, Vec<u8>)> = match j.prefijo {
        Some(p) => {
            let mut v: Vec<_> = nombres
                .into_iter()
                .map(|(n, d)| (format!("{p}/{n}"), d))
                .collect();
            v.push((format!("{p}/.DS_Store"), vec![0; 4]));
            v
        }
        None => nombres,
    };
    let refs: Vec<(&str, &[u8])> = nombres
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    let ruta = dir.join(format!("{}-{}.ipg", j.nombre, j.version));
    fs::write(&ruta, zip(&refs, false, false)).unwrap();
    ruta
}

fn juego(guid: &'static str, plataformas: &[u32]) -> Juego {
    Juego {
        guid,
        nombre: "Prueba",
        version: "1.1",
        plataformas: plataformas.to_vec(),
        prefijo: None,
    }
}

/// iPod simulado con música, base, partidas y autorización ajenas a la operación.
fn ipod() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    for (p, d) in [
        ("iPod_Control/Music/F00/ABCD.m4a", &b"musica"[..]),
        ("iPod_Control/iTunes/iTunesDB", b"mhbd"),
        ("iPod_Control/iTunes/Play Counts", b"pc"),
        ("iPod_Control/Device/SysInfo", b"FamilyID: 33\nBuildID: 1\n"),
        (IC_INFO, b"\x00\x06\x00\x03secreto"),
        ("iPod_Control/Games_RO/1D000/Manifest.plist", b""),
        (
            "iPod_Control/GameData_RW/1D000/Phase Data/Phase Library",
            b"partida",
        ),
        ("iPod_Control/GameStats_WO/1D000/stats", b"st"),
        ("Notas/ajeno.txt", b"no tocar"),
    ] {
        fs::create_dir_all(r.join(p).parent().unwrap()).unwrap();
        fs::write(r.join(p), d).unwrap();
    }
    // Manifest real para el juego preinstalado.
    fs::write(
        r.join("iPod_Control/Games_RO/1D000/Manifest.plist"),
        manifest("1D000", "Phase", "1.0", &[1, 2, 3]),
    )
    .unwrap();
    t
}

fn todo(r: &Path) -> huella::Huella {
    huella::tomar_zonas(r, &["iPod_Control", "Notas"]).unwrap()
}

fn sin(h: &huella::Huella, prefijo: &str) -> huella::Huella {
    h.iter()
        .filter(|(k, _)| !k.starts_with(prefijo))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

#[test]
fn analiza_disposicion_plana_y_con_carpeta() {
    let t = tempfile::tempdir().unwrap();
    for prefijo in [None, Some("Tetris")] {
        let mut j = juego("66686", &[1, 2, 3]);
        j.prefijo = prefijo;
        let p = paquete::analizar(&ipg(t.path(), &j)).unwrap();
        assert_eq!(p.guid, "66686");
        assert_eq!(p.ids_plataforma(), vec![1, 2, 3]);
        assert_eq!(p.sinf.len(), 3);
        assert_eq!(p.sinf[0].cuenta, "01020304");
        assert_eq!(p.sinf[0].esquema, "itun");
        assert_eq!(p.idiomas, vec!["es"]);
        assert_eq!(p.prefijo.as_deref(), prefijo);
        assert!(p.avisos.is_empty(), "{:?}", p.avisos);
        // .DS_Store no cuenta.
        assert_eq!(p.archivos, 6 + 6);
    }
}

#[test]
fn rechaza_rutas_inseguras_y_zips_raros() {
    let t = tempfile::tempdir().unwrap();
    let man = manifest("1", "x", "1", &[2]);
    for malo in [
        "../fuera",
        "/abs",
        "a/../../b",
        "a\\b",
        "C:/x",
        "a/./b",
        "con\u{1}trol",
    ] {
        let p = t.path().join("m.ipg");
        fs::write(
            &p,
            zip(&[("Manifest.plist", &man), (malo, b"x")], false, false),
        )
        .unwrap();
        assert!(
            matches!(paquete::analizar(&p), Err(Error::RutaInsegura(_))),
            "{malo}"
        );
    }
    let p = t.path().join("c.ipg");
    fs::write(&p, zip(&[("Manifest.plist", &man)], true, false)).unwrap();
    assert!(matches!(paquete::analizar(&p), Err(Error::Paquete(_))));
    fs::write(&p, zip(&[("Manifest.plist", &man)], false, true)).unwrap();
    assert!(paquete::analizar(&p).is_err(), "CRC malo");
    fs::write(
        &p,
        zip(
            &[("Manifest.plist", &man), ("manifest.PLIST", &man)],
            false,
            false,
        ),
    )
    .unwrap();
    assert!(paquete::analizar(&p).is_err(), "duplicado en FAT32");
    fs::write(&p, b"no soy un zip, solo texto suficientemente largo").unwrap();
    assert!(paquete::analizar(&p).is_err());
    // ExecutablePath con traversal dentro del manifiesto.
    let mut m = String::from_utf8(manifest("1", "x", "1", &[2])).unwrap();
    m = m.replace("Executables/j_2.bin", "../../j.bin");
    fs::write(&p, zip(&[("Manifest.plist", m.as_bytes())], false, false)).unwrap();
    assert!(matches!(paquete::analizar(&p), Err(Error::RutaInsegura(_))));
    // GUID no hexadecimal (no puede ser nombre de carpeta).
    fs::write(
        &p,
        zip(
            &[("Manifest.plist", &manifest("../x", "x", "1", &[2]))],
            false,
            false,
        ),
    )
    .unwrap();
    assert!(matches!(paquete::analizar(&p), Err(Error::Manifest(_))));
}

#[test]
fn instala_sin_tocar_nada_ajeno() {
    let d = ipod();
    let t = tempfile::tempdir().unwrap();
    let antes = todo(d.path());
    let op = Opciones {
        familia: Some(Familia::Classic),
        espacio_libre: Some(1 << 30),
        ..Default::default()
    };
    let r =
        operaciones::instalar(d.path(), &ipg(t.path(), &juego("12345", &[1, 2, 3])), &op).unwrap();
    assert_eq!(r.guid, "12345");
    let g = d.path().join(GAMES_RO).join("12345");
    assert!(g.join("Manifest.plist").is_file());
    assert!(g.join("Executables/j_2.bin.sinf").is_file());
    assert!(!d.path().join(dispositivo::PREPARACION).exists());
    let despues = todo(d.path());
    // Lo único nuevo está en Games_RO/12345.
    assert!(huella::diferencias(&antes, &sin(&despues, "iPod_Control/Games_RO/12345")).is_empty());
    let e = dispositivo::escanear(d.path()).unwrap();
    assert_eq!(e.juegos.len(), 2);
    assert!(e.buscar("1d000").unwrap().tiene_partidas);
    assert!(e.autorizacion.is_some());
    assert_eq!(dispositivo::family_id(d.path()), Some(33));
}

#[test]
fn no_reinstala_ni_pisa() {
    let d = ipod();
    let t = tempfile::tempdir().unwrap();
    let op = Opciones::default();
    assert!(matches!(
        operaciones::instalar(d.path(), &ipg(t.path(), &juego("1D000", &[1, 2, 3])), &op),
        Err(Error::YaInstalado(_))
    ));
    // Variante en minúsculas de una carpeta existente.
    assert!(matches!(
        operaciones::instalar(d.path(), &ipg(t.path(), &juego("1d000", &[1, 2, 3])), &op),
        Err(Error::YaInstalado(_))
    ));
}

#[test]
fn incompatible_y_sin_espacio_no_escriben() {
    let d = ipod();
    let t = tempfile::tempdir().unwrap();
    let antes = todo(d.path());
    let viejo = ipg(t.path(), &juego("66666", &[1]));
    let op = Opciones {
        familia: Some(Familia::Classic),
        ..Default::default()
    };
    assert!(matches!(
        operaciones::instalar(d.path(), &viejo, &op),
        Err(Error::Incompatible(_))
    ));
    let op = Opciones {
        espacio_libre: Some(1000),
        ..Default::default()
    };
    assert!(matches!(
        operaciones::instalar(d.path(), &ipg(t.path(), &juego("ABC", &[2])), &op),
        Err(Error::SinEspacio { .. })
    ));
    assert!(huella::diferencias(&antes, &todo(d.path())).is_empty());
}

#[test]
fn corte_a_mitad_no_deja_juego_visible_y_se_reintenta() {
    let d = ipod();
    let t = tempfile::tempdir().unwrap();
    let paq = ipg(t.path(), &juego("BEEF", &[1, 2, 3]));
    let antes = todo(d.path());
    for n in 0..4 {
        let op = Opciones {
            fallar_tras: Some(n),
            ..Default::default()
        };
        assert!(operaciones::instalar(d.path(), &paq, &op).is_err());
        assert!(!d.path().join(GAMES_RO).join("BEEF").exists());
        assert!(
            huella::diferencias(&antes, &todo(d.path())).is_empty(),
            "corte {n}"
        );
    }
    let cancelar = || true;
    let op = Opciones {
        cancelar: Some(&cancelar),
        ..Default::default()
    };
    assert!(matches!(
        operaciones::instalar(d.path(), &paq, &op),
        Err(Error::Cancelado)
    ));
    // Restos de una desconexión real (la carpeta de preparación quedó): se limpian y se reintenta.
    fs::create_dir_all(d.path().join(dispositivo::PREPARACION).join("BEEF")).unwrap();
    fs::write(
        d.path()
            .join(dispositivo::PREPARACION)
            .join("BEEF/datos.dat"),
        b"a medias",
    )
    .unwrap();
    assert!(dispositivo::escanear(d.path()).unwrap().restos_preparacion);
    assert!(operaciones::limpiar_preparacion(d.path()).unwrap());
    operaciones::instalar(d.path(), &paq, &Opciones::default()).unwrap();
    assert!(
        d.path()
            .join(GAMES_RO)
            .join("BEEF/Manifest.plist")
            .is_file()
    );
}

#[test]
fn desinstalar_respalda_y_conserva_partidas() {
    let d = ipod();
    let b = tempfile::tempdir().unwrap();
    let r = operaciones::desinstalar(d.path(), "1d000", b.path()).unwrap();
    assert!(r.partidas_conservadas);
    assert!(!d.path().join(GAMES_RO).join("1D000").exists());
    assert!(
        d.path()
            .join(GAMEDATA_RW)
            .join("1D000/Phase Data/Phase Library")
            .is_file()
    );
    assert!(d.path().join(IC_INFO).is_file());
    assert!(
        b.path()
            .join("iPod_Control/Games_RO/1D000/Manifest.plist")
            .is_file()
    );
    assert!(
        b.path()
            .join("iPod_Control/GameData_RW/1D000/Phase Data/Phase Library")
            .is_file()
    );
    // Y se puede devolver desde el respaldo.
    let res = operaciones::restaurar(d.path(), b.path(), false, None).unwrap();
    assert!(
        res.copiados
            .iter()
            .any(|c| c.ends_with("1D000/Manifest.plist"))
    );
    assert!(
        dispositivo::escanear(d.path())
            .unwrap()
            .buscar("1D000")
            .is_some()
    );
    assert!(matches!(
        operaciones::desinstalar(d.path(), "FFFF", b.path()),
        Err(Error::NoInstalado(_))
    ));
}

#[test]
fn respaldo_y_restauracion_no_borran_ni_pisan() {
    let d = ipod();
    let b = tempfile::tempdir().unwrap();
    let m = operaciones::respaldar(d.path(), b.path(), None).unwrap();
    assert!(m.archivos.contains_key(IC_INFO));
    assert!(m.archivos.keys().all(|k| {
        sustain_ipod_games::ZONAS_PROTEGIDAS
            .iter()
            .any(|z| k.starts_with(z))
    }));
    // Se pierde una partida y cambia otra.
    fs::remove_file(
        d.path()
            .join("iPod_Control/GameData_RW/1D000/Phase Data/Phase Library"),
    )
    .unwrap();
    fs::write(
        d.path().join("iPod_Control/GameStats_WO/1D000/stats"),
        b"nuevo",
    )
    .unwrap();
    fs::write(
        d.path().join("iPod_Control/GameData_RW/extra"),
        b"no estaba",
    )
    .unwrap();
    let r = operaciones::restaurar(d.path(), b.path(), false, None).unwrap();
    assert_eq!(
        r.copiados,
        vec!["iPod_Control/GameData_RW/1D000/Phase Data/Phase Library".to_owned()]
    );
    assert_eq!(
        r.conflictos,
        vec!["iPod_Control/GameStats_WO/1D000/stats".to_owned()]
    );
    assert_eq!(
        fs::read(d.path().join("iPod_Control/GameStats_WO/1D000/stats")).unwrap(),
        b"nuevo"
    );
    assert!(d.path().join("iPod_Control/GameData_RW/extra").is_file());
    let r = operaciones::restaurar(
        d.path(),
        b.path(),
        true,
        Some(&["iPod_Control/GameStats_WO".into()]),
    )
    .unwrap();
    assert_eq!(r.copiados.len(), 1);
    // Un respaldo dañado no se restaura en absoluto.
    fs::write(b.path().join(IC_INFO), b"alterado").unwrap();
    fs::remove_file(d.path().join(IC_INFO)).unwrap();
    assert!(matches!(
        operaciones::restaurar(d.path(), b.path(), false, None),
        Err(Error::Respaldo(_))
    ));
    assert!(!d.path().join(IC_INFO).exists());
}

#[test]
fn escaneo_detecta_incompletos() {
    let d = ipod();
    fs::create_dir_all(d.path().join(GAMES_RO).join("ABCDE")).unwrap();
    fs::write(d.path().join(GAMES_RO).join("ABCDE/datos"), b"x").unwrap();
    let e = dispositivo::escanear(d.path()).unwrap();
    assert!(e.buscar("ABCDE").unwrap().problema.is_some());
}

#[test]
fn biblioteca_importa_deduplica_y_filtra() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("src");
    fs::create_dir_all(&src).unwrap();
    let a = ipg(
        &src,
        &Juego {
            guid: "66666",
            nombre: "Tetris",
            version: "1.0",
            plataformas: vec![1],
            prefijo: Some("Tetris"),
        },
    );
    let b = ipg(
        &src,
        &Juego {
            guid: "66666",
            nombre: "Tetris",
            version: "1.2",
            plataformas: vec![1, 2, 3],
            prefijo: None,
        },
    );
    ipg(
        &src,
        &Juego {
            guid: "1D000",
            nombre: "Phase",
            version: "1.0",
            plataformas: vec![1, 2, 3],
            prefijo: None,
        },
    );
    fs::write(src.join("roto.ipg"), b"basura").unwrap();
    let mut bib = Biblioteca::abrir(&t.path().join("bib")).unwrap();
    let r = bib.importar_carpeta(&src).unwrap();
    assert_eq!(r.len(), 4);
    assert_eq!(r.iter().filter(|x| x.resultado.is_err()).count(), 1);
    assert_eq!(bib.importar(&a).unwrap().0, Importacion::Duplicado);
    assert_eq!(bib.fichas.len(), 3);
    let _ = b;
    let bib = Biblioteca::abrir(&t.path().join("bib")).unwrap(); // índice persistido
    assert_eq!(bib.fichas.len(), 3);
    assert!(bib.ruta_caratula(&bib.fichas[0]).unwrap().is_file());
    let f = Filtro {
        texto: Some("tetr"),
        familia: Some(Familia::Classic),
        solo_compatibles: true,
    };
    let v = bib.buscar(&f);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].version, "1.2");
    assert_eq!(
        bib.mejor_para("66666", Familia::Classic).unwrap().version,
        "1.2"
    );
    assert_eq!(
        bib.mejor_para("66666", Familia::Video5G).unwrap().version,
        "1.2"
    );
    assert!(bib.mejor_para("66666", Familia::SinJuegos).is_none());
}

/// Con paquetes reales: `IPG_DIR=<carpeta> cargo test -p sustain-ipod-games -- --ignored`.
#[test]
#[ignore = "necesita IPG_DIR con paquetes reales"]
fn paquetes_reales() {
    let dir = std::env::var("IPG_DIR").unwrap();
    let mut n = 0;
    for e in fs::read_dir(dir).unwrap().flatten() {
        if e.path()
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("ipg"))
        {
            let p = paquete::analizar(&e.path())
                .unwrap_or_else(|err| panic!("{}: {err}", e.path().display()));
            assert!(!p.sinf.is_empty());
            n += 1;
        }
    }
    assert!(n > 0);
}

/// `iTunesMetaData` mínimo: `meta` › `ilst` › `©nam` y `apID` (que no debe leerse).
fn meta() -> Vec<u8> {
    let atomo = |n: &[u8], v: &[u8]| {
        let mut data = ((16 + v.len()) as u32).to_be_bytes().to_vec();
        data.extend(b"data");
        data.extend(1u32.to_be_bytes());
        data.extend([0; 4]);
        data.extend(v);
        let mut a = ((8 + data.len()) as u32).to_be_bytes().to_vec();
        a.extend(n);
        a.extend(data);
        a
    };
    let ilst_cuerpo = [
        atomo(b"\xa9nam", b"Prueba"),
        atomo(b"apID", b"alguien@example.com"),
    ]
    .concat();
    let mut ilst = ((8 + ilst_cuerpo.len()) as u32).to_be_bytes().to_vec();
    ilst.extend(b"ilst");
    ilst.extend(ilst_cuerpo);
    let mut m = ((12 + ilst.len()) as u32).to_be_bytes().to_vec();
    m.extend(b"meta");
    m.extend([0; 4]);
    m.extend(ilst);
    m
}

#[test]
fn metadatos_sin_datos_personales() {
    let t = tempfile::tempdir().unwrap();
    let p = paquete::analizar(&ipg(t.path(), &juego("ABC", &[2]))).unwrap();
    assert_eq!(p.metadatos.titulo.as_deref(), Some("Prueba"));
    let json = serde_json::to_string(&p).unwrap();
    assert!(
        !json.contains("example.com"),
        "el correo de la cuenta no debe salir del paquete"
    );
}

/// Instala un `.ipg` real en un iPod simulado y compara con la copia que hizo iTunes en un iPod real:
/// `IPG_DIR=… GAMES_RO_REF=…/iPod_Control/Games_RO cargo test -p sustain-ipod-games -- --ignored`.
/// Deben coincidir todos los archivos salvo `iTunesMetaData` y los `.sinf` (iTunes los personaliza por cuenta).
#[test]
#[ignore = "necesita IPG_DIR y GAMES_RO_REF"]
fn instalacion_real_coincide_con_itunes() {
    let dir = PathBuf::from(std::env::var("IPG_DIR").unwrap());
    let referencia = PathBuf::from(std::env::var("GAMES_RO_REF").unwrap());
    let mut comparados = 0;
    for nombre in ["Phase.ipg", "Asphalt4.ipg", "Peggle.ipg"] {
        let ipg = dir.join(nombre);
        let d = tempfile::tempdir().unwrap();
        let r = operaciones::instalar(
            d.path(),
            &ipg,
            &Opciones {
                familia: Some(Familia::Classic),
                ..Default::default()
            },
        )
        .unwrap();
        let mio = huella::tomar_zonas(&d.path().join(GAMES_RO), &[&r.guid]).unwrap();
        let suyo = huella::tomar_zonas(&referencia, &[&r.guid]).unwrap();
        assert_eq!(
            mio.keys().collect::<Vec<_>>(),
            suyo.keys().collect::<Vec<_>>(),
            "{nombre}: mismos archivos"
        );
        let distintos: Vec<_> = mio
            .iter()
            .filter(|(k, v)| suyo[*k] != **v)
            .map(|(k, _)| k.clone())
            .collect();
        assert!(
            distintos
                .iter()
                .all(|k| Path::new(k).extension().is_some_and(|x| x == "sinf")
                    || k.ends_with("iTunesMetaData")),
            "{nombre}: {distintos:?}"
        );
        comparados += mio.len();
    }
    assert!(comparados > 100);
}

#[test]
fn importa_e_instala_carpetas_preparadas() {
    let t = tempfile::tempdir().unwrap();
    // Un árbol como el del proyecto de preservación: <raíz>/iPod_Control/Games_RO/<GUID>/…
    let arbol = t.path().join("arbol");
    let g = arbol.join(GAMES_RO).join("66686");
    fs::create_dir_all(g.join("Executables")).unwrap();
    fs::write(
        g.join("Manifest.plist"),
        manifest("66686", "Tetris", "1.2", &[1, 2, 3]),
    )
    .unwrap();
    for p in [1, 2, 3] {
        fs::write(g.join(format!("Executables/j_{p}.bin")), b"BIN!").unwrap();
        fs::write(
            g.join(format!("Executables/j_{p}.bin.sinf")),
            sinf([9, 9, 9, 9]),
        )
        .unwrap();
    }
    fs::write(g.join(".DS_Store"), b"x").unwrap();
    let p = paquete::analizar(&g).unwrap();
    assert_eq!(
        (p.guid.as_str(), p.version.as_str(), p.archivos),
        ("66686", "1.2", 7)
    );
    let mut bib = Biblioteca::abrir(&t.path().join("bib")).unwrap();
    let r = bib.importar_carpeta(&arbol).unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!(bib.importar(&g).unwrap().0, Importacion::Duplicado);
    let ficha = bib.fichas[0].clone();
    assert!(ficha.carpeta);
    let copia = bib.ruta_paquete(&ficha);
    assert!(copia.join("Manifest.plist").is_file());
    assert!(!copia.join(".DS_Store").exists());
    let d = ipod();
    let i = operaciones::instalar(
        d.path(),
        &copia,
        &Opciones {
            familia: Some(Familia::Classic),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(i.archivos, 7);
    assert_eq!(
        huella::tomar_zonas(&d.path().join(GAMES_RO), &["66686"])
            .unwrap()
            .len(),
        huella::tomar_zonas(&copia, &["."]).unwrap().len()
    );
}

#[cfg(unix)]
#[test]
fn carpeta_con_enlace_simbolico_se_rechaza() {
    let t = tempfile::tempdir().unwrap();
    let g = t.path().join("ABC");
    fs::create_dir_all(&g).unwrap();
    fs::write(g.join("Manifest.plist"), manifest("ABC", "x", "1", &[2])).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", g.join("robo")).unwrap();
    assert!(matches!(paquete::analizar(&g), Err(Error::RutaInsegura(_))));
}
