//! One DataCraft per data folder: starting it again shows the one that runs, and passes on what
//! it was started with (a project folder, a file, a table shortcut). Two would write over each
//! other's tabs.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;

/// What DataCraft was asked to do when it was started.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Show,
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
    First(Option<Instance>),
    /// The one that runs took the request.
    HandedOver,
}

/// Held while DataCraft runs; the system lets go of the lock even after a crash.
pub struct Instance {
    _lock: File,
    requests: mpsc::Receiver<Request>,
    /// Woken up when a request comes.
    window: Arc<OnceLock<egui::Context>>,
}

impl Instance {
    pub fn wake(&self, ctx: egui::Context) {
        let _ = self.window.set(ctx);
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.try_iter().collect()
    }
}

/// Becomes the running DataCraft of `dir`, or hands `request` to the one there is.
pub fn start(dir: &Path, request: &Request) -> Start {
    let _ = std::fs::create_dir_all(dir);
    let Ok(lock) = private(&dir.join("instance.lock")) else {
        return Start::First(None);
    };
    // The other may be starting, and not listening yet, or closing.
    for _ in 0..30 {
        match lock.try_lock() {
            Ok(()) => return Start::First(listen(dir, lock).ok()),
            Err(std::fs::TryLockError::Error(_)) => return Start::First(None),
            Err(std::fs::TryLockError::WouldBlock) => {}
        }
        if hand_over(dir, request).is_ok() {
            return Start::HandedOver;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // It does not answer: better a second one than none.
    Start::First(None)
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

fn listen(dir: &Path, lock: File) -> anyhow::Result<Instance> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = Address {
        port: listener.local_addr()?.port(),
        token: uuid::Uuid::new_v4().to_string(),
    };
    let mut file = private(&dir.join("instance.json"))?;
    file.set_len(0)?;
    file.write_all(serde_json::to_string(&address)?.as_bytes())?;
    let (tx, requests) = mpsc::channel();
    let window = Arc::new(OnceLock::<egui::Context>::new());
    let shown = window.clone();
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
                if let Some(ctx) = shown.get() {
                    ctx.request_repaint();
                }
                let _ = (&stream).write_all(b"ok\n");
            }
        })?;
    Ok(Instance {
        _lock: lock,
        requests,
        window,
    })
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

fn hand_over(dir: &Path, request: &Request) -> anyhow::Result<()> {
    let address = std::fs::read_to_string(dir.join("instance.json"))?;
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
}
