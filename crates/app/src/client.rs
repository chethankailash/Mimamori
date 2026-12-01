//! Connection to the collector process (`docs/architecture.md`, SRS AC-01..AC-05, NFR-011).
//!
//! A reader thread decodes frames from the collector's stdout and forwards them to the GTK main
//! loop over a channel. The main loop dispatches samples and request callbacks. If the
//! collector exits or stops producing samples, it is restarted with exponential backoff.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::glib;
use mimamori_core::process::ProcessKey;
use mimamori_core::protocol::{
    AutostartEntry, Event, PROTOCOL_VERSION, ProcessDetails, Request, Sample, SignalKind,
    SignalOutcome, is_compatible, read_frame, write_frame,
};

/// What the client reports to the UI.
#[derive(Debug, Clone)]
pub enum ClientEvent {
    Connected,
    Sample(Rc<Sample>),
    Autostart(Vec<AutostartEntry>),
    Error(String),
    /// The collector stopped. `retrying` is false after too many failures or on a version
    /// mismatch.
    Disconnected {
        message: String,
        retrying: bool,
    },
}

type SignalCallback = Box<dyn FnOnce(Vec<(ProcessKey, SignalOutcome)>)>;
type EventHandler = Rc<dyn Fn(ClientEvent)>;
type DetailsCallback = Box<dyn FnOnce(Option<Box<ProcessDetails>>)>;

enum Pending {
    Signal(SignalCallback),
    Details(DetailsCallback),
}

const MAX_FAILURES: u32 = 6;

#[derive(Default)]
struct Inner {
    child: RefCell<Option<Child>>,
    stdin: RefCell<Option<ChildStdin>>,
    generation: Cell<u64>,
    next_id: Cell<u64>,
    pending: RefCell<HashMap<u64, Pending>>,
    on_event: RefCell<Option<EventHandler>>,
    interval_ms: Cell<u32>,
    paused: Cell<bool>,
    last_event: Cell<Option<Instant>>,
    failures: Cell<u32>,
    fatal: Cell<bool>,
}

#[derive(Clone)]
pub struct Client(Rc<Inner>);

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

pub fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// Finds a sibling binary: next to our executable (cargo builds) or in
/// `<prefix>/libexec/mimamori/` (packages).
pub fn locate_binary(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [dir.join(name), dir.join("../libexec/mimamori").join(name)]
        .into_iter()
        .find(|p| p.is_file())
}

/// Inside Flatpak the collector must run on the host, which cannot see `/app`. Copy it to the
/// app's data directory, whose path is the same on the host (`~/.var/app/<id>/data`).
fn host_visible_collector(src: &Path) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let dst = glib::user_data_dir().join(format!("collector-{}", env!("CARGO_PKG_VERSION")));
    let fresh = std::fs::metadata(&dst)
        .ok()
        .zip(std::fs::metadata(src).ok())
        .is_some_and(|(d, s)| d.len() == s.len());
    if !fresh {
        std::fs::create_dir_all(dst.parent().unwrap_or(Path::new("/")))?;
        let tmp = dst.with_extension("tmp");
        std::fs::copy(src, &tmp)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&tmp, &dst)?;
    }
    Ok(dst)
}

fn collector_command() -> Result<Command, String> {
    let path = std::env::var_os("MIMAMORI_COLLECTOR")
        .map(PathBuf::from)
        .or_else(|| locate_binary("mimamori-collector"))
        .ok_or_else(|| "mimamori-collector was not found".to_owned())?;
    if in_flatpak() {
        let host_path = host_visible_collector(&path).map_err(|e| e.to_string())?;
        let mut cmd = Command::new("flatpak-spawn");
        cmd.arg("--host").arg("--watch-bus");
        if let Ok(d) = std::env::var("XDG_CURRENT_DESKTOP") {
            cmd.arg(format!("--env=XDG_CURRENT_DESKTOP={d}"));
        }
        cmd.arg(host_path).arg("--stdio");
        Ok(cmd)
    } else {
        let mut cmd = Command::new(path);
        cmd.arg("--stdio");
        Ok(cmd)
    }
}

enum SpawnError {
    NotFound(String),
    Io(std::io::Error),
}

fn spawn_collector() -> Result<Child, SpawnError> {
    collector_command()
        .map_err(SpawnError::NotFound)?
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(SpawnError::Io)
}

thread_local! {
    static PRESPAWNED: RefCell<Option<Child>> = const { RefCell::new(None) };
}

/// Starts the collector as early as possible (first thing in `main`), so its first sample is
/// taken while GTK initializes. The first `Client::start` adopts it. If anything fails here,
/// `start` simply spawns it normally and reports errors then.
pub fn prespawn() {
    if let Ok(child) = spawn_collector() {
        PRESPAWNED.with(|p| *p.borrow_mut() = Some(child));
    }
}

impl Client {
    pub fn new(on_event: impl Fn(ClientEvent) + 'static) -> Self {
        let inner = Inner::default();
        inner.interval_ms.set(1000);
        inner.on_event.replace(Some(Rc::new(on_event)));
        let client = Self(Rc::new(inner));
        client.start_watchdog();
        client
    }

    fn emit(&self, ev: ClientEvent) {
        let cb = self.0.on_event.borrow().clone();
        if let Some(cb) = cb {
            cb(ev);
        }
    }

    fn send(&self, req: &Request) {
        let mut stdin = self.0.stdin.borrow_mut();
        if let Some(w) = stdin.as_mut() {
            // A write error means the collector died; the reader notices and restarts it.
            if write_frame(w, req).and_then(|()| w.flush()).is_err() {
                *stdin = None;
            }
        }
    }

    pub fn start(&self) {
        self.stop_child();
        self.0.fatal.set(false);
        let generation = self.0.generation.get() + 1;
        self.0.generation.set(generation);

        let child = match PRESPAWNED.with(|p| p.borrow_mut().take()) {
            Some(child) => Ok(child),
            None => match spawn_collector() {
                Ok(c) => Ok(c),
                Err(SpawnError::NotFound(message)) => {
                    self.0.fatal.set(true);
                    self.emit(ClientEvent::Disconnected {
                        message,
                        retrying: false,
                    });
                    return;
                }
                Err(SpawnError::Io(e)) => Err(e),
            },
        };
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                self.on_disconnect(generation, format!("could not start the collector: {e}"));
                return;
            }
        };
        let stdout = child.stdout.take().expect("piped stdout");
        self.0.stdin.replace(child.stdin.take());
        self.0.child.replace(Some(child));
        self.0.last_event.set(Some(Instant::now()));

        let (tx, rx) = async_channel::bounded::<Event>(8);
        std::thread::Builder::new()
            .name("collector-reader".into())
            .spawn(move || {
                let mut r = BufReader::new(stdout);
                let mut buf = Vec::new();
                while let Ok(Some(ev)) = read_frame::<_, Event>(&mut r, &mut buf) {
                    if tx.send_blocking(ev).is_err() {
                        return;
                    }
                }
            })
            .expect("spawn reader thread");

        self.send(&Request::Hello {
            version: PROTOCOL_VERSION,
        });
        self.send(&Request::SetInterval {
            ms: self.0.interval_ms.get(),
        });
        if self.0.paused.get() {
            self.send(&Request::Pause);
        }

        let weak: Weak<Inner> = Rc::downgrade(&self.0);
        glib::spawn_future_local(async move {
            while let Ok(ev) = rx.recv().await {
                let Some(inner) = weak.upgrade() else { return };
                if inner.generation.get() != generation {
                    return;
                }
                Client(inner).dispatch(ev);
            }
            if let Some(inner) = weak.upgrade() {
                Client(inner)
                    .on_disconnect(generation, "the collector stopped unexpectedly".into());
            }
        });
    }

    fn dispatch(&self, ev: Event) {
        self.0.last_event.set(Some(Instant::now()));
        match ev {
            Event::Hello { version, .. } => {
                if is_compatible(version) {
                    self.emit(ClientEvent::Connected);
                } else {
                    self.0.fatal.set(true);
                    self.stop_child();
                    self.emit(ClientEvent::Disconnected {
                        message: format!(
                            "incompatible collector (protocol {version}, expected {PROTOCOL_VERSION})"
                        ),
                        retrying: false,
                    });
                }
            }
            Event::Sample(s) => {
                self.0.failures.set(0);
                self.emit(ClientEvent::Sample(Rc::from(s)));
            }
            Event::SignalResult { id, results } => {
                if let Some(Pending::Signal(cb)) = self.0.pending.borrow_mut().remove(&id) {
                    cb(results);
                }
            }
            Event::Details { id, details } => {
                if let Some(Pending::Details(cb)) = self.0.pending.borrow_mut().remove(&id) {
                    cb(details);
                }
            }
            Event::Autostart(list) => self.emit(ClientEvent::Autostart(list)),
            Event::Error { message } => self.emit(ClientEvent::Error(message)),
        }
    }

    fn stop_child(&self) {
        self.0.stdin.replace(None);
        if let Some(mut child) = self.0.child.take() {
            let _ = child.kill();
            // Reap without blocking the UI.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        self.0.pending.borrow_mut().clear();
    }

    fn on_disconnect(&self, generation: u64, message: String) {
        if self.0.generation.get() != generation || self.0.fatal.get() {
            return;
        }
        self.stop_child();
        let failures = self.0.failures.get() + 1;
        self.0.failures.set(failures);
        let retrying = failures < MAX_FAILURES;
        self.emit(ClientEvent::Disconnected { message, retrying });
        if retrying {
            let delay = Duration::from_secs(1 << (failures - 1).min(4));
            let weak = Rc::downgrade(&self.0);
            glib::timeout_add_local_once(delay, move || {
                if let Some(inner) = weak.upgrade()
                    && inner.generation.get() == generation
                {
                    Client(inner).start();
                }
            });
        } else {
            self.0.fatal.set(true);
        }
    }

    /// Restarts after the UI gave up (the user pressed "Retry").
    pub fn retry(&self) {
        self.0.failures.set(0);
        self.start();
    }

    /// Restarts a collector that stopped producing samples (SRS NFR-011).
    fn start_watchdog(&self) {
        let weak = Rc::downgrade(&self.0);
        glib::timeout_add_seconds_local(1, move || {
            let Some(inner) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let limit = Duration::from_millis(u64::from(inner.interval_ms.get()) * 3 + 3000);
            let hung = !inner.paused.get()
                && inner.child.borrow().is_some()
                && inner.last_event.get().is_some_and(|t| t.elapsed() > limit);
            if hung {
                let generation = inner.generation.get();
                Client(inner).on_disconnect(generation, "the collector stopped responding".into());
            }
            glib::ControlFlow::Continue
        });
    }

    pub fn set_interval(&self, ms: u32) {
        self.0.interval_ms.set(ms);
        self.send(&Request::SetInterval { ms });
    }

    pub fn set_paused(&self, paused: bool) {
        if self.0.paused.replace(paused) != paused {
            self.0.last_event.set(Some(Instant::now()));
            self.send(if paused {
                &Request::Pause
            } else {
                &Request::Resume
            });
        }
    }

    fn next_id(&self) -> u64 {
        let id = self.0.next_id.get() + 1;
        self.0.next_id.set(id);
        id
    }

    pub fn signal(
        &self,
        targets: Vec<ProcessKey>,
        signal: SignalKind,
        cb: impl FnOnce(Vec<(ProcessKey, SignalOutcome)>) + 'static,
    ) {
        let id = self.next_id();
        self.0
            .pending
            .borrow_mut()
            .insert(id, Pending::Signal(Box::new(cb)));
        self.send(&Request::Signal {
            id,
            targets,
            signal,
        });
    }

    pub fn details(&self, key: ProcessKey, cb: impl FnOnce(Option<Box<ProcessDetails>>) + 'static) {
        let id = self.next_id();
        self.0
            .pending
            .borrow_mut()
            .insert(id, Pending::Details(Box::new(cb)));
        self.send(&Request::Details { id, key });
    }

    pub fn list_autostart(&self) {
        self.send(&Request::ListAutostart);
    }

    pub fn set_autostart(&self, file_name: String, enabled: bool) {
        self.send(&Request::SetAutostart { file_name, enabled });
    }
}
