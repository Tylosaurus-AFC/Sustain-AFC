// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Actualización automática en segundo plano del grafo y datos de Genius al agregar música.
//!
//! El script `genius_actualizar.sh` tarda ~10 min en la Lenovo 300e (Celeron N5100), donde la CPU y
//! la escritura en disco compiten con la reproducción y la sincronización con el iPod. Este módulo:
//! - agrupa ráfagas de altas (`debounce`) y garantiza que solo corra una actualización a la vez;
//! - difiere o pausa de forma cooperativa (`GENIUS_PAUSA_ARCHIVO`) si el iPod se está sincronizando,
//!   si hay otra tarea/análisis en curso o si la carga de CPU (`/proc/loadavg`) está alta;
//! - ejecuta el script con `nice -n 19`, `ionice -c 3` y un solo hilo (`OMP_NUM_THREADS=1`, etc.).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DEFAULT_DEBOUNCE_SECS: u64 = 45;
const DEFAULT_RETRY_SECS: u64 = 30;
const DEFAULT_MAX_LOAD_RATIO: f64 = 0.75;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeferReason {
    DeviceSync,
    BackgroundTask,
    AnalysisRunning,
    CpuBusy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BusyState {
    pub device_sync: bool,
    pub background_task: bool,
    pub analysis_running: bool,
    pub cpu_load_ratio: Option<f64>,
}

impl BusyState {
    /// Razón por la que conviene posponer el inicio de la actualización.
    pub fn defer_reason(&self, max_load_ratio: f64) -> Option<DeferReason> {
        if self.device_sync {
            Some(DeferReason::DeviceSync)
        } else if self.background_task {
            Some(DeferReason::BackgroundTask)
        } else if self.analysis_running {
            Some(DeferReason::AnalysisRunning)
        } else if self.cpu_load_ratio.is_some_and(|r| r >= max_load_ratio) {
            Some(DeferReason::CpuBusy)
        } else {
            None
        }
    }

    /// Razón por la que conviene pausar de forma cooperativa una ejecución ya iniciada.
    pub fn pause_reason(&self, max_load_ratio: f64) -> Option<DeferReason> {
        if self.device_sync {
            Some(DeferReason::DeviceSync)
        } else if self.cpu_load_ratio.is_some_and(|r| r >= max_load_ratio) {
            Some(DeferReason::CpuBusy)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
pub struct GeniusUpdateConfig {
    pub debounce: Duration,
    pub retry_delay: Duration,
    pub max_load_ratio: f64,
    pub script_path: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub pause_file: PathBuf,
    pub use_nice: bool,
    pub use_ionice: bool,
    pub extra_env: Vec<(String, String)>,
}

impl GeniusUpdateConfig {
    pub fn from_env() -> Self {
        let data_dir = default_data_dir();
        let pause_file = data_dir.join(".genius-actualizar-pausa");
        let debounce_secs = std::env::var("SUSTAIN300E_GENIUS_UPDATE_DEBOUNCE_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(DEFAULT_DEBOUNCE_SECS);
        let max_load_ratio = std::env::var("SUSTAIN300E_GENIUS_MAX_LOAD")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(DEFAULT_MAX_LOAD_RATIO);
        Self {
            debounce: Duration::from_secs(debounce_secs),
            retry_delay: Duration::from_secs(DEFAULT_RETRY_SECS),
            max_load_ratio,
            script_path: resolve_script_path(&data_dir),
            data_dir,
            pause_file,
            use_nice: Path::new("/usr/bin/nice").is_file(),
            use_ionice: Path::new("/usr/bin/ionice").is_file(),
            // Sustain300e: los ayudantes reciben la misma identidad y aislamiento que la app.
            extra_env: [
                (
                    "SUSTAIN_XDG_NAME",
                    Some(PathBuf::from(sustain_domain::identity::XDG_NAME)),
                ),
                (
                    "SUSTAIN_GENIUS_CONFIG_DIR",
                    sustain_domain::identity::config_dir(),
                ),
                (
                    "SUSTAIN_GENIUS_CACHE_DIR",
                    sustain_domain::identity::cache_dir(),
                ),
                (
                    "SUSTAIN_GENIUS_DATABASE",
                    sustain_library_store::default_database_path(),
                ),
            ]
            .into_iter()
            .filter_map(|(key, path)| {
                path.map(|path| (key.to_string(), path.to_string_lossy().into_owned()))
            })
            .collect(),
        }
    }

    /// Sustain300e: respetar --database y --local-scope al leer la biblioteca.
    pub fn with_database(mut self, path: &Path) -> Self {
        self.extra_env
            .retain(|(key, _)| key != "SUSTAIN_GENIUS_DATABASE");
        self.extra_env.push((
            "SUSTAIN_GENIUS_DATABASE".into(),
            path.to_string_lossy().into_owned(),
        ));
        self
    }
}

fn default_data_dir() -> PathBuf {
    sustain_domain::identity::auxiliary_data_dir()
}

fn resolve_script_path(data_dir: &Path) -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("SUSTAIN300E_GENIUS_ACTUALIZAR") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut candidates = vec![
        PathBuf::from(format!(
            "/usr/lib/{}/genius/genius_actualizar.sh",
            sustain_domain::identity::XDG_NAME
        )),
        PathBuf::from(format!(
            "/usr/lib/{}/genius-actualizar",
            sustain_domain::identity::XDG_NAME
        )),
    ];
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(format!(
            "../share/{}/genius_actualizar.sh",
            sustain_domain::identity::XDG_NAME
        )));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("tools/genius/genius_actualizar.sh"));
        candidates.push(cwd.join("herramientas-ipod/genius_actualizar.sh"));
    }
    candidates.push(data_dir.join("herramientas-ipod/genius_actualizar.sh"));
    candidates.into_iter().find(|path| path.is_file())
}

/// Parsea `/proc/loadavg` y devuelve el cociente `carga_1m / nucleos`.
pub fn parse_load_ratio(contents: &str, cores: usize) -> Option<f64> {
    let first = contents.split_whitespace().next()?;
    let load_1m: f64 = first.parse().ok()?;
    if !load_1m.is_finite() || load_1m < 0.0 {
        return None;
    }
    Some(load_1m / cores.max(1) as f64)
}

/// Lee la carga de CPU actual (`/proc/loadavg`) relativa al número de núcleos.
pub fn read_cpu_load_ratio() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/loadavg").ok()?;
    let cores = thread::available_parallelism().map_or(1, |n| n.get());
    parse_load_ratio(&text, cores)
}

/// Construye el comando con prioridad mínima (`nice -n 19`, `ionice -c 3`) y un solo hilo.
pub fn build_update_command(
    script: &Path,
    data_dir: &Path,
    pause_file: &Path,
    use_nice: bool,
    use_ionice: bool,
) -> Command {
    let mut cmd = if use_nice && use_ionice {
        let mut c = Command::new("/usr/bin/nice");
        c.args(["-n", "19", "/usr/bin/ionice", "-c", "3", "bash"]);
        c.arg(script);
        c
    } else if use_nice {
        let mut c = Command::new("/usr/bin/nice");
        c.args(["-n", "19", "bash"]);
        c.arg(script);
        c
    } else if use_ionice {
        let mut c = Command::new("/usr/bin/ionice");
        c.args(["-c", "3", "bash"]);
        c.arg(script);
        c
    } else {
        let mut c = Command::new("bash");
        c.arg(script);
        c
    };

    cmd.env("SUSTAIN300E_DIR", data_dir)
        .env("SUSTAIN_GENIUS_DATA_DIR", data_dir)
        .env("GENIUS_AUTO", "1")
        .env("GENIUS_PAUSA_ARCHIVO", pause_file)
        .env("OMP_NUM_THREADS", "1")
        .env("OPENBLAS_NUM_THREADS", "1")
        .env("MKL_NUM_THREADS", "1")
        .env("NUMEXPR_NUM_THREADS", "1")
        .env("VECLIB_MAXIMUM_THREADS", "1")
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    cmd
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GeniusUpdateEvent {
    Started,
    Paused(DeferReason),
    Resumed,
    Finished { ok: bool, message: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GeniusUpdateStatus {
    Idle,
    Pending,
    Deferred(DeferReason),
    Running { paused: Option<DeferReason> },
}

struct RunningJob {
    rx: mpsc::Receiver<Result<String, String>>,
    handle: Option<JoinHandle<()>>,
    paused: Option<DeferReason>,
}

/// Planificador en segundo plano de la actualización de Genius.
pub struct GeniusUpdateScheduler {
    config: GeniusUpdateConfig,
    pending_since: Option<Instant>,
    next_attempt: Option<Instant>,
    rerun_requested: bool,
    running: Option<RunningJob>,
    last_deferred: Option<DeferReason>,
    missing_script_logged: bool,
}

impl GeniusUpdateScheduler {
    pub fn new(config: GeniusUpdateConfig) -> Self {
        Self {
            config,
            pending_since: None,
            next_attempt: None,
            rerun_requested: false,
            running: None,
            last_deferred: None,
            missing_script_logged: false,
        }
    }

    pub fn status(&self) -> GeniusUpdateStatus {
        if let Some(job) = &self.running {
            GeniusUpdateStatus::Running { paused: job.paused }
        } else if let Some(reason) = self.last_deferred {
            GeniusUpdateStatus::Deferred(reason)
        } else if self.pending_since.is_some() {
            GeniusUpdateStatus::Pending
        } else {
            GeniusUpdateStatus::Idle
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Programa una actualización (agrupa ráfagas o encola un reintento si ya hay una en marcha).
    pub fn schedule(&mut self, now: Instant) {
        if self.running.is_some() {
            self.rerun_requested = true;
            return;
        }
        self.pending_since = Some(now);
        self.next_attempt = None;
        self.last_deferred = None;
    }

    pub fn cleanup_pause_file(&self) {
        let _ = std::fs::remove_file(&self.config.pause_file);
    }

    fn set_pause_file(&self, pause: bool) {
        if pause {
            if let Some(parent) = self.config.pause_file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&self.config.pause_file, b"paused\n");
        } else {
            self.cleanup_pause_file();
        }
    }

    /// Avanza la máquina de estados: recoge finalización, controla pausa cooperativa o inicia un nuevo proceso.
    pub fn tick(&mut self, now: Instant, busy: BusyState) -> Vec<GeniusUpdateEvent> {
        let mut events = Vec::new();
        if let Some(job) = &mut self.running {
            match job.rx.try_recv() {
                Ok(outcome) => {
                    if let Some(handle) = job.handle.take() {
                        let _ = handle.join();
                    }
                    self.running = None;
                    self.cleanup_pause_file();
                    let (ok, message) = match outcome {
                        Ok(msg) => (true, msg),
                        Err(msg) => (false, msg),
                    };
                    eprintln!("Sustain300e: Genius: {message}");
                    if self.rerun_requested {
                        self.rerun_requested = false;
                        self.pending_since = Some(now);
                        self.next_attempt = None;
                    }
                    events.push(GeniusUpdateEvent::Finished { ok, message });
                }
                Err(TryRecvError::Disconnected) => {
                    if let Some(handle) = job.handle.take() {
                        let _ = handle.join();
                    }
                    self.running = None;
                    self.cleanup_pause_file();
                    if self.rerun_requested {
                        self.rerun_requested = false;
                        self.pending_since = Some(now);
                    }
                    events.push(GeniusUpdateEvent::Finished {
                        ok: false,
                        message: "trabajador de Genius desconectado".to_string(),
                    });
                }
                Err(TryRecvError::Empty) => {
                    let want_pause = busy.pause_reason(self.config.max_load_ratio);
                    if want_pause != job.paused {
                        job.paused = want_pause;
                        match want_pause {
                            Some(reason) => {
                                self.set_pause_file(true);
                                eprintln!(
                                    "Sustain300e: Genius: actualización en pausa ({reason:?})"
                                );
                                events.push(GeniusUpdateEvent::Paused(reason));
                            }
                            None => {
                                self.set_pause_file(false);
                                eprintln!("Sustain300e: Genius: actualización reanudada");
                                events.push(GeniusUpdateEvent::Resumed);
                            }
                        }
                    }
                }
            }
            return events;
        }

        let Some(since) = self.pending_since else {
            return events;
        };
        if now.saturating_duration_since(since) < self.config.debounce {
            return events;
        }
        if self.next_attempt.is_some_and(|t| now < t) {
            return events;
        }

        let Some(script) = self.config.script_path.clone() else {
            self.pending_since = None;
            self.next_attempt = None;
            self.last_deferred = None;
            if !self.missing_script_logged {
                self.missing_script_logged = true;
                eprintln!(
                    "Sustain300e: Genius: no se encontró genius_actualizar.sh; se omite actualización automática"
                );
            }
            return events;
        };

        if let Some(reason) = busy.defer_reason(self.config.max_load_ratio) {
            self.next_attempt = Some(now + self.config.retry_delay);
            if self.last_deferred != Some(reason) {
                self.last_deferred = Some(reason);
                eprintln!("Sustain300e: Genius: actualización diferida ({reason:?})");
            }
            return events;
        }

        self.pending_since = None;
        self.next_attempt = None;
        self.last_deferred = None;
        self.cleanup_pause_file();

        let data_dir = self.config.data_dir.clone();
        let pause_file = self.config.pause_file.clone();
        let use_nice = self.config.use_nice;
        let use_ionice = self.config.use_ionice;
        let extra_env = self.config.extra_env.clone();
        let (tx, rx) = mpsc::channel();
        eprintln!(
            "Sustain300e: Genius: iniciando actualización en segundo plano ({})",
            script.display()
        );
        let handle = thread::spawn(move || {
            let mut cmd =
                build_update_command(&script, &data_dir, &pause_file, use_nice, use_ionice);
            for (k, v) in extra_env {
                cmd.env(k, v);
            }
            let outcome = match cmd.output() {
                Ok(out) if out.status.success() => {
                    Ok("actualización de Genius terminada".to_string())
                }
                Ok(out) => {
                    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    let detail = if err.is_empty() {
                        format!("código {}", out.status)
                    } else {
                        err
                    };
                    Err(format!("actualización de Genius fallida: {detail}"))
                }
                Err(error) => Err(format!(
                    "no se pudo ejecutar actualización de Genius: {error}"
                )),
            };
            let _ = tx.send(outcome);
        });
        self.running = Some(RunningJob {
            rx,
            handle: Some(handle),
            paused: None,
        });
        events.push(GeniusUpdateEvent::Started);
        events
    }
}

impl Drop for GeniusUpdateScheduler {
    fn drop(&mut self) {
        self.cleanup_pause_file();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn test_config(tmp: &Path, script: Option<PathBuf>) -> GeniusUpdateConfig {
        GeniusUpdateConfig {
            debounce: Duration::from_secs(10),
            retry_delay: Duration::from_secs(5),
            max_load_ratio: 0.75,
            script_path: script,
            data_dir: tmp.to_path_buf(),
            pause_file: tmp.join(".pausa"),
            use_nice: false,
            use_ionice: false,
            extra_env: Vec::new(),
        }
    }

    #[test]
    fn parsea_loadavg_y_evalua_ocupado() {
        assert!((parse_load_ratio("1.50 1.20 0.90 2/300 1234", 4).unwrap() - 0.375).abs() < 1e-6);
        assert!(parse_load_ratio("", 4).is_none());

        let free = BusyState::default();
        assert_eq!(free.defer_reason(0.75), None);

        let sync = BusyState {
            device_sync: true,
            ..BusyState::default()
        };
        assert_eq!(sync.defer_reason(0.75), Some(DeferReason::DeviceSync));
        assert_eq!(sync.pause_reason(0.75), Some(DeferReason::DeviceSync));

        let cpu = BusyState {
            cpu_load_ratio: Some(0.90),
            ..BusyState::default()
        };
        assert_eq!(cpu.defer_reason(0.75), Some(DeferReason::CpuBusy));
        assert_eq!(cpu.pause_reason(0.75), Some(DeferReason::CpuBusy));

        let analysis = BusyState {
            analysis_running: true,
            ..BusyState::default()
        };
        assert_eq!(
            analysis.defer_reason(0.75),
            Some(DeferReason::AnalysisRunning)
        );
    }

    #[test]
    fn debounce_y_diferimiento_agrupan_rafagas() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("ok.sh");
        std::fs::write(&script, "#!/usr/bin/env bash\nexit 0\n").unwrap();
        let mut sched = GeniusUpdateScheduler::new(test_config(dir.path(), Some(script)));
        let t0 = Instant::now();

        sched.schedule(t0);
        assert_eq!(sched.status(), GeniusUpdateStatus::Pending);
        assert!(
            sched
                .tick(t0 + Duration::from_secs(5), BusyState::default())
                .is_empty()
        );

        // Otra canción llega antes de vencer debounce -> reinicia ventana.
        sched.schedule(t0 + Duration::from_secs(6));
        assert!(
            sched
                .tick(t0 + Duration::from_secs(12), BusyState::default())
                .is_empty()
        );

        // A los 16s ya venció el debounce, pero si hay sync se difiere.
        let sync = BusyState {
            device_sync: true,
            ..BusyState::default()
        };
        assert!(sched.tick(t0 + Duration::from_secs(16), sync).is_empty());
        assert_eq!(
            sched.status(),
            GeniusUpdateStatus::Deferred(DeferReason::DeviceSync)
        );
    }

    #[test]
    fn construye_comando_con_prioridad_minima_y_un_hilo() {
        let cmd = build_update_command(
            Path::new("/tmp/genius.sh"),
            Path::new("/tmp/datos"),
            Path::new("/tmp/datos/.pausa"),
            true,
            true,
        );
        assert_eq!(cmd.get_program(), "/usr/bin/nice");
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            vec![
                "-n",
                "19",
                "/usr/bin/ionice",
                "-c",
                "3",
                "bash",
                "/tmp/genius.sh"
            ]
        );
        let envs: Vec<_> = cmd
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert!(envs.contains(&("OMP_NUM_THREADS".into(), "1".into())));
        assert!(envs.contains(&("GENIUS_AUTO".into(), "1".into())));
        assert!(envs.contains(&("SUSTAIN_GENIUS_DATA_DIR".into(), "/tmp/datos".into())));
        assert!(envs.contains(&("GENIUS_PAUSA_ARCHIVO".into(), "/tmp/datos/.pausa".into())));
    }

    #[test]
    fn la_biblioteca_abierta_reemplaza_la_ruta_por_omision() {
        let mut config = test_config(Path::new("/tmp/auxiliary"), None);
        config
            .extra_env
            .push(("SUSTAIN_GENIUS_DATABASE".into(), "/tmp/otra.sqlite".into()));
        let config = config.with_database(Path::new("/tmp/scope/sustain.sqlite"));
        let databases: Vec<_> = config
            .extra_env
            .iter()
            .filter(|(key, _)| key == "SUSTAIN_GENIUS_DATABASE")
            .collect();
        assert_eq!(databases.len(), 1);
        assert_eq!(databases[0].1, "/tmp/scope/sustain.sqlite");
    }

    #[test]
    fn ejecucion_sintetica_pausa_cooperativa_y_escritura_atomica() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("sintetico.sh");
        let out_file = dir.path().join("resultado.json");
        std::fs::write(
            &script,
            "#!/usr/bin/env bash\nset -euo pipefail\nwhile [ -e \"$GENIUS_PAUSA_ARCHIVO\" ]; do sleep 0.02; done\nprintf '{\"ok\":true}' > \"$SUSTAIN300E_DIR/resultado.json.tmp\"\nmv \"$SUSTAIN300E_DIR/resultado.json.tmp\" \"$SUSTAIN300E_DIR/resultado.json\"\n",
        )
        .unwrap();

        let mut cfg = test_config(dir.path(), Some(script));
        cfg.debounce = Duration::from_millis(10);
        cfg.retry_delay = Duration::from_millis(10);
        let mut sched = GeniusUpdateScheduler::new(cfg);

        let t0 = Instant::now();
        sched.schedule(t0);
        let ev1 = sched.tick(t0 + Duration::from_millis(20), BusyState::default());
        assert_eq!(ev1, vec![GeniusUpdateEvent::Started]);
        assert!(sched.is_running());

        // Durante la ejecución, simular CPU ocupada -> crea pause_file; luego liberar.
        let ev_pause = sched.tick(
            t0 + Duration::from_millis(25),
            BusyState {
                cpu_load_ratio: Some(0.95),
                ..BusyState::default()
            },
        );
        assert_eq!(
            ev_pause,
            vec![GeniusUpdateEvent::Paused(DeferReason::CpuBusy)]
        );
        assert!(dir.path().join(".pausa").exists());

        let ev_resume = sched.tick(t0 + Duration::from_millis(35), BusyState::default());
        assert_eq!(ev_resume, vec![GeniusUpdateEvent::Resumed]);
        assert!(!dir.path().join(".pausa").exists());

        // Si llega otra petición mientras corre, queda encolada una sola vez.
        sched.schedule(t0 + Duration::from_millis(40));

        let mut finished = None;
        for _ in 0..100 {
            let evs = sched.tick(Instant::now(), BusyState::default());
            if let Some(ev) = evs
                .into_iter()
                .find(|e| matches!(e, GeniusUpdateEvent::Finished { .. }))
            {
                finished = Some(ev);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(matches!(
            finished,
            Some(GeniusUpdateEvent::Finished { ok: true, .. })
        ));
        assert_eq!(std::fs::read_to_string(&out_file).unwrap(), "{\"ok\":true}");
        assert_eq!(sched.status(), GeniusUpdateStatus::Pending);
    }
}
