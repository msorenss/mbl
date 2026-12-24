//! A small LDAP v3 client: connect (TLS or StartTLS), bind with a password, search.
//!
//! Written here instead of using the `ldap3` crate because that crate stops with a panic on
//! answers it does not expect, and MBL's release build aborts on a panic: one broken packet
//! from the directory, or from someone in between on an unencrypted connection, would stop
//! the whole server. This client limits how much it reads and never follows referrals.

use std::net::SocketAddr;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{CertificateError, ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::ber::{
    self, BOOLEAN, ENUMERATED, INTEGER, Malformed, OCTET_STRING, Reader, SEQUENCE, SET, tlv,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How long one of a name's addresses is alone before the next is tried as well.
const NEXT_ADDRESS: Duration = Duration::from_millis(250);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(4);
/// Largest single message, and most that is read for one search.
const MAX_MESSAGE: usize = 1024 * 1024;
const MAX_SEARCH: usize = 4 * 1024 * 1024;
const START_TLS: &str = "1.3.6.1.4.1.1466.20037";

/// Result codes MBL tells apart (RFC 4511 §4.1.9).
pub const NO_SUCH_OBJECT: i32 = 32;
pub const INVALID_CREDENTIALS: i32 = 49;
const SIZE_LIMIT: i32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// No connection: address, port or firewall.
    Connect(String),
    Timeout,
    /// The certificate is not trusted, has expired or is for another name.
    Certificate(String),
    /// TLS failed for another reason, or the server refused StartTLS.
    Tls(String),
    /// The server answered with a result code other than success.
    Refused {
        code: i32,
        text: String,
    },
    /// The answer was not LDAP.
    Protocol,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connect(detail) => write!(f, "no connection: {detail}"),
            Self::Timeout => f.write_str("no answer in time"),
            Self::Certificate(detail) => write!(f, "certificate: {detail}"),
            Self::Tls(detail) => write!(f, "encryption: {detail}"),
            Self::Refused { code, text } if text.is_empty() => write!(f, "result code {code}"),
            Self::Refused { code, text } => write!(f, "result code {code}: {text}"),
            Self::Protocol => f.write_str("the answer was not LDAP"),
        }
    }
}

impl From<Malformed> for Failure {
    fn from(_: Malformed) -> Self {
        Self::Protocol
    }
}

type Result<T> = std::result::Result<T, Failure>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// `ldaps://`: TLS from the first byte.
    Tls,
    /// `ldap://`, encrypted before anything secret is sent.
    StartTls,
    /// `ldap://` without encryption (home network only; the settings check that).
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// A name or an IP address, without brackets.
    pub host: String,
    pub port: u16,
    pub security: Security,
}

#[derive(Debug, Clone, Copy)]
pub enum Scope {
    /// The entry itself.
    Base,
    /// The entry and everything below it.
    Subtree,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub dn: String,
    pub(super) attributes: Vec<(String, Vec<Vec<u8>>)>,
}

impl Entry {
    /// The raw values of an attribute; its name's case does not matter.
    pub fn values(&self, name: &str) -> impl Iterator<Item = &[u8]> {
        self.attributes
            .iter()
            .filter(move |(k, _)| k.eq_ignore_ascii_case(name))
            .flat_map(|(_, values)| values.iter().map(Vec::as_slice))
    }

    pub fn texts(&self, name: &str) -> impl Iterator<Item = &str> {
        self.values(name)
            .filter_map(|v| std::str::from_utf8(v).ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
    }
}

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

pub struct Connection {
    stream: Box<dyn Stream>,
    buffer: Vec<u8>,
    last_id: i32,
}

/// The system's certificate authorities, read once.
static SYSTEM_ROOTS: LazyLock<RootCertStore> = LazyLock::new(|| {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    roots
});

/// The certificates in a PEM text; an error in words when there are none or one is broken.
pub fn read_pem(pem: &str) -> std::result::Result<RootCertStore, String> {
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(pem.as_bytes()) {
        let cert = cert.map_err(|_| "the CA certificate is not valid PEM".to_owned())?;
        roots.add(cert).map_err(|_| "the CA certificate cannot be read".to_owned())?;
    }
    if roots.is_empty() {
        return Err("the CA certificate must start with -----BEGIN CERTIFICATE-----".into());
    }
    Ok(roots)
}

/// TLS settings that trust only the given CA, or the system's when there is none.
fn tls_config(ca_pem: &str) -> Result<Arc<ClientConfig>> {
    let roots = if ca_pem.trim().is_empty() {
        SYSTEM_ROOTS.clone()
    } else {
        read_pem(ca_pem).map_err(Failure::Certificate)?
    };
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| Failure::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// What a failed handshake means; certificate trouble is by far the most common.
fn tls_failure(error: &std::io::Error, host: &str) -> Failure {
    use CertificateError as C;
    let inner = error.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
    match inner {
        Some(rustls::Error::InvalidCertificate(reason)) => Failure::Certificate(match reason {
            C::UnknownIssuer => "signed by a CA this server does not trust".into(),
            C::Expired | C::ExpiredContext { .. } => "it has expired".into(),
            C::NotValidYet | C::NotValidYetContext { .. } => "it is not valid yet".into(),
            C::NotValidForName | C::NotValidForNameContext { .. } => {
                format!("it is not made for {host}")
            }
            other => other.to_string(),
        }),
        Some(other) => Failure::Tls(other.to_string()),
        None => Failure::Tls(error.to_string()),
    }
}

/// Connects to the first of a name's addresses that answers, without waiting for each in turn: a
/// directory's name can stand for several servers, and Windows takes two seconds to say that
/// nothing listens at `localhost`'s IPv6 address.
async fn connect_to_any(
    addresses: impl IntoIterator<Item = SocketAddr>,
) -> std::io::Result<TcpStream> {
    let mut attempts = tokio::task::JoinSet::new();
    let mut start = tokio::time::Instant::now();
    for address in addresses {
        attempts.spawn(async move {
            tokio::time::sleep_until(start).await;
            TcpStream::connect(address).await
        });
        start += NEXT_ADDRESS;
    }
    let mut error = std::io::Error::other("the name has no address");
    // The other attempts end when `attempts` is dropped.
    while let Some(attempt) = attempts.join_next().await {
        match attempt.map_err(std::io::Error::other).flatten() {
            Ok(stream) => return Ok(stream),
            Err(e) => error = e,
        }
    }
    Err(error)
}

async fn encrypt(stream: TcpStream, address: &Address, ca_pem: &str) -> Result<Box<dyn Stream>> {
    let name = ServerName::try_from(address.host.clone())
        .map_err(|_| Failure::Certificate(format!("{} is not a server name", address.host)))?;
    let connector = tokio_rustls::TlsConnector::from(tls_config(ca_pem)?);
    let stream = timeout(CONNECT_TIMEOUT, connector.connect(name, stream))
        .await
        .map_err(|_| Failure::Timeout)?
        .map_err(|e| tls_failure(&e, &address.host))?;
    Ok(Box::new(stream))
}

impl Connection {
    pub async fn open(address: &Address, ca_pem: &str) -> Result<Self> {
        let connecting = async {
            let found = tokio::net::lookup_host((address.host.as_str(), address.port)).await?;
            connect_to_any(found).await
        };
        let stream = timeout(CONNECT_TIMEOUT, connecting)
            .await
            .map_err(|_| Failure::Timeout)?
            .map_err(|e| Failure::Connect(e.to_string()))?;
        let stream: Box<dyn Stream> = match address.security {
            Security::Tls => encrypt(stream, address, ca_pem).await?,
            Security::None => Box::new(stream),
            Security::StartTls => encrypt(start_tls(stream).await?, address, ca_pem).await?,
        };
        Ok(Self { stream, buffer: Vec::new(), last_id: 0 })
    }

    async fn send(&mut self, operation: &[u8]) -> Result<i32> {
        self.last_id += 1;
        let message = message(self.last_id, operation);
        let sending = async {
            self.stream.write_all(&message).await?;
            self.stream.flush().await
        };
        timeout(ANSWER_TIMEOUT, sending)
            .await
            .map_err(|_| Failure::Timeout)?
            .map_err(|e| Failure::Connect(e.to_string()))?;
        Ok(self.last_id)
    }

    /// The next answer to message `id`: the operation's tag, its content and its size.
    async fn receive(&mut self, id: i32) -> Result<(u8, Vec<u8>, usize)> {
        read_message(&mut self.stream, &mut self.buffer, id).await
    }

    /// Signs in on this connection. An empty name or password is refused here and never sent:
    /// many servers answer success to it without checking anything (RFC 4513 §5.1.2).
    pub async fn bind(&mut self, dn: &str, password: &str) -> Result<()> {
        if dn.trim().is_empty() || password.is_empty() {
            return Err(Failure::Refused { code: INVALID_CREDENTIALS, text: String::new() });
        }
        let mut content = ber::int(INTEGER, 3);
        content.extend(ber::text(dn));
        content.extend(tlv(0x80, password.as_bytes()));
        let id = self.send(&tlv(0x60, &content)).await?;
        match self.receive(id).await? {
            (0x61, answer, _) => success(&answer),
            _ => Err(Failure::Protocol),
        }
    }

    /// Entries matching `filter`, at most `limit` (more are left out without an error, so ask
    /// for one more than wanted to notice). Referrals are not followed.
    pub async fn search(
        &mut self,
        base: &str,
        scope: Scope,
        filter: &[u8],
        attributes: &[&str],
        limit: usize,
    ) -> Result<Vec<Entry>> {
        let mut content = ber::text(base);
        content.extend(ber::int(ENUMERATED, if matches!(scope, Scope::Base) { 0 } else { 2 }));
        content.extend(ber::int(ENUMERATED, 0)); // never follow aliases
        content.extend(ber::int(INTEGER, i32::try_from(limit).unwrap_or(i32::MAX)));
        content.extend(ber::int(INTEGER, ANSWER_TIMEOUT.as_secs() as i32));
        content.extend(tlv(BOOLEAN, &[0]));
        content.extend_from_slice(filter);
        let names: Vec<u8> = attributes.iter().flat_map(|a| ber::text(a)).collect();
        content.extend(tlv(SEQUENCE, &names));
        let id = self.send(&tlv(0x63, &content)).await?;

        let mut entries = Vec::new();
        let mut read = 0;
        let collecting = async {
            loop {
                let (tag, answer, size) = self.receive(id).await?;
                read += size;
                if read > MAX_SEARCH {
                    return Err(Failure::Protocol);
                }
                match tag {
                    0x64 if entries.len() < limit => entries.push(entry(&answer)?),
                    // More entries than asked for, and pointers to other servers.
                    0x64 | 0x73 => {}
                    0x65 => {
                        return match success(&answer) {
                            Err(Failure::Refused { code: SIZE_LIMIT, .. }) => Ok(()),
                            other => other,
                        };
                    }
                    _ => return Err(Failure::Protocol),
                }
            }
        };
        timeout(ANSWER_TIMEOUT, collecting).await.map_err(|_| Failure::Timeout)??;
        Ok(entries)
    }

    /// Says goodbye; what the server answers does not matter.
    pub async fn close(mut self) {
        let _ = self.send(&tlv(0x42, &[])).await;
        let _ = timeout(Duration::from_secs(1), self.stream.shutdown()).await;
    }
}

fn message(id: i32, operation: &[u8]) -> Vec<u8> {
    let mut content = ber::int(INTEGER, id);
    content.extend_from_slice(operation);
    tlv(SEQUENCE, &content)
}

/// Asks for encryption on a plain connection.
async fn start_tls(mut stream: TcpStream) -> Result<TcpStream> {
    let request = message(1, &tlv(0x77, &tlv(0x80, START_TLS.as_bytes())));
    timeout(ANSWER_TIMEOUT, stream.write_all(&request))
        .await
        .map_err(|_| Failure::Timeout)?
        .map_err(|e| Failure::Connect(e.to_string()))?;
    let mut buffer = Vec::new();
    let (tag, answer, _) = read_message(&mut stream, &mut buffer, 1).await?;
    // Anything after the answer was sent before the encryption and could come from someone
    // in between, so it must not be read as an answer later.
    if tag != 0x78 || !buffer.is_empty() {
        return Err(Failure::Protocol);
    }
    success(&answer).map_err(|e| Failure::Tls(format!("the server refused StartTLS ({e})")))?;
    Ok(stream)
}

async fn read_message<S: AsyncRead + Unpin + ?Sized>(
    stream: &mut S,
    buffer: &mut Vec<u8>,
    id: i32,
) -> Result<(u8, Vec<u8>, usize)> {
    let reading = async {
        loop {
            if let Some(len) = ber::message_len(buffer)? {
                if len > MAX_MESSAGE {
                    return Err(Failure::Protocol);
                }
                if buffer.len() >= len {
                    let message: Vec<u8> = buffer.drain(..len).collect();
                    let mut reader = Reader::new(Reader::new(&message).expect(SEQUENCE)?);
                    let found = reader.int(INTEGER)?;
                    let (tag, content) = reader.any()?;
                    // Number 0 is the server saying that it closes the connection.
                    if found != id {
                        return Err(Failure::Protocol);
                    }
                    return Ok((tag, content.to_vec(), len));
                }
            }
            let mut chunk = [0u8; 8192];
            let n = stream.read(&mut chunk).await.map_err(|e| Failure::Connect(e.to_string()))?;
            if n == 0 {
                return Err(Failure::Connect("the server closed the connection".into()));
            }
            buffer.extend_from_slice(&chunk[..n]);
        }
    };
    timeout(ANSWER_TIMEOUT, reading).await.map_err(|_| Failure::Timeout)?
}

/// Reads an LDAPResult: result code, matched name, message.
fn success(answer: &[u8]) -> Result<()> {
    let mut reader = Reader::new(answer);
    let code = reader.int(ENUMERATED)?;
    if code == 0 {
        return Ok(());
    }
    reader.any()?;
    let text: String =
        reader.text()?.chars().filter(|c| !c.is_control()).take(200).collect::<String>();
    Err(Failure::Refused { code, text: text.trim().to_owned() })
}

fn entry(answer: &[u8]) -> Result<Entry> {
    let mut reader = Reader::new(answer);
    // A name MBL cannot read exactly must not be used to sign in with.
    let dn =
        String::from_utf8(reader.expect(OCTET_STRING)?.to_vec()).map_err(|_| Failure::Protocol)?;
    let mut list = Reader::new(reader.expect(SEQUENCE)?);
    let mut attributes = Vec::new();
    while !list.is_empty() {
        let mut attribute = Reader::new(list.expect(SEQUENCE)?);
        let name = attribute.text()?;
        let mut set = Reader::new(attribute.expect(SET)?);
        let mut values = Vec::new();
        while !set.is_empty() {
            values.push(set.expect(OCTET_STRING)?.to_vec());
        }
        attributes.push((name, values));
    }
    Ok(Entry { dn, attributes })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn results_and_entries_are_read() {
        let result = |code: i32, text: &str| {
            [ber::int(ENUMERATED, code), ber::text(""), ber::text(text)].concat()
        };
        assert_eq!(success(&result(0, "")), Ok(()));
        assert_eq!(
            success(&result(49, "80090308: data 533\u{0}")),
            Err(Failure::Refused { code: 49, text: "80090308: data 533".into() })
        );
        assert_eq!(success(&[]), Err(Failure::Protocol));

        let values = tlv(SET, &[ber::text("Anna"), ber::text(" ")].concat());
        let attribute = tlv(SEQUENCE, &[ber::text("CN"), values].concat());
        let raw = [ber::text("uid=anna"), tlv(SEQUENCE, &attribute)].concat();
        let e = entry(&raw).unwrap();
        assert_eq!(e.dn, "uid=anna");
        assert_eq!(e.texts("cn").collect::<Vec<_>>(), ["Anna"]);
        assert_eq!(e.values("cn").count(), 2);
        assert_eq!(e.values("mail").count(), 0);
        for cut in 0..raw.len() {
            assert!(entry(&raw[..cut]).is_err(), "{cut}");
        }
    }

    #[tokio::test]
    async fn an_address_that_does_not_answer_holds_up_no_other() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let good = listener.local_addr().unwrap();
        let closed = {
            let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            other.local_addr().unwrap()
        };
        // Reserved for documentation: nobody answers there, or the network says so at once.
        let silent: SocketAddr = "192.0.2.1:389".parse().unwrap();
        let since = std::time::Instant::now();
        let stream = connect_to_any([silent, closed, good]).await.unwrap();
        assert_eq!(stream.peer_addr().unwrap(), good);
        assert!(since.elapsed() < Duration::from_secs(2), "{:?}", since.elapsed());
        assert!(connect_to_any([closed]).await.is_err());
        assert!(connect_to_any([]).await.is_err());
    }

    #[tokio::test]
    async fn an_empty_password_is_never_sent() {
        let (mine, mut other) = tokio::io::duplex(1024);
        let mut c = Connection { stream: Box::new(mine), buffer: vec![], last_id: 0 };
        for (dn, password) in [("uid=anna", ""), ("", "secret"), (" ", "secret")] {
            assert!(matches!(
                c.bind(dn, password).await,
                Err(Failure::Refused { code: INVALID_CREDENTIALS, .. })
            ));
        }
        drop(c);
        let mut sent = Vec::new();
        other.read_to_end(&mut sent).await.unwrap();
        assert!(sent.is_empty());
    }

    #[tokio::test]
    async fn broken_answers_end_the_connection() {
        for answer in [
            &b"HTTP/1.1 400 Bad Request\r\n\r\n"[..],
            &[0x30, 0x00],
            &[0x30, 0x03, 2, 1, 1],
            &[0x30, 0x05, 2, 1, 1, 0x61, 0],
            &[0x30, 0x84, 0x7f, 0xff, 0xff, 0xff],
            &[0x30, 0x0c, 2, 1, 0, 0x78, 7, 10, 1, 52, 4, 0, 4, 0],
        ] {
            let (mine, mut other) = tokio::io::duplex(1024);
            other.write_all(answer).await.unwrap();
            let mut c = Connection { stream: Box::new(mine), buffer: vec![], last_id: 0 };
            assert_eq!(c.bind("cn=x", "y").await, Err(Failure::Protocol), "{answer:?}");
        }
    }
}
