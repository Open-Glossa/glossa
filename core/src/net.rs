//! Web requests, for the parts of the core that download things. A blocking client: callers already
//! run off the interface's thread. Which requests are made, and when, is the caller's to decide
//! (ADR 0009): nothing here sends anything by itself.
use std::io::{self, Read};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::{Agent, Body, http};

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

/// A request to this computer never goes through a proxy.
fn local(url: &str) -> bool {
    url.parse::<http::Uri>().ok().is_some_and(|u| {
        u.host().is_some_and(|h| {
            let h = h.trim_matches(['[', ']']);
            h == "localhost"
                || h.parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        })
    })
}

fn agent(url: &str) -> Agent {
    let mut config = Agent::config_builder()
        .tls_config(tls())
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false);
    // Otherwise the proxy is the one the environment names (HTTPS_PROXY, NO_PROXY).
    if local(url) {
        config = config.proxy(None);
    }
    config.build().into()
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
    let agent = agent(url);
    let mut req = match method {
        "GET" => agent.get(url),
        "HEAD" => agent.head(url),
        other => return Err(format!("unsupported request method {other}")),
    };
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let resp: http::Response<Body> = req.call().map_err(|e| format!("{method} {url}: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let host = host_of(url);
        return Err(format!("{host} answered {status} for {url}"));
    }
    let content_length = resp
        .headers()
        .get(http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let body = Reader {
        inner: resp.into_body().into_with_config().limit(u64::MAX).reader(),
        cancel,
    };
    Ok(Response {
        status: status.as_u16(),
        content_length,
        body,
    })
}

fn host_of(url: &str) -> String {
    let host = url
        .parse::<http::Uri>()
        .ok()
        .and_then(|u| u.host().map(str::to_string))
        .unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(&host).to_string()
}
