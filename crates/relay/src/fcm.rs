//! Sends push notifications through Firebase Cloud Messaging, with the
//! key of a Google service account that may send for the app's Firebase
//! project: a key that cannot ship in an open-source program, and stays
//! on the relay's server.
//!
//! Each notification is a data message that carries only what floon
//! sealed: the app opens it on the phone and shows it.

use std::{
    path::Path,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ring::{
    rand::SystemRandom,
    signature::{RSA_PKCS1_SHA256, RsaKeyPair},
};
use serde::Deserialize;
use serde_json::json;

/// What the access token is for: sending messages, nothing else.
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";

/// How long a notification waits for a phone that is offline: what is
/// older than this is no news any more.
const KEPT_FOR: &str = "3600s";

/// How long before its end an access token is replaced.
const RENEW_BEFORE: Duration = Duration::from_secs(300);

/// How long a request to Google may take.
const TIMEOUT: Duration = Duration::from_secs(15);

/// The service account's key, as Google gives it in a JSON file.
#[derive(Deserialize)]
struct ServiceAccount {
    project_id: String,
    client_email: String,
    private_key: String,
    token_uri: String,
}

/// Google's answer to the assertion: the access token, and for how many
/// seconds it holds.
#[derive(Deserialize)]
struct Granted {
    access_token: String,
    expires_in: u64,
}

/// Sends through Firebase Cloud Messaging.
pub struct Fcm {
    project: String,
    email: String,
    token_uri: String,
    key: RsaKeyPair,
    agent: ureq::Agent,
    /// The access token, and until when it holds.
    access: Mutex<Option<(String, Instant)>>,
}

impl std::fmt::Debug for Fcm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fcm").field("project", &self.project).finish_non_exhaustive()
    }
}

/// Why a notification was not sent.
#[derive(Debug, thiserror::Error)]
pub enum FcmError {
    #[error("could not sign in to Google: {0}")]
    SignIn(String),
    #[error("Firebase did not take the message: {0}")]
    Send(String),
}

impl Fcm {
    /// From the service account's key file at `path`.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let invalid =
            |message: String| std::io::Error::new(std::io::ErrorKind::InvalidData, message);
        let account: ServiceAccount = serde_json::from_slice(&std::fs::read(path)?)
            .map_err(|err| invalid(format!("not a service account's key: {err}")))?;
        let der = pem_body(&account.private_key)
            .ok_or_else(|| invalid("the private key is not in PEM".into()))?;
        let key = RsaKeyPair::from_pkcs8(&der)
            .map_err(|err| invalid(format!("the private key is not RSA in PKCS#8: {err}")))?;
        let agent = ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).build().new_agent();
        Ok(Self {
            project: account.project_id,
            email: account.client_email,
            token_uri: account.token_uri,
            key,
            agent,
            access: Mutex::new(None),
        })
    }

    /// Sends `sealed` to the phone with `token`. Blocks: run it off the
    /// relay's tasks.
    pub fn send(&self, token: &str, sealed: &str) -> Result<(), FcmError> {
        let access = self.access_token()?;
        let url = format!("https://fcm.googleapis.com/v1/projects/{}/messages:send", self.project);
        let message = json!({
            "message": {
                "token": token,
                "data": { "sealed": sealed },
                // Delivered at once, also to a phone that dozes, which then
                // runs the app's task to show it.
                "android": { "priority": "HIGH", "ttl": KEPT_FOR },
            }
        });
        self.agent
            .post(&url)
            .header("Authorization", &format!("Bearer {access}"))
            .send_json(&message)
            .map_err(|err| FcmError::Send(err.to_string()))?;
        Ok(())
    }

    /// An access token that holds, from Google once it is needed.
    fn access_token(&self) -> Result<String, FcmError> {
        let mut access = self.access.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((token, until)) = access.as_ref()
            && Instant::now() + RENEW_BEFORE < *until
        {
            return Ok(token.clone());
        }
        let assertion = self.assertion().map_err(FcmError::SignIn)?;
        let granted: Granted = self
            .agent
            .post(&self.token_uri)
            .send_form([
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .and_then(|mut response| response.body_mut().read_json())
            .map_err(|err| FcmError::SignIn(err.to_string()))?;
        let until = Instant::now() + Duration::from_secs(granted.expires_in);
        *access = Some((granted.access_token.clone(), until));
        Ok(granted.access_token)
    }

    /// A JSON Web Token, signed with the account's key, that asks Google
    /// for an access token.
    fn assertion(&self) -> Result<String, String> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let header = json!({ "alg": "RS256", "typ": "JWT" });
        let claims = json!({
            "iss": self.email,
            "scope": SCOPE,
            "aud": self.token_uri,
            "iat": now,
            "exp": now + 3600,
        });
        let part = |value: &serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!("{}.{}", part(&header), part(&claims));
        let mut signature = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), signed.as_bytes(), &mut signature)
            .map_err(|err| err.to_string())?;
        Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}

/// The bytes of a PEM block: its lines between the first and the last.
fn pem_body(pem: &str) -> Option<Vec<u8>> {
    let body: String = pem
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect();
    STANDARD.decode(body).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pem_block_is_read_without_its_frame() {
        let pem = "-----BEGIN PRIVATE KEY-----\nAAEC\nAwQF\n-----END PRIVATE KEY-----\n";
        assert_eq!(pem_body(pem), Some(vec![0, 1, 2, 3, 4, 5]));
        assert_eq!(pem_body("-----BEGIN-----\n%%%\n-----END-----"), None);
    }

    #[test]
    fn a_key_file_that_is_not_a_service_account_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key.json");
        std::fs::write(&path, r#"{"type": "authorized_user"}"#).unwrap();
        assert!(Fcm::load(&path).is_err());
    }
}
