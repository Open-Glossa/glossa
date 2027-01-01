//! Web requests, for the parts of the core that download things. A blocking client: callers already
//! run off the interface's thread. Which requests are made, and when, is the caller's to decide
//! (ADR 0009): nothing here sends anything by itself.
use std::io::{self, Read};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::{Agent, Body, Proxy, http};

/// The longest one request, with its download, may take.
const TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Set to non-zero to stop a request. Go sets it when the command's context ends. It is looked at
/// before the request and between reads of the body.
pub type Cancel = AtomicI32;

pub const CANCELLED: &str = "cancelled";

pub fn cancelled(cancel: &Cancel) -> bool {
    cancel.load(Ordering::Relaxed) != 0
}

/// A reply with a 2xx status.
pub struct Response<'a> {
    #[allow(dead_code)] // asked for by other downloaders
    pub status: u16,
    /// The size the server gave, if it gave one. For HEAD, the size a GET would have.
    pub content_length: Option<u64>,
    /// The body, which ends with an error once cancel is set.
    pub body: Reader<'a>,
}

pub struct Reader<'a> {
    inner: ureq::BodyReader<'static>,
    cancel: &'a Cancel,
}

impl Read for Reader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if cancelled(self.cancel) {
            return Err(io::Error::other(CANCELLED));
        }
        self.inner.read(buf)
    }
}

/// The computer's trusted certificates, as a company or antivirus may have added its own; Mozilla's
/// list where none can be read.
fn roots() -> RootCerts {
    let found = rustls_native_certs::load_native_certs().certs;
    let certs: Vec<Certificate<'static>> = if found.is_empty() {
        webpki_roots_der()
    } else {
        found
            .iter()
            .map(|c| Certificate::from_der(c.as_ref()).to_owned())
            .collect()
    };
    RootCerts::Specific(Arc::new(certs))
}

fn webpki_roots_der() -> Vec<Certificate<'static>> {
    webpki_root_certs::TLS_SERVER_ROOT_CERTS
        .iter()
        .map(|c| Certificate::from_der(c.as_ref()).to_owned())
        .collect()
}

fn tls() -> TlsConfig {
    static TLS: OnceLock<TlsConfig> = OnceLock::new();
    TLS.get_or_init(|| {
        TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(ring()))
            .root_certs(roots())
            .build()
    })
    .clone()
}

/// ring builds with the C compiler the build already needs; rustls's other provider needs CMake too.
#[allow(deprecated)]
fn ring() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

fn loopback(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']);
    h == "localhost"
        || h.parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Windows takes 2 s to refuse a connection to a closed port on this computer (a proxy that is not
/// running, say). Go gives up at once there, and screens are written and tested for that, so look
/// first.
fn check_listening(host: &str, port: u16) -> io::Result<()> {
    let addrs = (host.trim_matches(['[', ']']), port).to_socket_addrs()?;
    let open = addrs
        .into_iter()
        .any(|a| TcpStream::connect_timeout(&a, Duration::from_millis(200)).is_ok());
    if open {
        Ok(())
    } else {
        Err(io::ErrorKind::ConnectionRefused.into())
    }
}

/// The agent for one request. A request to this computer never goes through a proxy; any other uses
/// the one the environment names (HTTPS_PROXY, NO_PROXY).
fn agent(url: &str) -> io::Result<Agent> {
    let uri = url.parse::<http::Uri>().ok();
    let host = uri.as_ref().and_then(http::Uri::host).unwrap_or_default();
    let proxy = if loopback(host) {
        None
    } else {
        Proxy::try_from_env().filter(|p| !uri.as_ref().is_some_and(|u| p.is_no_proxy(u)))
    };
    match &proxy {
        Some(p) if loopback(p.host()) => check_listening(p.host(), p.port())?,
        None if loopback(host) => {
            let port = uri.as_ref().and_then(http::Uri::port_u16).unwrap_or(80);
            check_listening(host, port)?
        }
        _ => {}
    }
    Ok(Agent::config_builder()
        .tls_config(tls())
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .proxy(proxy)
        .build()
        .into())
}

/// Why a request got no reply, in the words Go uses, which the interface knows and turns into a
/// plain sentence (frontend/src/helpers.ts).
fn reason(e: &ureq::Error) -> &'static str {
    use io::ErrorKind as Kind;
    match e {
        ureq::Error::HostNotFound => "no such host",
        ureq::Error::ConnectionFailed => "connection refused",
        ureq::Error::Timeout(_) => "i/o timeout",
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => "TLS handshake failed",
        ureq::Error::Io(e) => match e.kind() {
            Kind::ConnectionRefused => "connection refused",
            Kind::ConnectionReset | Kind::ConnectionAborted => "connection reset",
            Kind::NetworkUnreachable | Kind::HostUnreachable => "network is unreachable",
            Kind::TimedOut => "i/o timeout",
            _ => "request failed",
        },
        _ => "request failed",
    }
}

/// Makes one request, following redirects, and gives back the reply whatever its status.
fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<http::Response<Body>, String> {
    let failed = |e: ureq::Error| format!("{method} {url}: {}: {e}", reason(&e));
    let agent = agent(url).map_err(|e| failed(e.into()))?;
    let mut req = match method {
        "GET" => agent.get(url),
        "HEAD" => agent.head(url),
        other => return Err(format!("unsupported request method {other}")),
    };
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    req.config()
        .timeout_global(Some(timeout))
        .build()
        .call()
        .map_err(failed)
}

fn response(resp: http::Response<Body>, cancel: &Cancel) -> Response<'_> {
    let status = resp.status();
    let content_length = resp
        .headers()
        .get(http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let body = Reader {
        inner: resp.into_body().into_with_config().limit(u64::MAX).reader(),
        cancel,
    };
    Response {
        status: status.as_u16(),
        content_length,
        body,
    }
}

/// Makes one GET or HEAD request, following redirects. Any status but 2xx is an error that names
/// the host.
pub fn send<'a>(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    cancel: &'a Cancel,
) -> Result<Response<'a>, String> {
    if cancelled(cancel) {
        return Err(CANCELLED.into());
    }
    let resp = request(method, url, headers, TIMEOUT)?;
    let status = resp.status();
    if !status.is_success() {
        let host = host_of(url);
        return Err(format!("{host} answered {status} for {url}"));
    }
    Ok(response(resp, cancel))
}

/// One GET for a caller that reads the status itself, with its own time limit for the request and
/// its body. It stops as soon as cancel is set, even before the server has answered.
pub fn fetch<'a>(
    url: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
    cancel: &'a Cancel,
) -> Result<Response<'a>, String> {
    if cancelled(cancel) {
        return Err(CANCELLED.into());
    }
    let owned_url = url.to_string();
    let headers: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let (tx, rx) = mpsc::channel();
    // On its own thread: nothing can interrupt the wait for a reply. A cancelled request ends by
    // itself when its time is up.
    std::thread::spawn(move || {
        let headers: Vec<(&str, &str)> = headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let _ = tx.send(request("GET", &owned_url, &headers, timeout));
    });
    loop {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(resp) => return Ok(response(resp?, cancel)),
            Err(mpsc::RecvTimeoutError::Timeout) if cancelled(cancel) => {
                return Err(CANCELLED.into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(format!("GET {url}: request failed"));
            }
        }
    }
}

fn host_of(url: &str) -> String {
    let host = url
        .parse::<http::Uri>()
        .ok()
        .and_then(|u| u.host().map(str::to_string))
        .unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(&host).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interface only says "could not reach the internet" for words it knows.
    #[test]
    fn a_closed_port_is_refused_in_known_words() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .unwrap()
            .port();
        let never = Cancel::new(0);
        let url = format!("http://127.0.0.1:{port}/");
        let err = send("GET", &url, &[], &never).err().unwrap();
        assert!(err.contains("connection refused"), "{err}");
    }
}
