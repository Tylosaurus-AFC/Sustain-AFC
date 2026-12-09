// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: servidor DAAP de solo lectura y publicación Avahi.
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use sustain_domain::{SharingSettings, Track};

#[derive(Clone)]
pub struct SharedList {
    pub id: i64,
    pub name: String,
    pub tracks: Vec<i64>,
}
#[derive(Clone)]
struct Catalogue {
    name: String,
    root: PathBuf,
    tracks: Vec<Track>,
    lists: Vec<SharedList>,
}
pub(crate) struct SharingServer {
    stop: Arc<AtomicBool>,
    publisher: Child,
    workers: Vec<thread::JoinHandle<()>>,
    catalogue: Arc<RwLock<Arc<Catalogue>>>,
}
impl Drop for SharingServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
        stop_tied(&mut self.publisher);
    }
}

// Sustain300e: si el proceso muere sin ejecutar Drop (señal, cierre de sesión, fallo), el
// publicador quedaba huérfano. Un guardián de `sh` lee de una tubería que solo tiene este
// proceso: al cerrarse (por Drop o porque el proceso murió) termina el programa vigilado.
const GUARDIAN: &str =
    r#""$0" "$@" </dev/null & hijo=$!; cat >/dev/null; kill "$hijo" 2>/dev/null; wait "$hijo""#;

fn tied_command(program: &str) -> Command {
    let mut command = Command::new("sh");
    command
        .args(["-c", GUARDIAN, program])
        .stdin(Stdio::piped());
    command
}

fn stop_tied(child: &mut Child) {
    // No se usa kill(): mataría al guardián y dejaría vivo al programa.
    drop(child.stdin.take());
    let _ = child.wait();
}

// Sustain300e: libsecret recibe el secreto por stdin, nunca como argumento ni en TOML.
pub fn store_password(password: &str) -> Result<(), String> {
    let mut child = Command::new("secret-tool")
        .args([
            "store",
            &format!("--label={} DAAP", sustain_domain::identity::APP_NAME),
            "application",
            sustain_domain::identity::XDG_NAME,
            "purpose",
            "daap",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "libsecret: secret-tool".to_owned())?;
    child
        .stdin
        .take()
        .ok_or("libsecret: stdin")?
        .write_all(password.as_bytes())
        .map_err(|e| e.to_string())?;
    if child.wait().map_err(|e| e.to_string())?.success() {
        Ok(())
    } else {
        Err("libsecret".into())
    }
}
fn password() -> Result<String, String> {
    let out = Command::new("secret-tool")
        .args([
            "lookup",
            "application",
            sustain_domain::identity::XDG_NAME,
            "purpose",
            "daap",
        ])
        .output()
        .map_err(|_| "libsecret: secret-tool".to_owned())?;
    if !out.status.success() {
        return Err("libsecret".into());
    }
    let mut value = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
    if value.ends_with('\n') {
        value.pop();
    }
    if value.is_empty() {
        return Err("libsecret: empty".into());
    }
    Ok(value)
}
impl SharingServer {
    pub(crate) fn start(
        settings: &SharingSettings,
        root: PathBuf,
        tracks: Vec<Track>,
        lists: Vec<SharedList>,
    ) -> Result<Self, String> {
        let secret = if settings.password_required {
            Some(password()?)
        } else {
            None
        };
        if settings.name.trim().is_empty()
            || settings.name.len() > 63
            || settings.name.contains(['\r', '\n'])
        {
            return Err("DAAP: name".into());
        }
        let catalogue = Arc::new(RwLock::new(Arc::new(shared_catalogue(
            settings, root, tracks, lists,
        ))));
        let listener = TcpListener::bind(("0.0.0.0", 3689)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let publisher = tied_command("avahi-publish-service")
            .args([
                "--no-fail",
                "--",
                &settings.name,
                "_daap._tcp",
                "3689",
                "txtvers=1",
                "Version=196610",
                &format!("Machine Name={}", sustain_domain::identity::APP_NAME),
                if secret.is_some() {
                    "Password=true"
                } else {
                    "Password=false"
                },
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Avahi: avahi-publish-service".to_owned())?;
        let stop = Arc::new(AtomicBool::new(false));
        // Cuatro trabajadores acotan conexiones, memoria y lecturas simultáneas.
        let mut workers = Vec::new();
        for _ in 0..4 {
            let listener = listener.try_clone().map_err(|e| e.to_string())?;
            let catalogue = catalogue.clone();
            let stop = stop.clone();
            let secret = secret.clone();
            workers.push(thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            if let Ok(c) = catalogue.read().map(|c| c.clone()) {
                                let _ = serve(&mut stream, &c, secret.as_deref(), &stop);
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(100))
                        }
                        Err(_) => break,
                    }
                }
            }));
        }
        Ok(Self {
            stop,
            publisher,
            workers,
            catalogue,
        })
    }
}
fn shared_catalogue(
    settings: &SharingSettings,
    root: PathBuf,
    tracks: Vec<Track>,
    mut lists: Vec<SharedList>,
) -> Catalogue {
    lists.retain(|list| !settings.selected_only || settings.playlists.contains(&list.id));
    let allowed: BTreeSet<_> = lists
        .iter()
        .flat_map(|l| l.tracks.iter().copied())
        .collect();
    let tracks = tracks
        .into_iter()
        .filter(|t| !settings.selected_only || allowed.contains(&t.id.get()))
        .collect();
    Catalogue {
        name: settings.name.clone(),
        root,
        tracks,
        lists,
    }
}
fn atom(tag: &str, bytes: impl AsRef<[u8]>) -> Vec<u8> {
    let bytes = bytes.as_ref();
    let mut out = tag.as_bytes().to_vec();
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
    out
}
fn num(tag: &str, value: u32) -> Vec<u8> {
    atom(tag, value.to_be_bytes())
}
fn container(tag: &str, children: Vec<Vec<u8>>) -> Vec<u8> {
    atom(tag, children.concat())
}
fn listing(tag: &str, rows: Vec<Vec<u8>>) -> Vec<u8> {
    container(
        tag,
        vec![
            num("mstt", 200),
            atom("muty", [0]),
            num("mtco", rows.len() as u32),
            num("mrco", rows.len() as u32),
            container("mlcl", rows),
        ],
    )
}
fn item(track: &Track) -> Vec<u8> {
    let m = &track.metadata;
    let format = track
        .location
        .relative_path
        .as_path()
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("mp3");
    container(
        "mlit",
        vec![
            num("miid", track.id.get() as u32),
            atom("mper", track.id.get().to_be_bytes()),
            atom("mikd", [2]),
            atom("minm", m.title.as_deref().unwrap_or("")),
            atom("asar", m.artist.as_deref().unwrap_or("")),
            atom("asal", m.album.as_deref().unwrap_or("")),
            atom("asgn", m.genre.as_deref().unwrap_or("")),
            num("astm", m.duration.map_or(0, |d| d.as_millis() as u32)),
            atom("asfm", format),
            atom("astn", (m.track_number.unwrap_or(0) as u16).to_be_bytes()),
            atom("asyr", (m.year.unwrap_or(0) as u16).to_be_bytes()),
        ],
    )
}
fn metadata(path: &str, c: &Catalogue, protected: bool) -> Option<Vec<u8>> {
    match path {
        "/content-codes" => Some(content_codes()),
        "/server-info" => Some(container(
            "msrv",
            vec![
                num("mstt", 200),
                num("mpro", 0x0002_0000),
                num("apro", 0x0003_0000),
                atom("minm", &c.name),
                atom("msau", [if protected { 2 } else { 0 }]),
                atom("mslr", [1]),
                num("mstm", 1800),
                num("msdc", 1),
                atom("msup", [0]),
                atom("msex", [0]),
                atom("msbr", [0]),
                atom("msqy", [0]),
                atom("msix", [0]),
                atom("msrs", [0]),
            ],
        )),
        "/login" => Some(container("mlog", vec![num("mstt", 200), num("mlid", 1)])),
        "/update" => Some(container("mupd", vec![num("mstt", 200), num("musr", 1)])),
        "/databases" => Some(listing(
            "avdb",
            vec![container(
                "mlit",
                vec![
                    num("miid", 1),
                    atom("mper", 1u64.to_be_bytes()),
                    atom("minm", &c.name),
                    num("mimc", c.tracks.len() as u32),
                    num("mctc", c.lists.len() as u32 + 1),
                ],
            )],
        )),
        "/databases/1/items" => Some(listing("adbs", c.tracks.iter().map(item).collect())),
        "/databases/1/containers" => {
            let row = |id, name: &str, count, base| {
                container(
                    "mlit",
                    vec![
                        num("miid", id),
                        atom("mper", u64::from(id).to_be_bytes()),
                        atom("minm", name),
                        num("mimc", count),
                        atom("abpl", [base]),
                    ],
                )
            };
            let mut rows = vec![row(1, &c.name, c.tracks.len() as u32, 1)];
            rows.extend(
                c.lists
                    .iter()
                    .map(|l| row(l.id as u32 + 2, &l.name, l.tracks.len() as u32, 0)),
            );
            Some(listing("aply", rows))
        }
        _ => {
            let rest = path
                .strip_prefix("/databases/1/containers/")?
                .strip_suffix("/items")?;
            let id: i64 = rest.parse().ok()?;
            let ids = if id == 1 {
                c.tracks.iter().map(|t| t.id.get()).collect()
            } else {
                c.lists.iter().find(|l| l.id + 2 == id)?.tracks.clone()
            };
            Some(listing(
                "apso",
                ids.iter()
                    .enumerate()
                    .map(|(i, id)| {
                        container(
                            "mlit",
                            vec![
                                atom("mikd", [2]),
                                num("miid", *id as u32),
                                num("mcti", i as u32 + 1),
                                num("mpco", 1),
                            ],
                        )
                    })
                    .collect(),
            ))
        }
    }
}
fn response(
    stream: &mut TcpStream,
    status: &str,
    body: &[u8],
    extra: &str,
    head: bool,
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nConnection: close\r\nDAAP-Server: {}\r\nContent-Type: application/x-dmap-tagged\r\nContent-Length: {}\r\n{extra}\r\n",
        sustain_domain::identity::APP_NAME,
        body.len()
    )?;
    if !head {
        stream.write_all(body)?;
    }
    Ok(())
}
// Rangos simples, incluidos sufijos y fin abierto; nunca se acepta un rango fuera del archivo.
fn byte_range(value: &str, size: u64) -> Option<(u64, u64)> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    if size == 0 {
        return None;
    }
    if start.is_empty() {
        let n: u64 = end.parse().ok()?;
        return (n > 0).then_some((size.saturating_sub(n), size - 1));
    }
    let start: u64 = start.parse().ok()?;
    let end = if end.is_empty() {
        size - 1
    } else {
        end.parse::<u64>().ok()?.min(size - 1)
    };
    (start <= end && start < size).then_some((start, end))
}
fn serve(
    stream: &mut TcpStream,
    c: &Catalogue,
    password: Option<&str>,
    stop: &AtomicBool,
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut bytes = Vec::new();
    let began = std::time::Instant::now();
    while !bytes.ends_with(b"\r\n\r\n") {
        if bytes.len() >= 16384 || stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let Some(remaining) = Duration::from_secs(5).checked_sub(began.elapsed()) else {
            return Ok(());
        };
        stream.set_read_timeout(Some(remaining.max(Duration::from_millis(1))))?;
        let mut byte = [0];
        if stream.read(&mut byte)? == 0 {
            return Ok(());
        }
        bytes.push(byte[0]);
    }
    let text =
        String::from_utf8(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "HTTP"))?;
    let lines: Vec<_> = text.split("\r\n").collect();
    let Some(first) = lines.first() else {
        return Ok(());
    };
    let mut words = first.split_whitespace();
    let method = words.next().unwrap_or("");
    let uri = words.next().unwrap_or("");
    let path = uri.split('?').next().unwrap_or("");
    let head = method == "HEAD";
    if method != "GET" && !head {
        return response(
            stream,
            "405 Method Not Allowed",
            &[],
            "Allow: GET, HEAD\r\n",
            head,
        );
    }
    let header = |name: &str| {
        lines.iter().skip(1).find_map(|l| {
            let (key, value) = l.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    if path != "/server-info"
        && path != "/content-codes"
        && let Some(secret) = password
    {
        let valid = header("Authorization")
            .and_then(|s| s.strip_prefix("Basic "))
            .and_then(|s| STANDARD.decode(s).ok())
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.split_once(':').map(|(_, p)| p == secret))
            .unwrap_or(false);
        if !valid {
            return response(
                stream,
                "401 Unauthorized",
                &[],
                "WWW-Authenticate: Basic realm=\"Sustain300e\"\r\n",
                head,
            );
        }
    }
    if path == "/logout" {
        return response(stream, "204 No Content", &[], "", head);
    }
    if let Some(body) = metadata(path, c, password.is_some()) {
        return response(stream, "200 OK", &body, "", head);
    }
    let id = path
        .strip_prefix("/databases/1/items/")
        .and_then(|s| s.split('.').next())
        .and_then(|s| s.parse::<i64>().ok());
    let Some(track) = c.tracks.iter().find(|t| Some(t.id.get()) == id) else {
        return response(stream, "404 Not Found", &[], "", head);
    };
    let Ok(root) = c.root.canonicalize() else {
        return response(stream, "404 Not Found", &[], "", head);
    };
    let Ok(file_path) = root
        .join(track.location.relative_path.as_path())
        .canonicalize()
    else {
        return response(stream, "404 Not Found", &[], "", head);
    };
    if !file_path.starts_with(&root) {
        return response(stream, "403 Forbidden", &[], "", head);
    }
    let Ok(mut file) = File::open(file_path) else {
        return response(stream, "404 Not Found", &[], "", head);
    };
    let size = file.metadata()?.len();
    let range = header("Range");
    let (start, end) = match range {
        Some(value) => match byte_range(value, size) {
            Some(r) => r,
            None => {
                return response(
                    stream,
                    "416 Range Not Satisfiable",
                    &[],
                    &format!("Content-Range: bytes */{size}\r\n"),
                    head,
                );
            }
        },
        None => (0, size.saturating_sub(1)),
    };
    let length = if size == 0 { 0 } else { end - start + 1 };
    let status = if range.is_some() {
        "206 Partial Content"
    } else {
        "200 OK"
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {length}\r\n"
    )?;
    if range.is_some() {
        write!(stream, "Content-Range: bytes {start}-{end}/{size}\r\n")?;
    }
    stream.write_all(b"\r\n")?;
    if !head {
        file.seek(SeekFrom::Start(start))?;
        let mut remaining = length;
        let mut buf = vec![0; 65536];
        while remaining > 0 && !stop.load(Ordering::Relaxed) {
            let limit = remaining.min(buf.len() as u64) as usize;
            let n = file.read(&mut buf[..limit])?;
            if n == 0 {
                break;
            }
            stream.write_all(&buf[..n])?;
            remaining -= n as u64;
        }
    }
    Ok(())
}

impl crate::ApplicationRuntime {
    pub fn shutdown_sharing(&mut self) {
        self.sharing_server = None;
    }

    pub fn sharing_lists(&self) -> Vec<SharedList> {
        let mut lists: Vec<_> = self
            .playlists
            .iter()
            .map(|l| SharedList {
                id: l.id.get() * 2,
                name: l.name.clone(),
                tracks: l.entries.iter().map(|e| e.track_id.get()).collect(),
            })
            .collect();
        lists.extend(self.smart_playlists.iter().map(|l| {
            SharedList {
                id: l.id.get() * 2 + 1,
                name: l.name.clone(),
                tracks: self
                    .smart_playlist_matching_tracks(l.id)
                    .iter()
                    .map(|t| t.id.get())
                    .collect(),
            }
        }));
        lists
    }
    pub(crate) fn refresh_sharing_catalogue(&self) {
        let Some(server) = &self.sharing_server else {
            return;
        };
        let settings = &self.settings.sharing;
        let catalogue = shared_catalogue(
            settings,
            self.settings.library.path.clone().unwrap_or_default(),
            self.library_tracks.clone(),
            self.sharing_lists(),
        );
        if let Ok(mut c) = server.catalogue.write() {
            *c = Arc::new(catalogue);
        }
    }
    pub fn restart_sharing(&mut self) {
        let _trace = crate::startup_trace::task("DAAP: actualizar servicio");
        self.sharing_server = None;
        if !self.settings.sharing.enabled {
            return;
        }
        let result = self
            .settings
            .library
            .path
            .clone()
            .ok_or_else(|| "DAAP: library root".to_owned())
            .and_then(|root| {
                SharingServer::start(
                    &self.settings.sharing,
                    root,
                    self.library_tracks.clone(),
                    self.sharing_lists(),
                )
            });
        match result {
            Ok(server) => self.sharing_server = Some(server),
            Err(_) => {
                self.push_persistent_notification(crate::NotificationCategory::Command, crate::NotificationSeverity::Error,
                sustain_i18n::gettext("Library sharing could not start. Check port 3689, Avahi and the system keyring (secret-tool)."), false);
            }
        }
    }
}

fn content_codes() -> Vec<u8> {
    let definitions = [
        ("mstt", "dmap.status", 5),
        ("msrv", "dmap.serverinforesponse", 12),
        ("mpro", "dmap.protocolversion", 11),
        ("apro", "daap.protocolversion", 11),
        ("minm", "dmap.itemname", 9),
        ("msau", "dmap.authenticationmethod", 1),
        ("mslr", "dmap.loginrequired", 1),
        ("mstm", "dmap.timeoutinterval", 5),
        ("msdc", "dmap.databasescount", 5),
        ("msup", "dmap.supportsupdate", 1),
        ("msex", "dmap.supportsextensions", 1),
        ("msbr", "dmap.supportsbrowse", 1),
        ("msqy", "dmap.supportsquery", 1),
        ("msix", "dmap.supportsindex", 1),
        ("msrs", "dmap.supportsresolve", 1),
        ("mlog", "dmap.loginresponse", 12),
        ("mlid", "dmap.sessionid", 5),
        ("mupd", "dmap.updateresponse", 12),
        ("musr", "dmap.serverrevision", 5),
        ("avdb", "daap.serverdatabases", 12),
        ("muty", "dmap.updatetype", 1),
        ("mtco", "dmap.specifiedtotalcount", 5),
        ("mrco", "dmap.returnedcount", 5),
        ("mlcl", "dmap.listing", 12),
        ("mlit", "dmap.listingitem", 12),
        ("miid", "dmap.itemid", 5),
        ("mper", "dmap.persistentid", 7),
        ("mikd", "dmap.itemkind", 1),
        ("mimc", "dmap.itemcount", 5),
        ("mctc", "dmap.containercount", 5),
        ("adbs", "daap.databasesongs", 12),
        ("asar", "daap.songartist", 9),
        ("asal", "daap.songalbum", 9),
        ("asgn", "daap.songgenre", 9),
        ("astm", "daap.songtime", 5),
        ("asfm", "daap.songformat", 9),
        ("astn", "daap.songtracknumber", 3),
        ("asyr", "daap.songyear", 3),
        ("aply", "daap.databaseplaylists", 12),
        ("abpl", "daap.baseplaylist", 1),
        ("apso", "daap.playlistsongs", 12),
        ("mcti", "dmap.containeritemid", 5),
        ("mpco", "dmap.parentcontainerid", 5),
    ];
    let mut children = vec![num("mstt", 200)];
    children.extend(definitions.iter().map(|(tag, name, kind)| {
        container(
            "mdcl",
            vec![
                atom("mcnm", tag),
                atom("mcna", name),
                atom("mcty", (*kind as u16).to_be_bytes()),
            ],
        )
    }));
    container("mccr", children)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sustain_domain::{
        TrackAvailability, TrackId, TrackLocation, TrackMetadata, TrackRelativePath,
    };
    fn catalogue(root: PathBuf) -> Catalogue {
        Catalogue {
            name: "Prueba DAAP".into(),
            root,
            lists: vec![SharedList {
                id: 2,
                name: "Lista".into(),
                tracks: vec![7, 7],
            }],
            tracks: vec![Track {
                id: TrackId::new(7).expect("id"),
                location: TrackLocation {
                    relative_path: TrackRelativePath::new("audio.mp3").expect("ruta"),
                    availability: TrackAvailability::Available,
                },
                metadata: TrackMetadata {
                    title: Some("Canción de prueba".into()),
                    artist: Some("Artista".into()),
                    duration: Some(Duration::from_millis(1234)),
                    ..Default::default()
                },
                checked: true,
                rating: Default::default(),
                statistics: Default::default(),
                file_size_bytes: None,
                has_embedded_artwork: None,
                file_modified_at: None,
            }],
        }
    }
    #[test]
    fn publicador_termina_al_cerrarse_la_tuberia() {
        let mut child = tied_command("sh")
            .args(["-c", "echo $$; exec sleep 60"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("guardián");
        let mut line = String::new();
        io::BufRead::read_line(
            &mut io::BufReader::new(child.stdout.take().expect("salida")),
            &mut line,
        )
        .expect("pid");
        let process = PathBuf::from("/proc").join(line.trim());
        assert!(process.exists());
        // Equivale a que Sustain muera: el sistema cierra su extremo de la tubería.
        stop_tied(&mut child);
        assert!(!process.exists());
    }
    fn request(c: Catalogue, text: &str, secret: Option<&str>) -> Vec<u8> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("puerto");
        let mut stream =
            TcpStream::connect(listener.local_addr().expect("dirección")).expect("cliente");
        let secret = secret.map(str::to_owned);
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("conexión");
            serve(&mut stream, &c, secret.as_deref(), &AtomicBool::new(false)).expect("respuesta");
        });
        stream.write_all(text.as_bytes()).expect("petición");
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).expect("respuesta");
        worker.join().expect("trabajador");
        bytes
    }
    #[test]
    #[ignore = "Requiere python3-gi y gir1.2-dmap-4.0 en el chroot"]
    fn sharing_real_client() {
        let temp = tempfile::tempdir().expect("temporal");
        let c = catalogue(temp.path().into());
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("puerto");
        let port = listener.local_addr().expect("dirección").port();
        listener.set_nonblocking(true).expect("no bloqueante");
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker = thread::spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                if let Ok((mut stream, _)) = listener.accept() {
                    let _ = serve(&mut stream, &c, None, &worker_stop);
                } else {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        });
        let result = Command::new("/usr/bin/python3")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/daap_client.py"))
            .arg(port.to_string())
            .arg(temp.path())
            .status()
            .expect("cliente Python");
        stop.store(true, Ordering::Relaxed);
        worker.join().expect("servidor");
        assert!(result.success());
    }
    #[test]
    fn sharing_selected_lists_never_expose_other_tracks() {
        let c = catalogue(PathBuf::new());
        let mut settings = SharingSettings {
            selected_only: true,
            ..Default::default()
        };
        let empty = shared_catalogue(&settings, c.root.clone(), c.tracks.clone(), c.lists.clone());
        assert!(empty.tracks.is_empty());
        assert!(empty.lists.is_empty());
        let denied = request(empty, "GET /databases/1/items/7.mp3 HTTP/1.1\r\n\r\n", None);
        assert!(denied.starts_with(b"HTTP/1.1 404"));
        settings.playlists = vec![2];
        let selected = shared_catalogue(&settings, c.root, c.tracks, c.lists);
        assert_eq!(selected.tracks.len(), 1);
        assert_eq!(selected.lists[0].tracks, vec![7, 7]);
    }
    #[test]
    fn sharing_ranges() {
        assert_eq!(byte_range("bytes=2-4", 10), Some((2, 4)));
        assert_eq!(byte_range("bytes=8-", 10), Some((8, 9)));
        assert_eq!(byte_range("bytes=-3", 10), Some((7, 9)));
        for value in ["bytes=20-", "bytes=5-2", "bytes=-0", "bytes=1-2,4-5", "bad"] {
            assert_eq!(byte_range(value, 10), None);
        }
        assert_eq!(byte_range("bytes=0-", 0), None);
    }
    #[test]
    fn sharing_protocol_and_streaming() {
        let temp = tempfile::tempdir().expect("temporal");
        std::fs::write(temp.path().join("audio.mp3"), b"0123456789").expect("audio");
        let c = catalogue(temp.path().into());
        for (path, tag) in [
            ("/server-info", "msrv"),
            ("/content-codes", "mccr"),
            ("/login", "mlog"),
            ("/update", "mupd"),
            ("/databases", "avdb"),
            ("/databases/1/items", "adbs"),
            ("/databases/1/containers", "aply"),
            ("/databases/1/containers/4/items", "apso"),
        ] {
            let bytes = request(
                c.clone(),
                &format!("GET {path}?session-id=1 HTTP/1.1\r\n\r\n"),
                None,
            );
            assert!(bytes.starts_with(b"HTTP/1.1 200"), "{path}");
            assert!(bytes.windows(4).any(|b| b == tag.as_bytes()), "{path}");
        }
        let bytes = request(
            c.clone(),
            "GET /databases/1/items/7.mp3 HTTP/1.1\r\nRange: bytes=2-4\r\n\r\n",
            None,
        );
        assert!(bytes.starts_with(b"HTTP/1.1 206"));
        assert!(bytes.ends_with(b"234"));
        let bytes = request(
            c.clone(),
            "HEAD /databases/1/items/7.mp3 HTTP/1.1\r\nRange: bytes=-3\r\n\r\n",
            None,
        );
        assert!(bytes.ends_with(b"\r\n\r\n"));
        assert!(String::from_utf8_lossy(&bytes).contains("Content-Length: 3"));
        for (uri, status) in [
            ("/databases/1/items/8.mp3", "404"),
            ("/databases/1/items/../../audio.mp3", "404"),
        ] {
            let bytes = request(c.clone(), &format!("GET {uri} HTTP/1.1\r\n\r\n"), None);
            assert!(String::from_utf8_lossy(&bytes).starts_with(&format!("HTTP/1.1 {status}")));
        }
        let bytes = request(c.clone(), "GET /login HTTP/1.1\r\n\r\n", Some("prueba"));
        assert!(bytes.starts_with(b"HTTP/1.1 401"));
        let auth = STANDARD.encode("usuario:prueba");
        let bytes = request(
            c,
            &format!("GET /login HTTP/1.1\r\nAuthorization: Basic {auth}\r\n\r\n"),
            Some("prueba"),
        );
        assert!(bytes.starts_with(b"HTTP/1.1 200"));
    }

    // Sustain300e: genera un WAV PCM mono de 8 kHz sintético (sin datos reales ni sonido).
    fn synthetic_wav(frames: usize) -> Vec<u8> {
        let data_len = (frames * 2) as u32;
        let riff_len = 36 + data_len;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_len.to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&8000u32.to_le_bytes()); // sample rate
        out.extend_from_slice(&16000u32.to_le_bytes()); // byte rate
        out.extend_from_slice(&2u16.to_le_bytes()); // block align
        out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let sample = ((i % 32) as i16).wrapping_mul(64);
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    }

    fn spawn_test_server(
        c: Catalogue,
        secret: Option<String>,
    ) -> (u16, Arc<AtomicBool>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("puerto");
        let port = listener.local_addr().expect("dirección").port();
        listener.set_nonblocking(true).expect("no bloqueante");
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker = thread::spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                if let Ok((mut stream, _)) = listener.accept() {
                    let _ = serve(&mut stream, &c, secret.as_deref(), &worker_stop);
                } else {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        });
        (port, stop, worker)
    }

    #[test]
    fn sharing_daap_interoperability() {
        let temp = tempfile::tempdir().expect("temporal");
        for rel in ["alfa/uno.wav", "beta/dos.wav", "gamma/tres.wav"] {
            let path = temp.path().join(rel);
            std::fs::create_dir_all(path.parent().expect("carpeta")).expect("mkdir");
            std::fs::write(path, synthetic_wav(1600)).expect("wav");
        }
        let make_track = |id: i64,
                          rel: &str,
                          title: &str,
                          artist: &str,
                          album: &str,
                          genre: &str,
                          track_number: u32,
                          year: i32,
                          ms: u64| Track {
            id: TrackId::new(id).expect("id"),
            location: TrackLocation {
                relative_path: TrackRelativePath::new(rel).expect("ruta"),
                availability: TrackAvailability::Available,
            },
            metadata: TrackMetadata {
                title: Some(title.into()),
                artist: Some(artist.into()),
                album: Some(album.into()),
                genre: Some(genre.into()),
                track_number: Some(track_number),
                year: Some(year),
                duration: Some(Duration::from_millis(ms)),
                ..Default::default()
            },
            checked: true,
            rating: Default::default(),
            statistics: Default::default(),
            file_size_bytes: None,
            has_embedded_artwork: None,
            file_modified_at: None,
        };
        let tracks = vec![
            make_track(
                10,
                "alfa/uno.wav",
                "Primera Canción",
                "Banda Alfa",
                "Disco Uno",
                "Rock",
                1,
                2021,
                1500,
            ),
            make_track(
                20,
                "beta/dos.wav",
                "Segunda Canción",
                "Solista Beta",
                "Disco Dos",
                "Jazz",
                2,
                2023,
                2500,
            ),
            make_track(
                30,
                "gamma/tres.wav",
                "Pista Oculta",
                "Artista Gamma",
                "Disco Tres",
                "Electrónica",
                3,
                2024,
                1000,
            ),
        ];
        let lists = vec![
            SharedList {
                id: 2,
                name: "Favoritas".into(),
                tracks: vec![10, 20],
            },
            SharedList {
                id: 3,
                name: "Recientes".into(),
                tracks: vec![20],
            },
        ];

        let open_settings = SharingSettings {
            enabled: true,
            name: "Biblioteca Prueba".into(),
            selected_only: false,
            playlists: Vec::new(),
            password_required: false,
        };
        let open_cat = shared_catalogue(
            &open_settings,
            temp.path().to_path_buf(),
            tracks.clone(),
            lists.clone(),
        );
        let protected_settings = SharingSettings {
            enabled: true,
            name: "Biblioteca Filtrada".into(),
            selected_only: true,
            playlists: vec![2],
            password_required: true,
        };
        let protected_cat = shared_catalogue(
            &protected_settings,
            temp.path().to_path_buf(),
            tracks,
            lists,
        );

        let (open_port, open_stop, open_worker) = spawn_test_server(open_cat, None);
        let (prot_port, prot_stop, prot_worker) =
            spawn_test_server(protected_cat, Some("clave-prueba-daap".into()));

        let status = Command::new("/usr/bin/python3")
            .env("SUSTAIN_TEST_APP_NAME", sustain_domain::identity::APP_NAME)
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/daap_interop.py"
            ))
            .arg(open_port.to_string())
            .arg(prot_port.to_string())
            .arg(temp.path())
            .arg("clave-prueba-daap")
            .status()
            .expect("cliente Python DAAP");

        open_stop.store(true, Ordering::Relaxed);
        prot_stop.store(true, Ordering::Relaxed);
        open_worker.join().expect("servidor abierto");
        prot_worker.join().expect("servidor protegido");
        assert!(
            status.success(),
            "fallo en prueba de interoperabilidad DAAP"
        );
    }
}
