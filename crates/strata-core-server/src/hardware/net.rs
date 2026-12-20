//! Les cartes réseau du serveur (Réglages › Matériel › Réseau) : leurs adresses, leur lien, leur
//! débit, leur famille. Repris de CG (`cg-server/src/hardware.rs`), Linux seulement.
use serde::Serialize;
use std::net::Ipv4Addr;

/// Une carte réseau et son lien.
#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Nic {
    pub name: String,
    /// `10.10.0.21/24`.
    pub ipv4: Vec<String>,
    pub mac: Option<String>,
    pub mtu: Option<u32>,
    /// Débit du lien, Mb/s.
    pub speed: Option<u32>,
    /// Le lien est monté (None : inconnu).
    pub up: Option<bool>,
    /// `ethernet`, `wifi`, `virtual`.
    pub kind: Option<&'static str>,
    /// La famille de la carte, d'après son pilote (« Mellanox ConnectX »).
    pub model: Option<String>,
    /// La carte PCI (`0000:3b:00`) : les ports d'une même carte la partagent.
    pub pci: Option<String>,
    /// Le numéro du port sur sa carte (0 = le premier : la fonction PCI).
    pub port: Option<u32>,
    /// Sur la carte mère (`eno1`), pas sur une carte ajoutée.
    pub onboard: bool,
    /// `sfp` (cage pour module ou câble) ou `rj45`, d'après la famille de la carte.
    pub connector: Option<&'static str>,
    /// Son horloge matérielle PTP (`ptp0`) : horodatage matériel possible.
    pub phc: Option<String>,
    /// Passé en DPDK (vfio-pci) : le noyau ne le voit plus, son lien n'est pas connu ici ; son
    /// adresse est celle que MTL prend.
    pub dpdk: bool,
    /// Une fonction virtuelle (SR-IOV, dans une VM) : pas de PTP sur ce port.
    pub vf: bool,
}

/// Les familles de cartes à cages SFP (10, 25, 100 Gb/s).
fn sfp_driver(driver: &str) -> bool {
    matches!(driver, "mlx5_core" | "mlx4_en" | "mlx4_core" | "ice" | "iavf" | "i40e" | "ixgbe" | "bnxt_en" | "sfc")
}

/// `0000:3b:00.1` → (`0000:3b:00`, 1).
fn pci_slot(address: &str) -> Option<(String, u32)> {
    let (slot, func) = address.rsplit_once('.')?;
    if slot.matches(':').count() != 2 {
        return None;
    }
    Some((slot.to_string(), func.parse().ok()?))
}

fn hex_id(v: &str) -> Option<u32> {
    u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok()
}

/// Une fonction virtuelle Intel (pilote iavf) : E810 (0x1889, « Adaptive Virtual Function »),
/// X710 (0x154c, 0x1571, 0x37cd).
pub fn pci_is_vf(vendor: &str, device: &str) -> bool {
    vendor.trim() == "0x8086" && hex_id(device).is_some_and(|d| matches!(d, 0x1889 | 0x154c | 0x1571 | 0x37cd))
}

/// La famille d'une carte d'après son identité PCI (un port passé en DPDK n'a plus son pilote).
pub fn pci_model(vendor: &str, device: &str) -> Option<&'static str> {
    let d = hex_id(device)?;
    Some(match vendor.trim() {
        "0x8086" => match d {
            0x1889 => "Intel E810 (VF)",
            0x154c | 0x1571 | 0x37cd => "Intel X710 (VF)",
            0x1591..=0x1593 | 0x1599 | 0x159b | 0x188a..=0x188e => "Intel E810",
            0x1572 | 0x1583..=0x1589 | 0x158a | 0x158b | 0x37d0..=0x37d3 => "Intel X710",
            0x10fb | 0x1528 | 0x1563 => "Intel X520",
            _ => return None,
        },
        "0x15b3" => "Mellanox ConnectX",
        "0x14e4" => "Broadcom NetXtreme-E",
        _ => return None,
    })
}

/// La famille d'une carte d'après son pilote Linux.
fn driver_model(driver: &str) -> Option<&'static str> {
    Some(match driver {
        "mlx5_core" => "Mellanox ConnectX",
        "mlx4_en" | "mlx4_core" => "Mellanox ConnectX-3",
        "ice" => "Intel E810",
        "i40e" => "Intel X710",
        "ixgbe" => "Intel X520",
        "igb" => "Intel I350",
        "igc" => "Intel I225",
        "e1000e" | "e1000" => "Intel Gigabit",
        "bnxt_en" => "Broadcom NetXtreme-E",
        "tg3" => "Broadcom NetXtreme",
        "r8169" | "r8125" => "Realtek",
        "atlantic" => "Aquantia AQtion",
        "sfc" => "Solarflare",
        "virtio_net" => "virtio",
        _ => return None,
    })
}

/// L'adresse IPv4 d'une interface, par son nom.
pub fn interface_ip(name: &str) -> Option<Ipv4Addr> {
    if name.is_empty() {
        return None;
    }
    // Une interface peut avoir une adresse IPv6 listée avant son IPv4.
    if_addrs::get_if_addrs().ok()?.into_iter().filter(|i| i.name == name).find_map(|i| match i.ip() {
        std::net::IpAddr::V4(ip) => Some(ip),
        _ => None,
    })
}

/// Des cartes réseau simulées (`STRATA_FAKE_NICS=connectx,i350`), pour travailler sans elles.
fn fake_nics() -> Option<Vec<Nic>> {
    let v = std::env::var("STRATA_FAKE_NICS").ok().filter(|v| !v.trim().is_empty())?;
    let mut out = vec![Nic {
        name: "eno1".into(),
        ipv4: vec!["10.0.0.20/24".into()],
        mac: Some("3c:ec:ef:10:00:01".into()),
        mtu: Some(1500),
        speed: Some(1000),
        up: Some(true),
        kind: Some("ethernet"),
        model: Some("Intel I350".into()),
        pci: Some("0000:01:00".into()),
        port: Some(0),
        onboard: true,
        connector: Some("rj45"),
        phc: Some("ptp0".into()),
        dpdk: false,
        vf: false,
    }];
    for (slot, m) in v.split(',').map(str::trim).enumerate() {
        let (model, ports, speed, sfp, mtu): (&str, u32, u32, bool, u32) = match m {
            "connectx" => ("Mellanox ConnectX", 2, 25000, true, 9000),
            "e810" => ("Intel E810", 2, 100000, true, 9000),
            "i350" => ("Intel I350", 4, 1000, false, 1500),
            "e810vf" => ("Intel E810 (VF)", 1, 25000, true, 9000),
            _ => continue,
        };
        let bus = 0x3b + slot as u32 * 0x20;
        for f in 0..ports {
            out.push(Nic {
                name: format!("ens{}f{f}", slot + 2),
                ipv4: if f < 2 { vec![format!("192.168.{}.20/24", 110 + 10 * f + 100 * slot as u32)] } else { vec![] },
                mac: Some(format!("b8:ce:f6:{:02x}:00:{f:02x}", bus)),
                mtu: Some(mtu),
                speed: (f < 2).then_some(speed),
                up: Some(f < 2),
                kind: Some("ethernet"),
                model: Some(model.into()),
                pci: Some(format!("0000:{bus:02x}:00")),
                port: Some(f),
                onboard: false,
                connector: Some(if sfp { "sfp" } else { "rj45" }),
                phc: (m != "e810vf").then(|| format!("ptp{}", out.len())),
                dpdk: false,
                vf: m == "e810vf",
            });
        }
    }
    Some(out)
}

/// L'horloge PTP matérielle d'une interface (`ptp0`) : celle que le pilote dit servir ce port
/// (`ethtool -T`). Les ports d'une même carte la partagent souvent (Intel E810 : une horloge
/// pour toute la carte), alors que /sys ne la montre que sous le premier port ; /sys reste le
/// recours.
pub fn phc_of(name: &str) -> Option<String> {
    if let Some(n) = fake_nics() {
        return n.into_iter().find(|n| n.name == name)?.phc;
    }
    if let Some(i) = phc_index(name) {
        return Some(format!("ptp{i}"));
    }
    let dir = std::fs::read_dir(std::path::Path::new("/sys/class/net").join(name).join("device/ptp")).ok()?;
    let mut v: Vec<String> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("ptp")).collect();
    v.sort();
    v.into_iter().next()
}

/// L'horloge PTP qui sert ce port d'après son pilote (`ETHTOOL_GET_TS_INFO`, comme `ethtool -T`) :
/// son numéro (`/dev/ptpN`), ou None (pas d'horloge, ou un port que le noyau ne tient plus).
fn phc_index(name: &str) -> Option<u32> {
    // `struct ethtool_ts_info` (linux/ethtool.h).
    #[repr(C)]
    #[derive(Default)]
    struct TsInfo {
        cmd: u32,
        so_timestamping: u32,
        phc_index: i32,
        tx_types: u32,
        tx_reserved: [u32; 3],
        rx_filters: u32,
        rx_reserved: [u32; 3],
    }
    // `struct ifreq` : le nom, puis l'adresse des données (le reste de l'union, inutilisé).
    #[repr(C)]
    struct IfReq {
        name: [libc::c_char; libc::IFNAMSIZ],
        data: *mut libc::c_void,
        _pad: [u8; 16],
    }
    const ETHTOOL_GET_TS_INFO: u32 = 0x41;
    const SIOCETHTOOL: libc::c_ulong = 0x8946;
    if name.is_empty() || name.len() >= libc::IFNAMSIZ {
        return None;
    }
    let mut info = TsInfo { cmd: ETHTOOL_GET_TS_INFO, phc_index: -1, ..Default::default() };
    let mut req = IfReq { name: [0; libc::IFNAMSIZ], data: (&mut info as *mut TsInfo).cast(), _pad: [0; 16] };
    for (d, b) in req.name.iter_mut().zip(name.bytes()) {
        *d = b as libc::c_char;
    }
    // SAFETY: a plain datagram socket, closed below; `req` points at `info`, both alive for the call.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return None;
        }
        let r = libc::ioctl(fd, SIOCETHTOOL as _, &mut req as *mut IfReq);
        libc::close(fd);
        if r < 0 {
            return None;
        }
    }
    u32::try_from(info.phc_index).ok()
}

/// Les cartes réseau, sans la boucle locale ; celles qui ont une adresse d'abord.
/// Les cartes réseau, relues au plus une fois par seconde (la page Réseau, la charge des ports,
/// NMOS et MTL les demandent souvent ; chaque lecture fait une dizaine de lectures sysfs par carte).
pub fn nics() -> Vec<Nic> {
    static CACHE: std::sync::Mutex<Option<(std::time::Instant, Vec<Nic>)>> = std::sync::Mutex::new(None);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, list)) = c.as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(1) {
            return list.clone();
        }
    }
    let list = nics_now();
    *c = Some((std::time::Instant::now(), list.clone()));
    list
}

fn nics_now() -> Vec<Nic> {
    if let Some(fake) = fake_nics() {
        return fake;
    }
    let addrs = if_addrs::get_if_addrs().unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    if let Ok(dir) = std::fs::read_dir("/sys/class/net") {
        names.extend(dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()));
    }
    for a in &addrs {
        if !names.contains(&a.name) {
            names.push(a.name.clone());
        }
    }
    let mut out: Vec<Nic> = names
        .into_iter()
        .filter(|n| !addrs.iter().any(|a| a.name == *n && a.is_loopback()) && n != "lo")
        .map(|name| {
            let ipv4 = addrs
                .iter()
                .filter(|a| a.name == name)
                .filter_map(|a| match &a.addr {
                    if_addrs::IfAddr::V4(v) => Some(format!("{}/{}", v.ip, u32::from(v.netmask).count_ones())),
                    _ => None,
                })
                .collect();
            let mut n = Nic { name, ipv4, ..Nic::default() };
            let dir = std::path::Path::new("/sys/class/net").join(&n.name);
            let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok().map(|s| s.trim().to_string());
            n.mac = read("address").filter(|m| !m.is_empty() && m != "00:00:00:00:00:00");
            n.mtu = read("mtu").and_then(|v| v.parse().ok());
            n.up = read("operstate").map(|s| s == "up" || (s == "unknown" && read("carrier").as_deref() == Some("1")));
            // -1 (ou illisible) sans lien.
            n.speed = read("speed").and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0 && n.up == Some(true)).map(|v| v as u32);
            let driver = std::fs::read_link(dir.join("device/driver")).ok().and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()));
            n.kind = Some(if dir.join("wireless").exists() || dir.join("phy80211").exists() {
                "wifi"
            } else if dir.join("device").exists() {
                "ethernet"
            } else {
                "virtual"
            });
            n.model = driver.as_deref().and_then(driver_model).map(str::to_string);
            // Une fonction virtuelle : la famille d'après son identité PCI.
            let id = |f: &str| read(&format!("device/{f}")).unwrap_or_default();
            if pci_is_vf(&id("vendor"), &id("device")) {
                n.vf = true;
                n.model = pci_model(&id("vendor"), &id("device")).map(str::to_string);
            }
            let address = std::fs::read_link(dir.join("device")).ok().and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()));
            if let Some((slot, func)) = address.as_deref().and_then(pci_slot) {
                n.pci = Some(slot);
                n.port = Some(func);
            }
            n.onboard = n.name.starts_with("eno");
            n.phc = phc_of(&n.name);
            if n.kind == Some("ethernet") {
                n.connector = Some(if driver.as_deref().is_some_and(sfp_driver) { "sfp" } else { "rj45" });
            }
            n
        })
        .collect();
    out.sort_by(|a, b| (a.ipv4.is_empty(), &a.name).cmp(&(b.ipv4.is_empty(), &b.name)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pci_slots() {
        assert_eq!(pci_slot("0000:3b:00.1"), Some(("0000:3b:00".into(), 1)));
        assert_eq!(pci_slot("0000:00:1f.6"), Some(("0000:00:1f".into(), 6)));
        assert_eq!(pci_slot("virtio0"), None);
        assert!(sfp_driver("mlx5_core") && sfp_driver("iavf") && !sfp_driver("igb"));
    }

    #[test]
    fn an_e810_vf_is_named_as_such() {
        assert!(pci_is_vf("0x8086", "0x1889\n"));
        assert_eq!(pci_model("0x8086", "0x1889"), Some("Intel E810 (VF)"));
        assert!(!pci_is_vf("0x8086", "0x159b"));
        assert_eq!(pci_model("0x8086", "0x159b"), Some("Intel E810"));
        assert!(!pci_is_vf("0x15b3", "0x1889"));
    }

    #[test]
    fn the_clock_of_a_port_is_asked_to_its_driver() {
        // La boucle locale n'a pas d'horloge ; un nom inconnu ou trop long non plus (sans planter).
        assert_eq!(phc_index("lo"), None);
        assert_eq!(phc_index("strata-none0"), None);
        assert_eq!(phc_index("a-name-far-too-long-for-linux"), None);
        assert_eq!(phc_index(""), None);
    }
}
