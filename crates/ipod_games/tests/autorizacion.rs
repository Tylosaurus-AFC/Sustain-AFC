//! Diagnóstico de autorización, identidad del iPod y recuperación de desinstalaciones incompletas.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use sustain_ipod_games::autorizacion::{self, Identidad};
use sustain_ipod_games::compat::Familia;
use sustain_ipod_games::operaciones;
use sustain_ipod_games::{GAMEDATA_RW, GAMES_RO, IC_INFO, huella};

fn sinf(cuenta: [u8; 4]) -> Vec<u8> {
    let mut user = vec![0, 0, 0, 12];
    user.extend(b"user");
    user.extend(cuenta);
    let mut schi = ((8 + user.len()) as u32).to_be_bytes().to_vec();
    schi.extend(b"schi");
    schi.extend(&user);
    let mut s = ((8 + schi.len()) as u32).to_be_bytes().to_vec();
    s.extend(b"sinf");
    s.extend(schi);
    s
}

const MANIFEST: &str = "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>GUID</key><string>66686</string>\
<key>Name</key><string>Tetris</string><key>Version</key><string>1.2</string><key>Platforms</key><array><dict>\
<key>PlatformID</key><integer>2</integer><key>ExecutablePath</key><string>Executables/t.bin</string></dict>\
</array></dict></plist>";

const SYSINFO_EXT: &str = "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>FamilyID</key><integer>33</integer>\
<key>UpdaterFamilyID</key><integer>33</integer><key>VisibleBuildID</key><string>2.0.1</string>\
<key>FireWireGUID</key><string>000A27001A2B3C4D</string><key>ModelNumStr</key><string>xB562</string></dict></plist>";

fn escribir(raiz: &Path, rel: &str, datos: &[u8]) {
    fs::create_dir_all(raiz.join(rel).parent().unwrap()).unwrap();
    fs::write(raiz.join(rel), datos).unwrap();
}

/// Classic 6.5G restaurado: SysInfoExtended, iTunesDB, Tetris instalado, IC-Info y una partida.
fn ipod(ic_info: bool) -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    escribir(
        r,
        "iPod_Control/Device/SysInfoExtended",
        SYSINFO_EXT.as_bytes(),
    );
    escribir(r, "iPod_Control/iTunes/iTunesDB", b"mhbd\x68\0\0\0resto");
    escribir(r, "iPod_Control/Music/F00/A.m4a", b"musica");
    escribir(
        r,
        &format!("{GAMES_RO}/66686/Manifest.plist"),
        MANIFEST.as_bytes(),
    );
    escribir(r, &format!("{GAMES_RO}/66686/Executables/t.bin"), b"BIN");
    escribir(
        r,
        &format!("{GAMES_RO}/66686/Executables/t.bin.sinf"),
        &sinf([0x08, 0xc3, 0xe0, 0x48]),
    );
    escribir(r, &format!("{GAMEDATA_RW}/66686/save"), b"partida");
    if ic_info {
        let mut ic = vec![0, 6, 0, 2];
        ic.extend([0u8; 20 + 16 * 4 - 4]);
        escribir(r, IC_INFO, &ic);
    }
    t
}

#[test]
fn identidad_desde_sysinfoextended_y_sysinfo() {
    let d = ipod(true);
    let id = autorizacion::identidad(d.path());
    assert_eq!((id.family_id, id.updater_family_id), (Some(33), Some(33)));
    assert_eq!(id.firmware.as_deref(), Some("2.0.1"));
    assert_eq!(id.modelo.as_deref(), Some("xB562"));
    assert_eq!(
        id.guid_final.as_deref(),
        Some("…3C4D"),
        "nunca el GUID completo"
    );
    assert_eq!(id.familia(), Some(Familia::Classic));

    let t = tempfile::tempdir().unwrap();
    escribir(
        t.path(),
        "iPod_Control/Device/SysInfo",
        b"ModelNumStr: xA002\nFamilyID: 13\nvisibleBuildID: 0x01318000 (1.3)\n",
    );
    let id = autorizacion::identidad(t.path());
    assert_eq!(
        (id.familia(), id.firmware.as_deref()),
        (Some(Familia::Video5G), Some("1.3"))
    );
}

#[test]
fn ipod_desconocido_no_se_supone_classic() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(autorizacion::identidad(t.path()).familia(), None);
    let d = autorizacion::diagnosticar(t.path(), None).unwrap();
    assert!(d.familia.is_none());
    assert!(d.conclusiones[0].contains("desconocido"));
    escribir(t.path(), "iPod_Control/Device/SysInfo", b"FamilyID: 99\n");
    assert_eq!(
        autorizacion::identidad(t.path()).familia(),
        Some(Familia::SinJuegos)
    );
    assert_eq!(Identidad::default().familia(), None);
}

#[test]
fn diagnostico_por_cuenta_y_coleccion() {
    let d = ipod(true);
    let dir = d.path().join(GAMES_RO).join("66686");
    let igual = autorizacion::huella_iopenpod(&dir).unwrap();
    let mut cat = BTreeMap::from([("66686".to_owned(), igual)]);
    let x = autorizacion::diagnosticar(d.path(), Some(&cat)).unwrap();
    assert_eq!(x.firmware_coincide, Some(true));
    assert!(x.itunesdb_cabecera_ok);
    let ic = x.ic_info.as_ref().unwrap();
    assert!(ic.forma_valida);
    assert_eq!(ic.version.as_deref(), Some("0x00060002"));
    assert_eq!(
        x.cuentas_requeridas.get("08c3e048").unwrap(),
        &vec!["66686".to_owned()]
    );
    assert_eq!(x.juegos[0].en_coleccion_iopenpod, Some(true));
    assert!(
        x.conclusiones
            .iter()
            .any(|c| c.contains("solo se sabe descifrándolo")),
        "presente no es autorizado"
    );
    cat.insert("66686".into(), "0".repeat(64));
    let x = autorizacion::diagnosticar(d.path(), Some(&cat)).unwrap();
    assert_eq!(x.juegos[0].en_coleccion_iopenpod, Some(false));

    let sin = ipod(false);
    let x = autorizacion::diagnosticar(sin.path(), None).unwrap();
    assert!(x.ic_info.is_none());
    assert!(
        x.conclusiones
            .iter()
            .any(|c| c.contains("ningún juego puede arrancar"))
    );
}

#[test]
fn diagnostico_no_escribe_y_el_registro_no_lleva_datos_sensibles() {
    let d = ipod(true);
    let antes = huella::tomar_zonas(d.path(), &["iPod_Control"]).unwrap();
    let x = autorizacion::diagnosticar(d.path(), None).unwrap();
    assert!(
        huella::diferencias(
            &antes,
            &huella::tomar_zonas(d.path(), &["iPod_Control"]).unwrap()
        )
        .is_empty()
    );
    let log = tempfile::tempdir().unwrap();
    let f = log.path().join("registro.jsonl");
    autorizacion::registrar(&f, "diagnostico", &x, "prueba").unwrap();
    autorizacion::registrar(&f, "diagnostico", &x, "prueba").unwrap();
    let t = fs::read_to_string(&f).unwrap();
    assert_eq!(t.lines().count(), 2);
    assert!(!t.contains("08c3e048"), "sin ids de cuenta");
    assert!(!t.contains("000A27001A2B"), "sin GUID completo");
    assert!(t.contains("\"cuentas_requeridas\":1"));
}

#[test]
fn firmware_distinto_al_verificado_se_advierte() {
    let d = ipod(true);
    let p = d.path().join("iPod_Control/Device/SysInfoExtended");
    let t = fs::read_to_string(&p).unwrap().replace("2.0.1", "2.0.0");
    fs::write(&p, t).unwrap();
    let x = autorizacion::diagnosticar(d.path(), None).unwrap();
    assert_eq!(x.firmware_coincide, Some(false));
    assert!(
        x.conclusiones
            .iter()
            .any(|c| c.contains("confirmación expresa"))
    );
}

#[test]
fn desinstalacion_cortada_se_revierte_o_se_completa() {
    for revertir in [true, false] {
        let d = ipod(true);
        let b = tempfile::tempdir().unwrap();
        assert!(operaciones::desinstalar_con_corte(d.path(), "66686", b.path()).is_err());
        let g = d.path().join(GAMES_RO).join("66686");
        assert!(!g.join("Manifest.plist").exists() && g.join("Executables/t.bin").exists());
        let p = operaciones::pendientes(d.path());
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].carpeta, "66686");
        operaciones::recuperar(d.path(), &p[0], revertir).unwrap();
        assert!(operaciones::pendientes(d.path()).is_empty());
        assert!(!d.path().join(operaciones::DIARIO).exists());
        assert_eq!(g.join("Manifest.plist").is_file(), revertir);
        assert_eq!(g.exists(), revertir);
        // Partidas, autorización y música, siempre intactas.
        assert!(d.path().join(GAMEDATA_RW).join("66686/save").is_file());
        assert!(d.path().join(IC_INFO).is_file());
        assert!(d.path().join("iPod_Control/Music/F00/A.m4a").is_file());
    }
}

#[test]
fn recuperar_con_respaldo_danado_no_toca_nada() {
    let d = ipod(true);
    let b = tempfile::tempdir().unwrap();
    assert!(operaciones::desinstalar_con_corte(d.path(), "66686", b.path()).is_err());
    fs::write(
        b.path().join(GAMES_RO).join("66686/Executables/t.bin"),
        b"ALTERADO",
    )
    .unwrap();
    let antes = huella::tomar_zonas(d.path(), &["iPod_Control"]).unwrap();
    let p = operaciones::pendientes(d.path());
    for revertir in [true, false] {
        assert!(operaciones::recuperar(d.path(), &p[0], revertir).is_err());
    }
    assert!(
        huella::diferencias(
            &antes,
            &huella::tomar_zonas(d.path(), &["iPod_Control"]).unwrap()
        )
        .is_empty()
    );
    assert_eq!(
        operaciones::pendientes(d.path()).len(),
        1,
        "el diario se queda para reintentar"
    );
}

/// Con la colección real y el catálogo de iOpenPod:
/// `GAMES_RO_REF=…/Games_RO IOPENPOD_CATALOGO=…/game-downloads.json cargo test -- --ignored`.
#[test]
#[ignore = "necesita GAMES_RO_REF e IOPENPOD_CATALOGO"]
fn coleccion_local_igual_a_la_de_iopenpod() {
    let ro = std::path::PathBuf::from(std::env::var("GAMES_RO_REF").unwrap());
    let cat =
        autorizacion::catalogo_iopenpod(Path::new(&std::env::var("IOPENPOD_CATALOGO").unwrap()))
            .unwrap();
    let mut n = 0;
    for e in fs::read_dir(&ro).unwrap().flatten() {
        let g = e.file_name().to_string_lossy().to_ascii_uppercase();
        let esperada = cat.get(&g).unwrap_or_else(|| panic!("{g} no catalogado"));
        assert_eq!(
            &autorizacion::huella_iopenpod(&e.path()).unwrap(),
            esperada,
            "{g}"
        );
        n += 1;
    }
    assert_eq!(n, 49);
}
