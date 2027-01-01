//! Talks to glossa-bridge, the Go helper that runs the commands not yet written in Rust.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

type Waiting = Arc<Mutex<HashMap<u64, mpsc::Sender<Result<String, String>>>>>;

pub struct Bridge {
    stdin: Mutex<ChildStdin>,
    waiting: Waiting,
    next: AtomicU64,
}

impl Bridge {
    pub fn start(emit: impl Fn(&str, &serde_json::Value) + Send + 'static) -> std::io::Result<Bridge> {
        let name = if cfg!(windows) { "glossa-bridge.exe" } else { "glossa-bridge" };
        let path = std::env::current_exe()?.with_file_name(name);
        let mut cmd = Command::new(path);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // no console window
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = BufReader::new(child.stdout.take().expect("piped"));
        let waiting: Waiting = Default::default();
        let w = waiting.clone();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                if let Some(event) = v["event"].as_str() {
                    emit(event, &v["data"]);
                } else if let Some(tx) = v["n"].as_u64().and_then(|n| w.lock().unwrap().remove(&n)) {
                    let text = v["text"].as_str().unwrap_or_default().to_owned();
                    let _ = tx.send(if v["ok"] == true { Ok(text) } else { Err(text) });
                }
            }
            w.lock().unwrap().clear(); // the helper ended: fail whatever is waiting
        });
        Ok(Bridge { stdin: Mutex::new(stdin), waiting, next: AtomicU64::new(1) })
    }

    pub fn run(&self, id: &str, params: &str) -> Result<String, String> {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.waiting.lock().unwrap().insert(n, tx);
        let line = serde_json::json!({ "n": n, "id": id, "params": params }).to_string();
        writeln!(self.stdin.lock().unwrap(), "{line}").map_err(|e| e.to_string())?;
        rx.recv().map_err(|_| "the Go helper stopped".to_owned())?
    }
}
