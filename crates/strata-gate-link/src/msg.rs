//! Les messages : du JSON précédé de sa longueur (u32).
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Un message ne dépasse pas cette taille.
const MAX: usize = 1 << 20;

/// Ce que le Core dit à Gate.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToGate {
    /// Le premier message. `proof` : la preuve du code, à l'appairage.
    Hello {
        v: u32,
        name: String,
        proof: Option<String>,
    },
    /// Tout ce que le Core veut ouvert (remplace la demande d'avant).
    Want(Want),
    /// Le flux UDP est branché : Gate peut envoyer ce qu'il gardait.
    FlowOk {
        flow: u32,
    },
    FlowEnd {
        flow: u32,
    },
    /// Aller chercher un flux UDP dehors (SRT, RIST en appelant).
    Dial {
        flow: u32,
        host: String,
        port: u16,
    },
    /// Oublier ce Core.
    Forget,
}

/// Ce que Gate dit au Core.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToCore {
    Welcome {
        v: u32,
        version: String,
        /// Le programme qu'il lui faut (`linux-x86_64`, `macos-universal`) ; vide : Linux.
        #[serde(default)]
        system: String,
        proof: Option<String>,
    },
    /// `code` (faux ou périmé), `unknown` (pas appairé), `version`.
    Refused {
        why: String,
    },
    State(State),
    /// Quelqu'un arrive sur un port UDP.
    Flow {
        flow: u32,
        id: String,
        from: String,
    },
    FlowOk {
        flow: u32,
    },
    FlowEnd {
        flow: u32,
        why: String,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Want {
    /// L'adresse e-mail donnée à Let's Encrypt.
    pub email: String,
    pub webs: Vec<Web>,
    pub ports: Vec<Port>,
}

/// Un nom servi en HTTPS sur le port 443.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct Web {
    pub id: String,
    pub host: String,
}

/// Un port ouvert vers Internet.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct Port {
    pub id: String,
    pub udp: bool,
    pub port: u16,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct State {
    pub version: String,
    pub webs: Vec<WebState>,
    pub ports: Vec<PortState>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct WebState {
    pub id: String,
    pub host: String,
    /// `acme`, `files` ou `self` (auto-signé, en attendant).
    pub cert: String,
    /// Jusqu'à quand le certificat vaut (secondes Unix).
    pub until: Option<i64>,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PortState {
    pub id: String,
    pub udp: bool,
    pub port: u16,
    pub error: Option<String>,
}

/// Le début d'un flux QUIC : ce qu'il porte.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Open {
    /// Gate → Core : une connexion HTTPS déjà déchiffrée. `turn` : c'est du TURN, pas du HTTP.
    Web { id: String, from: String, turn: bool },
    /// Gate → Core : une connexion sur un port TCP demandé.
    Tcp { id: String, from: String },
    /// Core → Gate : aller chercher un flux TCP dehors. Gate répond `Opened`.
    Connect { host: String, port: u16 },
    /// Core → Gate : une version neuve de Gate (`size` octets suivent). Gate répond `Opened`, puis
    /// redémarre avec elle.
    Program { version: String, size: u64, sha256: String },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Opened {
    pub error: Option<String>,
}

pub async fn write<T: Serialize>(w: &mut (impl AsyncWrite + Unpin), m: &T) -> std::io::Result<()> {
    let b = serde_json::to_vec(m).map_err(std::io::Error::other)?;
    let mut out = Vec::with_capacity(b.len() + 4);
    out.extend_from_slice(&(b.len() as u32).to_be_bytes());
    out.extend_from_slice(&b);
    w.write_all(&out).await
}

pub async fn read<T: DeserializeOwned>(r: &mut (impl AsyncRead + Unpin)) -> std::io::Result<T> {
    let n = r.read_u32().await? as usize;
    if n > MAX {
        return Err(std::io::Error::other("message too long"));
    }
    let mut b = vec![0; n];
    r.read_exact(&mut b).await?;
    serde_json::from_slice(&b).map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn there_and_back() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        let m = ToGate::Want(Want { email: "x".into(), webs: vec![Web { id: "call".into(), host: "call.gate.test".into() }], ports: vec![] });
        write(&mut a, &m).await.unwrap();
        assert_eq!(read::<ToGate>(&mut b).await.unwrap(), m);
        a.write_all(&u32::MAX.to_be_bytes()).await.unwrap();
        assert!(read::<ToGate>(&mut b).await.is_err());
    }
}
