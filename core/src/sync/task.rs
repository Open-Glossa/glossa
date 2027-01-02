//! A piece of sync work that asks its caller for what only the caller can do. It is written as
//! ordinary async code and stepped by hand: no threads and no function pointers, so the desktop and
//! the web version drive it the same way. The synced copy may be a folder or a sync plugin.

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
        match self.ask(Ask::Create(name, data)).await.status {
            OK | EXISTS => Ok(()),
            _ => Err(Fault::new("host", "")),
        }
    }

    pub async fn remove(&self, name: String) -> Res<()> {
        match self.ask(Ask::Remove(name)).await.status {
            OK => Ok(()),
            _ => Err(Fault::new("host", "")),
        }
    }

    /// The names and sizes of the files in a directory, without its directories.
    pub async fn files(&self, dir: &str) -> Res<Vec<(String, i64)>> {
        let r = self.ask(Ask::List(dir.to_string())).await;
        if r.status != OK {
            return Err(Fault::new("host", ""));
        }
        serde_json::from_slice(&r.body).map_err(|e| Fault::new("io", e.to_string()))
    }

    pub async fn advance(&self, n: usize) {
        self.ask(Ask::Advance(n as u64)).await;
    }
}

pub enum Step {
    Ask(Ask),
    Done(Res<Vec<u8>>),
}

/// One piece of work and the exchange with it.
pub struct Task {
    host: Host,
    work: Pin<Box<dyn Future<Output = Res<Vec<u8>>>>>,
}

impl Task {
    pub fn new<F: Future<Output = Res<Vec<u8>>> + 'static>(work: impl FnOnce(Host) -> F) -> Task {
        let host = Host::default();
        Task {
            work: Box::pin(work(host.clone())),
            host,
        }
    }

    /// Goes on until the work needs something or is done. reply answers the last ask, and is
    /// ignored on the first step. A task that is done must not be stepped again.
    pub fn step(&mut self, reply: Reply) -> Step {
        let first = self.host.0.borrow_mut().ask.take().is_none();
        self.host.0.borrow_mut().reply = (!first).then_some(reply);
        // Asking is the only thing the work ever waits for.
        match self
            .work
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(done) => Step::Done(done),
            Poll::Pending => {
                let ask = self.host.0.borrow_mut().ask.take();
                match ask {
                    Some(ask) => {
                        // Left in place so that the next step knows there was one.
                        self.host.0.borrow_mut().ask = Some(Ask::Advance(0));
                        Step::Ask(ask)
                    }
                    None => Step::Done(Err(Fault::new("io", "sync stopped unexpectedly"))),
                }
            }
        }
    }
}
