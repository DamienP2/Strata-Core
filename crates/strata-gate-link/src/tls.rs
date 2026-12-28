//! Le chiffrement et l'appairage.
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use ring::hmac;
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{ring as provider, verify_tls13_signature, CryptoProvider},
    pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, ServerName, UnixTime},
    server::danger::{ClientCertVerified, ClientCertVerifier},
    DigitallySignedStruct, DistinguishedName, Error, SignatureScheme,
};
use std::{path::Path, sync::Arc, time::Duration};

const ALPN: &[u8] = b"strata-gate";

/// Le certificat d'un côté, et sa clé.
pub struct Identity {
    cert: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
}

impl Clone for Identity {
    fn clone(&self) -> Self {
        Identity { cert: self.cert.clone(), key: self.key.clone_key() }
    }
}

impl Identity {
    /// Lu dans ce fichier (PEM), créé la première fois (0600).
    pub fn load(file: &Path) -> std::io::Result<Identity> {
        if let Ok(b) = std::fs::read(file) {
            if let (Ok(cert), Ok(key)) = (CertificateDer::from_pem_slice(&b), PrivateKeyDer::from_pem_slice(&b)) {
                return Ok(Identity { cert, key });
            }
            return Err(std::io::Error::other(format!("{}: not a certificate and its key", file.display())));
        }
        let ck = rcgen::generate_simple_self_signed(vec!["strata-gate".to_string()]).map_err(std::io::Error::other)?;
        private(file, format!("{}{}", ck.cert.pem(), ck.signing_key.serialize_pem()).as_bytes())?;
        let key = PrivateKeyDer::try_from(ck.signing_key.serialize_der()).map_err(std::io::Error::other)?;
        Ok(Identity { cert: ck.cert.der().clone(), key })
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.cert)
    }
}

/// Écrit un fichier que seul ce programme peut lire, d'un coup.
pub fn private(file: &Path, b: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = file.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(&tmp)?;
    f.write_all(b)?;
    f.sync_all()?;
    std::fs::rename(&tmp, file)
}

/// L'empreinte d'un certificat (SHA-256).
pub fn fingerprint(cert: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, cert).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// L'empreinte de l'autre côté.
pub fn peer(c: &quinn::Connection) -> Option<String> {
    let certs = c.peer_identity()?.downcast::<Vec<CertificateDer<'static>>>().ok()?;
    certs.first().map(|c| fingerprint(c))
}

/// Accepte tout certificat dont l'autre a bien la clé : c'est l'empreinte (ou le code) qui dit
/// ensuite si c'est le bon. `pin` : la seule empreinte acceptée.
#[derive(Debug)]
struct Pinned {
    pin: Option<String>,
    crypto: Arc<CryptoProvider>,
}

impl Pinned {
    fn check(&self, cert: &CertificateDer<'_>) -> Result<(), Error> {
        match &self.pin {
            Some(p) if *p != fingerprint(cert) => Err(Error::General("not the paired Gate".into())),
            _ => Ok(()),
        }
    }
    fn signed(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(m, c, d, &self.crypto.signature_verification_algorithms)
    }
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.check(cert).map(|()| ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.3 only".into()))
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        self.signed(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.crypto.signature_verification_algorithms.supported_schemes()
    }
}

impl ClientCertVerifier for Pinned {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: UnixTime) -> Result<ClientCertVerified, Error> {
        self.check(cert).map(|()| ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.3 only".into()))
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        self.signed(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.crypto.signature_verification_algorithms.supported_schemes()
    }
}

/// Le chiffrement : ring (pas de compilateur C exotique, un programme entièrement statique).
#[allow(deprecated)]
pub fn crypto() -> Arc<CryptoProvider> {
    Arc::new(provider::default_provider())
}

fn pinned(pin: Option<String>) -> Arc<Pinned> {
    Arc::new(Pinned { pin, crypto: crypto() })
}

/// N'importe quel certificat de serveur (pour un essai).
#[doc(hidden)]
pub fn any_server() -> Arc<dyn ServerCertVerifier> {
    pinned(None)
}

/// Des tampons larges : la liaison porte plusieurs vidéos, sur un réseau court et rapide.
fn transport() -> Arc<quinn::TransportConfig> {
    const MB: u32 = 1 << 20;
    let mut t = quinn::TransportConfig::default();
    t.max_idle_timeout(Some(Duration::from_secs(8).try_into().expect("short")))
        .keep_alive_interval(Some(Duration::from_secs(2)))
        .max_concurrent_bidi_streams(4096u32.into())
        .max_concurrent_uni_streams(0u32.into())
        .stream_receive_window((8 * MB).into())
        .receive_window((64 * MB).into())
        .send_window(64 * u64::from(MB))
        .datagram_receive_buffer_size(Some(16 * MB as usize))
        .datagram_send_buffer_size(4 * MB as usize);
    Arc::new(t)
}

/// Côté Gate : tout certificat est lu, l'empreinte est vérifiée ensuite.
pub fn server(id: &Identity) -> Result<quinn::ServerConfig, String> {
    let mut c = rustls::ServerConfig::builder_with_provider(crypto())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .with_client_cert_verifier(pinned(None))
        .with_single_cert(vec![id.cert.clone()], id.key.clone_key())
        .map_err(|e| e.to_string())?;
    c.alpn_protocols = vec![ALPN.to_vec()];
    let mut s = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(c).map_err(|e| e.to_string())?));
    s.transport_config(transport());
    Ok(s)
}

/// Côté Core. `pin` : l'empreinte du Gate appairé (aucune à l'appairage).
pub fn client(id: &Identity, pin: Option<String>) -> Result<quinn::ClientConfig, String> {
    let mut c = rustls::ClientConfig::builder_with_provider(crypto())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(pinned(pin))
        .with_client_auth_cert(vec![id.cert.clone()], id.key.clone_key())
        .map_err(|e| e.to_string())?;
    c.alpn_protocols = vec![ALPN.to_vec()];
    let mut q = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(c).map_err(|e| e.to_string())?));
    q.transport_config(transport());
    Ok(q)
}

/// Les lettres d'un code : sans celles qui se confondent.
const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// Un code d'appairage neuf (« K7QF-2M9X »).
pub fn new_code() -> String {
    use ring::rand::SecureRandom;
    let rng = ring::rand::SystemRandom::new();
    let mut s = String::new();
    while s.len() < 8 {
        let mut b = [0u8; 1];
        rng.fill(&mut b).expect("random");
        // Sans biais : les valeurs de trop sont retirées.
        if (b[0] as usize) < 256 / LETTERS.len() * LETTERS.len() {
            s.push(LETTERS[b[0] as usize % LETTERS.len()] as char);
        }
    }
    format!("{}-{}", &s[..4], &s[4..])
}

#[derive(Clone, Copy)]
pub enum Side {
    Core,
    Gate,
}

/// La preuve qu'un côté connaît le code, sur cette connexion précise : elle dépend de ses clés de
/// chiffrement, donc quelqu'un au milieu (qui en a deux) ne peut pas la renvoyer à l'autre. Le code
/// passe par argon2 et ne vaut qu'une heure : trop peu pour le retrouver d'après une preuve.
pub fn proof(c: &quinn::Connection, code: &str, side: Side) -> Option<hmac::Tag> {
    let (k, m) = material(c, code, side)?;
    Some(hmac::sign(&k, &m))
}

pub fn proven(c: &quinn::Connection, code: &str, side: Side, tag: &str) -> bool {
    let (Some((k, m)), Some(t)) = (material(c, code, side), unhex(tag)) else { return false };
    hmac::verify(&k, &m, &t).is_ok()
}

fn material(c: &quinn::Connection, code: &str, side: Side) -> Option<(hmac::Key, Vec<u8>)> {
    let mut salt = [0u8; 32];
    c.export_keying_material(&mut salt, b"strata-gate pairing", b"").ok()?;
    let code: String = code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
    let mut key = [0u8; 32];
    argon2::Argon2::default().hash_password_into(code.as_bytes(), &salt, &mut key).ok()?;
    let who: &[u8] = match side {
        Side::Core => b"core",
        Side::Gate => b"gate",
    };
    Some((hmac::Key::new(hmac::HMAC_SHA256, &key), who.to_vec()))
}

pub fn hex(b: impl AsRef<[u8]>) -> String {
    b.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}
