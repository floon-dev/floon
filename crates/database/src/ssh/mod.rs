//! SSH: a database server reached through an SSH server, as `ssh -L`
//! reaches it. A [`Tunnel`] listens on a port of this computer, on
//! `127.0.0.1` only, and carries each connection made to it through one
//! SSH session to the database server; the driver connects to that port
//! as to any server, so that whatever a driver does works the same
//! through SSH.
//!
//! The SSH server must be known: its key is checked against
//! `~/.ssh/known_hosts`, as `ssh` checks it. An unknown key is shown to
//! the user to trust, and a changed one refused.

mod config;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use russh::{
    ChannelOpenFailure,
    client::{self, Handle},
    keys::{self, HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate},
};

use crate::target::{Hop, HopAuth};

/// Longest connecting and signing in may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// What went wrong reaching an SSH server.
#[derive(Debug)]
pub enum SshError {
    /// Its key is not in `known_hosts`: the user is to see it first.
    Unknown {
        host: String,
        port: u16,
        key: Box<PublicKey>,
    },
    Failed(String),
}

impl SshError {
    /// As said where the key can't be shown to trust.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Unknown { .. } => "Untrusted SSH server: test it in Change… (F2).".into(),
            Self::Failed(message) => message.clone(),
        }
    }
}

impl From<String> for SshError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

/// A key as `known_hosts` has it, and its type and fingerprint as shown.
#[must_use]
pub fn describe_key(key: &PublicKey) -> (String, String) {
    let line = key.to_openssh().unwrap_or_default();
    let kind = match key.algorithm() {
        keys::Algorithm::Ed25519 => "ED25519".to_owned(),
        keys::Algorithm::Rsa { .. } => "RSA".to_owned(),
        keys::Algorithm::Ecdsa { .. } => "ECDSA".to_owned(),
        other => other.as_str().to_owned(),
    };
    (line, format!("{kind} {}", key.fingerprint(HashAlg::Sha256)))
}

/// Trusts `key` for `host` and `port`: kept in `~/.ssh/known_hosts`.
pub fn trust(host: &str, port: u16, key: &str) -> Result<(), String> {
    let key = PublicKey::from_openssh(key).map_err(|_| "That is not an SSH key.".to_owned())?;
    let file = known_hosts()?;
    if let Some(folder) = file.parent()
        && !folder.exists()
    {
        create_private_folder(folder).map_err(|err| format!("Could not create {err}"))?;
    }
    keys::known_hosts::learn_known_hosts_path(host, port, &key, &file)
        .map_err(|err| format!("Could not write {}: {err}", file.display()))
}

#[cfg(unix)]
fn create_private_folder(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

#[cfg(not(unix))]
fn create_private_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)
}

/// `path` with a leading `~` as the home folder.
#[must_use]
pub fn expand_home(path: &str) -> PathBuf {
    let rest = if path == "~" { Some("") } else { path.strip_prefix("~/") };
    match (rest, home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

fn home() -> Option<PathBuf> {
    std::env::home_dir()
}

fn known_hosts() -> Result<PathBuf, String> {
    home().map(|home| home.join(".ssh/known_hosts")).ok_or_else(|| "No home folder.".into())
}

/// Whether the server's key is known, as checked while connecting.
#[derive(Debug, Clone)]
enum Verdict {
    Unchecked,
    Known,
    Unknown(PublicKey),
    Changed,
}

/// Checks the server's key; the rest of a session needs nothing.
struct Checker {
    host: String,
    port: u16,
    verdict: Arc<Mutex<Verdict>>,
}

impl client::Handler for Checker {
    type Error = russh::Error;

    fn check_server_key(
        &mut self,
        offered: &PublicKeyOrCertificate,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send {
        let key = match offered {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(certificate) => {
                PublicKey::new(certificate.public_key().clone(), "")
            }
        };
        let verdict = match known_hosts().map(|file| {
            keys::known_hosts::check_known_hosts_path(&self.host, self.port, &key, file)
        }) {
            Ok(Ok(true)) => Verdict::Known,
            Ok(Err(keys::Error::KeyChanged { .. })) => Verdict::Changed,
            _ => Verdict::Unknown(key),
        };
        let known = matches!(verdict, Verdict::Known);
        *self.verdict.lock().unwrap_or_else(PoisonError::into_inner) = verdict;
        std::future::ready(Ok(known))
    }
}

type Session = Handle<Checker>;

/// Connects to the SSH server of `hop` and signs in.
async fn connect(hop: &Hop) -> Result<Session, SshError> {
    let found = config::lookup(&hop.host);
    let host = found.host_name.clone().unwrap_or_else(|| hop.host.clone());
    let port = hop.port.or(found.port).unwrap_or(22);
    let user = hop
        .user
        .clone()
        .or_else(|| found.user.clone())
        .or_else(|| std::env::var("USER").ok())
        .or_else(|| std::env::var("LOGNAME").ok())
        .ok_or_else(|| "Enter the SSH user.".to_owned())?;
    let verdict = Arc::new(Mutex::new(Verdict::Unchecked));
    let checker = Checker { host: host.clone(), port, verdict: Arc::clone(&verdict) };
    let settings = Arc::new(client::Config {
        // A database connection may idle long; the session must not.
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        inactivity_timeout: None,
        nodelay: true,
        ..client::Config::default()
    });
    let at = format!("{host}:{port}");
    let connecting = client::connect(settings, (host.as_str(), port), checker);
    let mut session = match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
        Err(_) => return Err(format!("SSH: {at} does not answer.").into()),
        Ok(Ok(session)) => session,
        Ok(Err(err)) => {
            let verdict = verdict.lock().unwrap_or_else(PoisonError::into_inner).clone();
            return Err(match verdict {
                Verdict::Unknown(key) => SshError::Unknown { host, port, key: Box::new(key) },
                Verdict::Changed => SshError::Failed(format!(
                    "SSH: the key of {at} changed. It may be an attack; if the server was \
                     changed on purpose, remove its old key from ~/.ssh/known_hosts."
                )),
                Verdict::Unchecked | Verdict::Known => {
                    SshError::Failed(connect_message(&err, &host, &at))
                }
            });
        }
    };
    let signing_in = sign_in(&mut session, &user, &hop.auth, &found.identity_files);
    match tokio::time::timeout(CONNECT_TIMEOUT, signing_in).await {
        Err(_) => Err(format!("SSH: {at} does not answer.").into()),
        Ok(result) => result.map(|()| session),
    }
}

/// Said of a failure to reach an SSH server.
fn connect_message(err: &russh::Error, host: &str, at: &str) -> String {
    match err {
        russh::Error::IO(io) if io.kind() == std::io::ErrorKind::ConnectionRefused => {
            format!("SSH: nothing answers at {at}.")
        }
        russh::Error::IO(io) if io.to_string().contains("lookup") => {
            format!("SSH: the host {host} is not known.")
        }
        russh::Error::IO(_) => format!("SSH: {at} can't be reached."),
        other => format!("SSH: {other}"),
    }
}

/// Signs in as `user`, as `auth` says.
async fn sign_in(
    session: &mut Session,
    user: &str,
    auth: &HopAuth,
    named: &[PathBuf],
) -> Result<(), SshError> {
    let failed = |err: russh::Error| SshError::Failed(format!("SSH: {err}"));
    match auth {
        HopAuth::Password(password) => {
            match session.authenticate_password(user, password).await.map_err(failed)? {
                russh::client::AuthResult::Success => Ok(()),
                russh::client::AuthResult::Failure { remaining_methods, .. }
                    if !remaining_methods.contains(&russh::MethodKind::Password) =>
                {
                    Err("SSH: the server takes no passwords. Sign in with a key.".to_owned().into())
                }
                russh::client::AuthResult::Failure { .. } => {
                    Err(format!("SSH: wrong user or password for {user}.").into())
                }
            }
        }
        HopAuth::Key { file: Some(file), passphrase } => {
            let key = load_key(file, passphrase)?;
            if offer(session, user, key).await.map_err(failed)? {
                Ok(())
            } else {
                Err(format!("SSH: the server does not accept this key for {user}.").into())
            }
        }
        // The keys `ssh` would try.
        HopAuth::Key { file: None, passphrase } => {
            let passphrase = Some(passphrase.as_str()).filter(|passphrase| !passphrase.is_empty());
            let (mut found, mut locked) = (false, false);
            for file in named.iter().cloned().chain(usual_keys()) {
                if !file.is_file() {
                    continue;
                }
                found = true;
                match keys::load_secret_key(&file, passphrase) {
                    Ok(key) => {
                        if offer(session, user, key).await.map_err(failed)? {
                            return Ok(());
                        }
                    }
                    Err(keys::Error::KeyIsEncrypted) => locked = true,
                    Err(_) => {}
                }
            }
            Err(if !found {
                "SSH: no key in ~/.ssh. Enter a key file.".to_owned()
            } else if locked {
                "SSH: your key needs its passphrase.".to_owned()
            } else {
                format!("SSH: the server does not accept your key for {user}.")
            }
            .into())
        }
    }
}

/// The private key in `file`, opened with `passphrase` if it has one.
fn load_key(file: &Path, passphrase: &str) -> Result<PrivateKey, String> {
    if !file.is_file() {
        return Err(format!("SSH: there is no key file {}.", file.display()));
    }
    let passphrase = Some(passphrase).filter(|passphrase| !passphrase.is_empty());
    keys::load_secret_key(file, passphrase).map_err(|err| match err {
        keys::Error::KeyIsEncrypted => "SSH: the key file needs its passphrase.".into(),
        _ if passphrase.is_some() => "SSH: wrong passphrase, or not a private key.".into(),
        _ => format!("SSH: {} is not a private key.", file.display()),
    })
}

/// Signs in with `key`: whether the server took it.
async fn offer(session: &mut Session, user: &str, key: PrivateKey) -> Result<bool, russh::Error> {
    let hash = if key.algorithm().is_rsa() {
        session.best_supported_rsa_hash().await?.flatten()
    } else {
        None
    };
    let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
    Ok(session.authenticate_publickey(user, key).await?.success())
}

/// The keys `ssh` tries unless told otherwise.
fn usual_keys() -> Vec<PathBuf> {
    let Some(home) = home() else { return Vec::new() };
    ["id_ed25519", "id_ecdsa", "id_rsa"].iter().map(|name| home.join(".ssh").join(name)).collect()
}

/// A port of this computer that leads, through an SSH server, to a
/// database server. Closed when dropped.
pub struct Tunnel {
    port: u16,
    shared: Arc<Shared>,
    accepting: tokio::task::JoinHandle<()>,
}

/// What every connection through a tunnel shares.
struct Shared {
    hop: Hop,
    /// The database server, as the SSH server reaches it.
    host: String,
    port: u16,
    /// Made when first needed, and again once closed.
    session: tokio::sync::Mutex<Option<Arc<Session>>>,
    /// What went wrong carrying a connection last, and when.
    failure: Mutex<Option<(Instant, String)>>,
}

impl Tunnel {
    /// Listens for connections to `host` and `port` through `hop`; must
    /// be called within the runtime. Connects only when [`Self::ready`]
    /// or a connection asks.
    pub fn open(hop: Hop, host: String, port: u16) -> Result<Self, String> {
        let bound = std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.set_nonblocking(true).map(|()| listener))
            .and_then(|listener| Ok((listener.local_addr()?.port(), listener)));
        let (local, listener) = bound.map_err(|err| format!("SSH: no port to listen on: {err}"))?;
        let listener = tokio::net::TcpListener::from_std(listener)
            .map_err(|err| format!("SSH: no port to listen on: {err}"))?;
        let shared = Arc::new(Shared {
            hop,
            host,
            port,
            session: tokio::sync::Mutex::new(None),
            failure: Mutex::new(None),
        });
        let accepting = tokio::spawn({
            let shared = Arc::clone(&shared);
            async move {
                while let Ok((connection, from)) = listener.accept().await {
                    tokio::spawn(Arc::clone(&shared).carry(connection, from.port()));
                }
            }
        });
        Ok(Self { port: local, shared, accepting })
    }

    /// The port of this computer to connect to.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Connects to the SSH server and signs in, unless done already.
    pub async fn ready(&self) -> Result<(), SshError> {
        self.shared.session().await.map(drop)
    }

    /// What went wrong carrying a connection since `since`, if anything.
    #[must_use]
    pub fn failure_since(&self, since: Instant) -> Option<String> {
        let failure = self.shared.failure.lock().unwrap_or_else(PoisonError::into_inner);
        failure.as_ref().filter(|(at, _)| *at >= since).map(|(_, message)| message.clone())
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

impl Shared {
    async fn session(&self) -> Result<Arc<Session>, SshError> {
        let mut session = self.session.lock().await;
        if let Some(open) = session.as_ref()
            && !open.is_closed()
        {
            return Ok(Arc::clone(open));
        }
        let open = Arc::new(connect(&self.hop).await?);
        *session = Some(Arc::clone(&open));
        Ok(open)
    }

    fn fail(&self, message: String) {
        *self.failure.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((Instant::now(), message));
    }

    /// Carries `connection` to the database server and back, until either
    /// end closes it.
    async fn carry(self: Arc<Self>, mut connection: tokio::net::TcpStream, from: u16) {
        let session = match self.session().await {
            Ok(session) => session,
            Err(err) => return self.fail(err.message()),
        };
        let opened = session
            .channel_open_direct_tcpip(
                &self.host,
                u32::from(self.port),
                "127.0.0.1",
                u32::from(from),
            )
            .await;
        let channel = match opened {
            Ok(channel) => channel,
            Err(err) => {
                let at = format!("{}:{}", self.host, self.port);
                return self.fail(match err {
                    russh::Error::ChannelOpenFailure(ChannelOpenFailure::ConnectFailed) => {
                        format!("Through SSH, nothing answers at {at}. Is the host as the SSH server sees it?")
                    }
                    russh::Error::ChannelOpenFailure(
                        ChannelOpenFailure::AdministrativelyProhibited,
                    ) => format!("The SSH server does not allow connections to {at}."),
                    other => format!("SSH: {other}"),
                });
            }
        };
        let mut stream = channel.into_stream();
        let _ = tokio::io::copy_bidirectional(&mut connection, &mut stream).await;
    }
}
