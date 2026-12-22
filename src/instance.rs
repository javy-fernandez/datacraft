//! The windows of DataCraft, each a process of its own.
//!
//! One of them answers for the data folder: starting DataCraft again shows it, and passes on
//! what it was started with (a project folder, a file, a table shortcut). When it closes, another
//! takes its place. The others are started by it, or by one another, with `--workspace <id>`.
//!
//! A workspace is open in a single window, which holds its lock: two would write over each
//! other's tabs. Asking for it anywhere else brings that window to the front.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak, mpsc};
use std::time::Duration;

/// What DataCraft was asked to do when it was started.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Show,
    /// A workspace open in the window asked.
    Workspace(u64),
    /// A folder, for its workspace, or a file.
    Path(PathBuf),
    /// The payload of a table shortcut.
    Table(String),
}

/// Where the running one listens, for programs of the same user: the file with the token is
/// only theirs to read.
#[derive(Serialize, Deserialize)]
struct Address {
    port: u16,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct Message {
    token: String,
    request: Request,
}

pub enum Start {
    /// This is the one that runs. `None` if others cannot be heard.
    /// Boxed: the other is empty.
    First(Option<Box<Instance>>),
    /// The one that runs took the request.
    HandedOver,
}

/// The shared files that others may have written.
pub const SETTINGS: u8 = 1;
pub const WORKSPACES: u8 = 2;
pub const CONNECTIONS: u8 = 4;

/// What the threads share with the window.
#[derive(Default)]
struct Shared {
    /// Woken up when there is something to see.
    window: OnceLock<egui::Context>,
    changed: AtomicU8,
    /// Held by the window that answers for the data folder.
    main: Mutex<Option<File>>,
}

impl Shared {
    fn wake(&self) {
        if let Some(ctx) = self.window.get() {
            ctx.request_repaint();
        }
    }
}

/// A window, for the others to find. The system lets go of its locks even after a crash.
pub struct Instance {
    dir: PathBuf,
    /// Its `Address`, as it is written.
    address: String,
    requests: mpsc::Receiver<Request>,
    shared: Arc<Shared>,
    /// The locks of the workspaces open here.
    workspaces: BTreeMap<u64, File>,
}

impl Instance {
    fn new(dir: &Path) -> anyhow::Result<Self> {
        let shared = Arc::default();
        let (address, requests) = listen(&shared)?;
        watch(dir, &shared)?;
        Ok(Self {
            dir: dir.to_owned(),
            address,
            requests,
            shared,
            workspaces: BTreeMap::new(),
        })
    }

    pub fn wake(&self, ctx: egui::Context) {
        let _ = self.shared.window.set(ctx);
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.try_iter().collect()
    }

    /// Which shared files were written since the last time, also from here.
    pub fn changed(&self) -> u8 {
        self.shared.changed.swap(0, Ordering::Relaxed)
    }

    fn file(&self, workspace: u64, extension: &str) -> PathBuf {
        let folder = self.dir.join("windows");
        folder.join(format!("{workspace}.{extension}"))
    }

    /// Takes a workspace for this window; `false` if another has it.
    pub fn claim(&mut self, workspace: u64) -> bool {
        if self.workspaces.contains_key(&workspace) {
            return true;
        }
        let _ = std::fs::create_dir_all(self.dir.join("windows"));
        let Ok(lock) = private(&self.file(workspace, "lock")) else {
            return true; // Nothing can be known of the others.
        };
        // `elsewhere` in another window holds it for a moment.
        for attempt in 0..4 {
            match lock.try_lock() {
                Err(std::fs::TryLockError::WouldBlock) if attempt == 3 => return false,
                Err(std::fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => break,
            }
        }
        if let Err(e) = write_private(&self.file(workspace, "json"), &self.address) {
            eprintln!("other windows will not find this one: {e}");
        }
        self.workspaces.insert(workspace, lock);
        true
    }

    pub fn release(&mut self, workspace: u64) {
        self.workspaces.remove(&workspace);
    }

    /// Whether another window has this workspace.
    pub fn elsewhere(&self, workspace: u64) -> bool {
        !self.workspaces.contains_key(&workspace)
            && private(&self.file(workspace, "lock"))
                .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
    }

    /// Forgets a deleted workspace, whose id is never used again.
    pub fn forget(&mut self, workspace: u64) {
        self.release(workspace);
        for extension in ["lock", "json"] {
            let _ = std::fs::remove_file(self.file(workspace, extension));
        }
    }

    /// Passes a request to the window that has a workspace.
    pub fn send(&self, workspace: u64, request: &Request) -> anyhow::Result<()> {
        let to = self.file(workspace, "json");
        let sent = hand_over(&to, request);
        // It may have just taken it, and not said yet where it listens.
        sent.or_else(|_| {
            std::thread::sleep(Duration::from_millis(100));
            hand_over(&to, request)
        })
    }
}

/// Opens a workspace in a window of its own, and a table in it.
pub fn open_window(workspace: u64, table: Option<String>) -> std::io::Result<()> {
    // The program inside an AppImage goes away with the window that started it.
    let program = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let program = program.map_or_else(std::env::current_exe, Ok)?;
    let mut command = std::process::Command::new(program);
    command.arg("--workspace").arg(workspace.to_string());
    if let Some(table) = table {
        command.arg("--open-table").arg(table);
    }
    let nowhere = std::process::Stdio::null;
    let mut window = command.stdin(nowhere()).stdout(nowhere()).spawn()?;
    // Unix keeps what is left of a process until somebody asks how it ended.
    std::thread::spawn(move || window.wait());
    Ok(())
}

/// Becomes the DataCraft that answers for `dir`, or hands `request` to the one that does.
pub fn start(dir: &Path, request: &Request) -> Start {
    let _ = std::fs::create_dir_all(dir);
    let Ok(lock) = private(&dir.join("instance.lock")) else {
        return Start::First(None);
    };
    // The other may be starting, and not listening yet, or closing.
    for _ in 0..30 {
        match lock.try_lock() {
            Ok(()) => {
                let instance = Instance::new(dir).ok();
                if let Some(instance) = &instance {
                    answer_for(dir, &instance.address, &instance.shared, lock);
                }
                return Start::First(instance.map(Box::new));
            }
            Err(std::fs::TryLockError::Error(_)) => return Start::First(None),
            Err(std::fs::TryLockError::WouldBlock) => {}
        }
        if hand_over(&dir.join("instance.json"), request).is_ok() {
            return Start::HandedOver;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // It does not answer: better a second one than none.
    Start::First(window(dir))
}

/// One more window. It answers for `dir` once those before it have closed.
pub fn window(dir: &Path) -> Option<Box<Instance>> {
    let instance = Instance::new(dir).ok()?;
    let lock = private(&dir.join("instance.lock")).ok()?;
    let (dir, address) = (dir.to_owned(), instance.address.clone());
    let shared = Arc::downgrade(&instance.shared);
    let waiting = std::thread::Builder::new().name("datacraft-next".into());
    let waiting = waiting.spawn(move || {
        if lock.lock().is_ok()
            && let Some(shared) = shared.upgrade()
        {
            answer_for(&dir, &address, &shared, lock);
        }
    });
    waiting.ok()?;
    Some(Box::new(instance))
}

fn answer_for(dir: &Path, address: &str, shared: &Shared, lock: File) {
    if let Err(e) = write_private(&dir.join("instance.json"), address) {
        eprintln!("other starts will not find this one: {e}");
    }
    if let Ok(mut main) = shared.main.lock() {
        *main = Some(lock);
    }
}

fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file = private(path)?;
    file.set_len(0)?;
    file.write_all(text.as_bytes())
}

/// Looks every second at the shared files.
fn watch(dir: &Path, shared: &Arc<Shared>) -> std::io::Result<()> {
    let files = [
        ("settings.json", SETTINGS),
        ("workspaces.json", WORKSPACES),
        ("connections.json", CONNECTIONS),
    ]
    .map(|(name, bit)| (dir.join(name), bit));
    let stamp = |file: &Path| {
        let about = std::fs::metadata(file).ok()?;
        Some((about.modified().ok(), about.len()))
    };
    let mut seen = files.each_ref().map(|(file, _)| stamp(file));
    let shared: Weak<Shared> = Arc::downgrade(shared);
    let thread = std::thread::Builder::new().name("datacraft-watch".into());
    thread.spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(shared) = shared.upgrade() else {
                return;
            };
            let mut changed = 0;
            for ((file, bit), seen) in files.iter().zip(&mut seen) {
                let now = stamp(file);
                if now != *seen {
                    *seen = now;
                    changed |= bit;
                }
            }
            if changed != 0 {
                shared.changed.fetch_or(changed, Ordering::Relaxed);
                shared.wake();
            }
        }
    })?;
    Ok(())
}

/// Opens a file only its owner can read, keeping what is in it.
fn private(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

/// Listens to other windows, at the address given back.
fn listen(shared: &Arc<Shared>) -> anyhow::Result<(String, mpsc::Receiver<Request>)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = Address {
        port: listener.local_addr()?.port(),
        token: uuid::Uuid::new_v4().to_string(),
    };
    let written = serde_json::to_string(&address)?;
    let (tx, requests) = mpsc::channel();
    let shared = Arc::downgrade(shared);
    std::thread::Builder::new()
        .name("datacraft-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let Ok(request) = receive(&stream, &address.token) else {
                    continue;
                };
                if tx.send(request).is_err() {
                    return;
                }
                if let Some(shared) = shared.upgrade() {
                    shared.wake();
                }
                let _ = (&stream).write_all(b"ok\n");
            }
        })?;
    Ok((written, requests))
}

fn receive(stream: &TcpStream, token: &str) -> anyhow::Result<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut line = String::new();
    BufReader::new(stream.take(64 * 1024)).read_line(&mut line)?;
    let message: Message = serde_json::from_str(&line)?;
    anyhow::ensure!(message.token == token, "wrong token");
    Ok(message.request)
}

/// Sends a request to the window whose address is in a file.
fn hand_over(to: &Path, request: &Request) -> anyhow::Result<()> {
    let address = std::fs::read_to_string(to)?;
    let address: Address = serde_json::from_str(&address)?;
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, address.port));
    let mut stream = TcpStream::connect_timeout(&to, Duration::from_millis(500))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    allow_focus();
    let message = Message {
        token: address.token,
        request: request.clone(),
    };
    stream.write_all(format!("{}\n", serde_json::to_string(&message)?).as_bytes())?;
    let mut answer = [0; 2];
    stream.read_exact(&mut answer)?;
    anyhow::ensure!(&answer == b"ok", "not DataCraft");
    Ok(())
}

/// Windows lets a program come to the front only if the one in front allows it.
fn allow_focus() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn AllowSetForegroundWindow(process: u32) -> i32;
        }
        const ANY: u32 = u32::MAX;
        // SAFETY: it takes a number and only changes who may take the focus.
        unsafe { AllowSetForegroundWindow(ANY) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_goes_to_the_one_that_runs() {
        let dir = std::env::temp_dir().join(format!("datacraft-instance-{}", uuid::Uuid::new_v4()));
        let Start::First(Some(first)) = start(&dir, &Request::Show) else {
            panic!("nothing else runs");
        };
        let request = Request::Path("/projects/my shop".into());
        assert!(matches!(start(&dir, &request), Start::HandedOver));
        assert_eq!(first.requests(), [request]);

        // Another program on this computer does not know the token.
        let json = std::fs::read_to_string(dir.join("instance.json")).unwrap();
        let mut address: Address = serde_json::from_str(&json).unwrap();
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, address.port)).unwrap();
        address.token = "guess".into();
        let message = Message {
            token: address.token,
            request: Request::Show,
        };
        let line = serde_json::to_string(&message).unwrap() + "\n";
        stream.write_all(line.as_bytes()).unwrap();
        assert!(stream.read_exact(&mut [0; 2]).is_err());
        assert!(first.requests().is_empty());

        drop(first);
        assert!(matches!(start(&dir, &Request::Show), Start::First(Some(_))));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_workspace_is_in_one_window() {
        let dir = std::env::temp_dir().join(format!("datacraft-windows-{}", uuid::Uuid::new_v4()));
        let Start::First(Some(mut first)) = start(&dir, &Request::Show) else {
            panic!("nothing else runs");
        };
        let mut second = window(&dir).unwrap();
        assert!(first.claim(1) && first.claim(1) && second.claim(2));
        assert!(!second.claim(1) && second.elsewhere(1) && !first.elsewhere(1));
        second.send(1, &Request::Workspace(1)).unwrap();
        assert_eq!(first.requests(), [Request::Workspace(1)]);
        first.release(1);
        assert!(!second.elsewhere(1) && second.claim(1));

        // What one writes, the other sees.
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!((first.changed(), first.changed()), (SETTINGS, 0));

        // The second one takes the place of the first.
        drop(first);
        for _ in 0..100 {
            if second.shared.main.lock().unwrap().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let request = Request::Path("/projects/shop".into());
        assert!(matches!(start(&dir, &request), Start::HandedOver));
        assert_eq!(second.requests(), [request]);
        drop(second);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
