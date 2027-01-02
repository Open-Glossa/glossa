//! A piece of work that asks its caller for what only the caller can do. It is written as ordinary
//! async code and stepped by hand: no threads and no function pointers, so the desktop and the web
//! version drive it the same way (internal/coretask).
//!
//! It is how the core downloads. A web page cannot make the core wait for a request, so on the web
//! the caller makes it and the work goes on when the answer is there; elsewhere the core makes the
//! request itself (net.rs) and the caller never sees it. Either way the work just says
//! `host.fetch(url, headers).await`. To add a piece of work, give it a name in ffi.rs.

mod ffi;

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// What the work needs next. The numbers are what task.go reads.
pub enum Ask {
    List(String),
    Read(String),
    Create(String, Vec<u8>),
    Remove(String),
    /// That many more plain bytes were handled, for the progress the interface shows.
    Advance(u64),
    /// One GET, keeping at most the given size and a byte more. Only the web version's caller is
    /// asked this.
    Fetch(String, Vec<(String, String)>, Option<u64>),
    /// Rename a file over another.
    Replace(String, String),
    /// Remove a directory and what is in it.
    RemoveAll(String),
}

/// How an ask went.
#[derive(Default)]
pub struct Reply {
    pub status: u8,
    pub body: Vec<u8>,
}

pub const OK: u8 = 0;
pub const NOT_EXIST: u8 = 1;
pub const EXISTS: u8 = 2;

/// The reply to one GET, whatever its status.
pub struct Fetched {
    pub status: u16,
    /// The size the server gave, if it gave one.
    pub content_length: Option<u64>,
    pub body: Vec<u8>,
}

impl Fetched {
    /// As the web version's caller sends it: the status in four bytes, the length in eight (-1 for
    /// none), little endian, then the body.
    fn read(b: &[u8]) -> Option<Fetched> {
        let status = u32::from_le_bytes(b.get(..4)?.try_into().ok()?);
        let length = i64::from_le_bytes(b.get(4..12)?.try_into().ok()?);
        Some(Fetched {
            status: u16::try_from(status).ok()?,
            content_length: u64::try_from(length).ok(),
            body: b.get(12..)?.to_vec(),
        })
    }

    #[cfg(not(target_os = "wasi"))]
    fn write(&self) -> Vec<u8> {
        let mut out = u32::from(self.status).to_le_bytes().to_vec();
        let length = self.content_length.map_or(-1, |n| n as i64);
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&self.body);
        out
    }
}

/// Why the work stopped. code is what task.go turns back into its errors.
#[derive(Debug)]
pub struct Fault {
    pub code: &'static str,
    pub detail: String,
}

impl Fault {
    pub fn new(code: &'static str, detail: impl Into<String>) -> Fault {
        Fault {
            code,
            detail: detail.into(),
        }
    }

    /// A failure of this device's own disk.
    pub fn io(e: std::io::Error) -> Fault {
        let code = match e.kind() {
            std::io::ErrorKind::StorageFull => "disk_full",
            std::io::ErrorKind::NotFound => "no_file",
            _ => "io",
        };
        Fault::new(code, e.to_string())
    }
}

pub type Res<T> = Result<T, Fault>;

#[derive(Default)]
struct Slot {
    ask: Option<Ask>,
    reply: Option<Reply>,
}

/// The work's side of the exchange.
#[derive(Clone, Default)]
pub struct Host(Rc<RefCell<Slot>>);

struct Answer<'a>(&'a Host);

impl Future for Answer<'_> {
    type Output = Reply;

    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Reply> {
        match self.0.0.borrow_mut().reply.take() {
            Some(r) => Poll::Ready(r),
            None => Poll::Pending,
        }
    }
}

impl Host {
    async fn ask(&self, ask: Ask) -> Reply {
        self.0.borrow_mut().ask = Some(ask);
        Answer(self).await
    }

    /// The file's bytes, or None when there is no such file.
    pub async fn read(&self, name: String) -> Res<Option<Vec<u8>>> {
        let r = self.ask(Ask::Read(name)).await;
        match r.status {
            OK => Ok(Some(r.body)),
            NOT_EXIST => Ok(None),
            _ => Err(Fault::new("host", "")),
        }
    }

    /// Makes a file that is not there yet. One that is already there is left as it is.
    pub async fn create(&self, name: String, data: Vec<u8>) -> Res<()> {
        self.create_new(name, data).await.map(|_| ())
    }

    /// Makes a file, and says false when one of that name was already there.
    pub async fn create_new(&self, name: String, data: Vec<u8>) -> Res<bool> {
        match self.ask(Ask::Create(name, data)).await.status {
            OK => Ok(true),
            EXISTS => Ok(false),
            _ => Err(Fault::new("host", "")),
        }
    }

    async fn done(&self, ask: Ask) -> Res<()> {
        match self.ask(ask).await.status {
            OK => Ok(()),
            _ => Err(Fault::new("host", "")),
        }
    }

    pub async fn remove(&self, name: String) -> Res<()> {
        self.done(Ask::Remove(name)).await
    }

    pub async fn replace(&self, from: String, to: String) -> Res<()> {
        self.done(Ask::Replace(from, to)).await
    }

    pub async fn remove_all(&self, dir: String) -> Res<()> {
        self.done(Ask::RemoveAll(dir)).await
    }

    /// What is in a directory: each name, its size, and whether it is a directory.
    pub async fn entries(&self, dir: &str) -> Res<Vec<(String, i64, bool)>> {
        let r = self.ask(Ask::List(dir.to_string())).await;
        if r.status != OK {
            return Err(Fault::new("host", ""));
        }
        serde_json::from_slice(&r.body).map_err(|e| Fault::new("io", e.to_string()))
    }

    /// The names and sizes of the files in a directory, without its directories.
    pub async fn files(&self, dir: &str) -> Res<Vec<(String, i64)>> {
        let all = self.entries(dir).await?;
        Ok(all
            .into_iter()
            .filter(|(_, _, is_dir)| !is_dir)
            .map(|(name, size, _)| (name, size))
            .collect())
    }

    /// One GET, following redirects. Any status is an answer; no reply at all is a fault with code
    /// "net", in the words the interface turns into a plain sentence.
    pub async fn fetch(&self, url: String, headers: Vec<(String, String)>) -> Res<Fetched> {
        self.get(url, headers, None).await
    }

    /// fetch, reading no more of the reply than max bytes and one more, so that a body longer
    /// than max tells the work the reply was too big without all of it being held.
    pub async fn fetch_at_most(
        &self,
        url: String,
        headers: Vec<(String, String)>,
        max: usize,
    ) -> Res<Fetched> {
        self.get(url, headers, Some(max as u64)).await
    }

    async fn get(
        &self,
        url: String,
        headers: Vec<(String, String)>,
        max: Option<u64>,
    ) -> Res<Fetched> {
        let r = self.ask(Ask::Fetch(url, headers, max)).await;
        match r.status {
            OK => Fetched::read(&r.body).ok_or_else(|| Fault::new("net", "request failed")),
            _ => Err(Fault::new(
                "net",
                String::from_utf8_lossy(&r.body).into_owned(),
            )),
        }
    }

    pub async fn advance(&self, n: usize) {
        self.ask(Ask::Advance(n as u64)).await;
    }
}

pub enum Step {
    Ask(Ask),
    Done(Res<Vec<u8>>),
}

/// Set to non-zero to stop the request under way, from any thread.
pub type Cancel = std::sync::atomic::AtomicI32;

/// One piece of work and the exchange with it.
pub struct Task {
    host: Host,
    work: Pin<Box<dyn Future<Output = Res<Vec<u8>>>>>,
    asked: bool,
    cancel: std::sync::Arc<Cancel>,
}

impl Task {
    pub fn new<F: Future<Output = Res<Vec<u8>>> + 'static>(work: impl FnOnce(Host) -> F) -> Task {
        let host = Host::default();
        Task {
            work: Box::pin(work(host.clone())),
            host,
            asked: false,
            cancel: Default::default(),
        }
    }

    /// A handle that stops a request under way; it stays good after the task is gone.
    pub fn canceller(&self) -> std::sync::Arc<Cancel> {
        self.cancel.clone()
    }

    /// Goes on until the work needs something of the caller or is done. reply answers the last
    /// ask, and is ignored on the first step. A task that is done must not be stepped again.
    pub fn step(&mut self, mut reply: Reply) -> Step {
        loop {
            self.host.0.borrow_mut().reply = self.asked.then_some(reply);
            // Asking is the only thing the work ever waits for.
            let polled = self
                .work
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()));
            if let Poll::Ready(done) = polled {
                return Step::Done(done);
            }
            let Some(ask) = self.host.0.borrow_mut().ask.take() else {
                return Step::Done(Err(Fault::new("io", "the work stopped unexpectedly")));
            };
            self.asked = true;
            match self.own(ask) {
                Ok(done) => reply = done,
                Err(ask) => return Step::Ask(ask),
            }
        }
    }

    /// Does what the core can do itself: here, web requests.
    #[cfg(not(target_os = "wasi"))]
    fn own(&self, ask: Ask) -> Result<Reply, Ask> {
        use std::io::Read;
        let Ask::Fetch(url, headers, max) = ask else {
            return Err(ask);
        };
        let headers: Vec<(&str, &str)> = headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let limit = std::time::Duration::from_secs(10 * 60);
        let got = crate::net::fetch(&url, &headers, limit, &self.cancel).and_then(|mut r| {
            let mut body = Vec::new();
            let keep = max.map_or(u64::MAX, |m| m.saturating_add(1));
            (&mut r.body)
                .take(keep)
                .read_to_end(&mut body)
                .map_err(|e| format!("GET {url}: request failed: {e}"))?;
            Ok(Fetched {
                status: r.status,
                content_length: r.content_length,
                body,
            })
        });
        Ok(match got {
            Ok(f) => Reply {
                status: OK,
                body: f.write(),
            },
            Err(e) => Reply {
                status: EXISTS + 1,
                body: e.into_bytes(),
            },
        })
    }

    #[cfg(target_os = "wasi")]
    fn own(&self, ask: Ask) -> Result<Reply, Ask> {
        Err(ask)
    }
}

#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn a_reply_over_the_limit_is_cut_just_past_it() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0; 2048];
                if stream.read(&mut buf).unwrap_or(0) > 0 {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n0123456789",
                    );
                }
            }
        });
        let mut task =
            Task::new(async move |h| Ok(h.fetch_at_most(url, Vec::new(), 4).await?.body));
        match task.step(Reply::default()) {
            Step::Done(Ok(body)) => assert_eq!(body, b"01234"),
            _ => panic!("the caller was asked"),
        }
    }

    #[test]
    fn a_download_is_done_by_the_core_where_it_can_be() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut buf = [0; 2048];
                if stream.read(&mut buf).unwrap_or(0) > 0 {
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\ngone",
                    );
                }
            }
        });
        let mut task = Task::new(async move |h| {
            let f = h.fetch(url, Vec::new()).await?;
            assert_eq!((f.status, f.content_length), (404, Some(4)));
            Ok(f.body)
        });
        match task.step(Reply::default()) {
            Step::Done(Ok(body)) => assert_eq!(body, b"gone"),
            _ => panic!("the caller was asked"),
        }
    }
}
