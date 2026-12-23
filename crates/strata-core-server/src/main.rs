//! `strata-core` : le service (par défaut), et les commandes `user` et `app`.
use clap::{Args, Parser, Subcommand};
use std::{net::SocketAddr, path::PathBuf};
use strata_core_server::cli;

#[derive(Parser)]
#[command(name = "strata-core", version, about = "Strata Core: the cockpit and the base of a Strata server", args_conflicts_with_subcommands = true)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
    #[command(flatten)]
    run: RunArgs,
}

#[derive(Subcommand)]
enum Cmd {
    /// Lance le service (par défaut).
    Run(RunArgs),
    /// Les comptes.
    #[command(subcommand)]
    User(cli::UserCmd),
    /// Les applis installées.
    #[command(subcommand)]
    App(cli::AppCmd),
    /// Le HTTPS du Core.
    #[command(subcommand)]
    Https(cli::HttpsCmd),
    /// Le nom du serveur, son nom DNS, son fuseau.
    Config(cli::ConfigArgs),
    /// Essais de recette sans appli : mire et bip sur une sortie, niveau du son d'une entrée.
    #[command(subcommand)]
    Test(strata_core_server::recette::TestCmd),
    /// Le service ptp4l de Strata (posé par l'installateur).
    Ptp4lUnit,
    /// Le service phc2sys de Strata, qui passe le PTP à chrony (posé par l'installateur).
    Phc2sysUnit,
    /// Le fichier principal de chrony de Strata (posé par l'installateur).
    ChronyMain,
    /// Le service strata-media (posé par l'installateur).
    MediaUnit,
    /// Le service strata-mtl-manager, MTL Manager pour le ST 2110 en AF_XDP (posé par l'installateur).
    MtlManagerUnit,
    /// Essaie de charger une bibliothèque native (mxl, mtl) : le Core le fait dans un processus à
    /// part avant de la charger.
    #[command(hide = true)]
    LibProbe { lib: String },
    /// Le service strata-net (posé par l'installateur).
    NetUnit,
    /// Les adresses IP des interfaces (lancé en root par strata-net.service).
    NetSetup,
    /// Remet les adresses d'avant le dernier changement (lancé en root, minuteur de 2 min).
    NetRevert,
    /// Le service strata-disks (posé par l'installateur).
    DisksUnit,
    /// Agrandit un volume de données (lancé en root par strata-disks.service).
    DisksSetup,
    /// Le service strata-folders (posé par l'installateur).
    FoldersUnit,
    /// Crée le dossier d'une appli sur un volume de données (lancé en root par strata-folders.service).
    FoldersSetup,
    /// Le service strata-mounts (posé par l'installateur).
    MountsUnit,
    /// Monte les serveurs de stockage SMB et NFS (lancé en root par strata-mounts.service).
    MountsSetup,
    /// Le service strata-sysupdate (posé par l'installateur).
    SysupdateUnit,
    /// Met à jour le pilote NVIDIA et le noyau, ou redémarre (lancé en root par strata-sysupdate.service).
    SysupdateSetup,
    /// Hugepages et ports DPDK pour le ST 2110 (lancé en root par strata-media.service).
    MediaSetup {
        /// Le compte du service, à qui donner les ports DPDK.
        #[arg(long, default_value = "strata")]
        user: String,
    },
}

#[derive(Args, Default)]
struct RunArgs {
    /// L'adresse d'écoute (sinon celle des réglages, sinon 0.0.0.0:8080).
    #[arg(long, env = "STRATA_BIND")]
    bind: Option<SocketAddr>,
    /// Le dossier des données.
    #[arg(long, env = "STRATA_DATA_DIR")]
    data_dir: Option<PathBuf>,
    /// Sert l'interface depuis ce dossier au lieu de celle embarquée (développement).
    #[arg(long, env = "STRATA_WEB_DIR")]
    web_dir: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Some(Cmd::User(c)) => cli::user(c),
        Some(Cmd::App(c)) => cli::app(c),
        Some(Cmd::Https(c)) => cli::https(c),
        Some(Cmd::Config(c)) => cli::config(c),
        Some(Cmd::Test(c)) => strata_core_server::recette::run(c),
        Some(Cmd::Ptp4lUnit) => {
            print!("{}", strata_core_server::hardware::clock::PTP4L_UNIT);
            Ok(())
        }
        Some(Cmd::Phc2sysUnit) => {
            print!("{}", strata_core_server::hardware::clock::PHC2SYS_UNIT);
            Ok(())
        }
        Some(Cmd::ChronyMain) => {
            print!("{}", strata_core_server::hardware::clock::CHRONY_MAIN);
            Ok(())
        }
        Some(Cmd::MediaUnit) => {
            print!("{}", strata_core_server::hardware::media::UNIT);
            Ok(())
        }
        Some(Cmd::MtlManagerUnit) => {
            print!("{}", strata_core_server::hardware::media::MTL_MANAGER_UNIT);
            Ok(())
        }
        Some(Cmd::LibProbe { lib }) => strata_core_server::lib_probe(&lib),
        Some(Cmd::NetUnit) => {
            print!("{}", strata_core_server::hardware::ip::UNIT);
            Ok(())
        }
        Some(Cmd::DisksUnit) => {
            print!("{}", strata_core_server::disks::UNIT);
            Ok(())
        }
        Some(Cmd::DisksSetup) => strata_core_server::disks::setup().map_err(|e| anyhow::anyhow!(e)),
        Some(Cmd::FoldersUnit) => {
            print!("{}", strata_core_server::appconf::FOLDERS_UNIT);
            Ok(())
        }
        Some(Cmd::FoldersSetup) => strata_core_server::appconf::folders_setup().map_err(|e| anyhow::anyhow!(e)),
        Some(Cmd::MountsUnit) => {
            print!("{}", strata_core_server::mounts::UNIT);
            Ok(())
        }
        Some(Cmd::MountsSetup) => strata_core_server::mounts::setup().map_err(|e| anyhow::anyhow!(e)),
        Some(Cmd::SysupdateUnit) => {
            print!("{}", strata_core_server::sysupdate::UNIT);
            Ok(())
        }
        Some(Cmd::SysupdateSetup) => strata_core_server::sysupdate::setup().map_err(|e| anyhow::anyhow!(e)),
        Some(Cmd::NetSetup) => strata_core_server::hardware::ip::setup().map_err(|e| anyhow::anyhow!(e)),
        Some(Cmd::NetRevert) => strata_core_server::hardware::ip::revert().map_err(|e| anyhow::anyhow!(e)),
        Some(Cmd::MediaSetup { user }) => strata_core_server::hardware::media::setup(&user).map_err(|e| anyhow::anyhow!(e)),
        Some(Cmd::Run(r)) => run(r),
        None => run(cli.run),
    }
}

fn run(a: RunArgs) -> anyhow::Result<()> {
    use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};
    // Avant tout autre fil.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    tune_malloc();
    // La console, et l'anneau qui tient le journal de Santé.
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=warn".into()))
        .with(tracing_subscriber::fmt::layer())
        .with(strata_core_server::logs::Ring)
        .init();
    let data_dir = a.data_dir.unwrap_or_else(strata_core_server::user_data_dir);
    // Relancé à sa propre place (une mise à jour, un redémarrage) : les processus de l'ancien
    // programme sont encore les nôtres, et personne ne les attend plus.
    #[cfg(unix)]
    reap_leftovers();
    // Le journal sur disque, les plantages.
    let _ = std::fs::create_dir_all(&data_dir);
    strata_core_server::health::start(&data_dir);
    // Les réglages réseau de NDI que partagent le Core et les applis (Matériel › NDI) ; avant
    // tout fil, la bibliothèque NDI le lit en se chargeant.
    if std::env::var_os("NDI_CONFIG_DIR").is_none() {
        std::env::set_var("NDI_CONFIG_DIR", strata_core_server::hardware::ndi::config_dir(&data_dir));
    }
    // Réécrits à chaque démarrage : la carte de NDI a pu changer de nom ou d'adresse depuis.
    strata_core_server::hardware::ndi::refresh_settings(&data_dir);
    // Retenu avant tout : une mise à jour remplace le fichier, et son chemin ne se relirait plus.
    let exe = std::env::current_exe()?;
    // Une mise à jour qui ne tient pas : l'ancien Core est remis et relancé.
    if strata_core_server::updates::guard_start(&exe) {
        return restart(&exe);
    }
    // Une minute de marche confirme une mise à jour.
    {
        let exe = exe.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(60));
            strata_core_server::updates::confirm_start(&exe);
        });
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let ending = rt.block_on(strata_core_server::serve(a.bind, data_dir, a.web_dir))?;
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    if ending == strata_core_server::Ending::Restart {
        restart(&exe)?;
    }
    Ok(())
}

/// glibc garde pour lui la mémoire rendue : les images (plusieurs Mo chacune, par dizaines dans les
/// réserves des flux) finissent dans ses tas après le premier `free` (le seuil `mmap` monte tout
/// seul jusqu'à 32 Mo), un tas par fil (jusqu'à 8 par cœur), et y restent quand les flux
/// s'arrêtent : des Go au repos. Ici : un gros bloc est toujours pris à part (rendu au système dès
/// qu'il est libéré), au plus 8 tas, et ce qui est libre dans les tas rendu toutes les 30 s, quand
/// aucun flux ne tourne (le ménage bloque les allocations et vide les TLB de tous les fils : un
/// à-coup sur les images).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn tune_malloc() {
    // SAFETY: réglages de malloc, faits avant que d'autres fils existent.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 2 << 20);
        libc::mallopt(libc::M_ARENA_MAX, 8);
    }
    let _ = std::thread::Builder::new().name("malloc-trim".into()).spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(30));
        if strata_core_server::hardware::media_busy() {
            continue;
        }
        // SAFETY: rend au système les pages libres de tous les tas ; sûr à tout moment.
        unsafe {
            libc::malloc_trim(0);
        }
    });
}

/// Les processus laissés par le programme d'avant celui-ci (le Core relancé à sa place garde son
/// numéro de processus, et donc ses enfants) : les ffmpeg dont plus aucun fil ne s'occupe, les
/// applis d'avant. Arrêtés et attendus : ni zombies, ni encodeurs qui tournent pour rien.
#[cfg(unix)]
fn reap_leftovers() {
    let me = std::process::id();
    let mut left: Vec<(i32, String)> = Vec::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        // « pid (nom) état ppid … » : le nom peut contenir des espaces et des parenthèses.
        let Some((name, rest)) = stat.split_once(" (").and_then(|(_, r)| r.rsplit_once(") ")) else { continue };
        let mut f = rest.split_whitespace();
        let (_, ppid) = (f.next(), f.next().and_then(|p| p.parse::<u32>().ok()));
        if ppid == Some(me) {
            left.push((pid, name.to_string()));
        }
    }
    for (pid, _) in &left {
        // SAFETY: des processus enfants de celui-ci.
        unsafe {
            libc::kill(*pid, libc::SIGKILL);
        }
    }
    for (pid, _) in &left {
        let mut status = 0;
        // SAFETY: attend un enfant précis.
        unsafe {
            libc::waitpid(*pid, &mut status, 0);
        }
    }
    if !left.is_empty() {
        let names: Vec<&str> = left.iter().map(|(_, n)| n.as_str()).collect();
        eprintln!("strata-core: {} process(es) left by the previous run stopped ({})", left.len(), names.join(", "));
    }
}

/// Redémarre le Core. Sous systemd : le processus sort et le service en relance un neuf (tout ce
/// que DPDK, MTL et les pilotes tenaient est rendu par le noyau). Sinon (développement) : le même
/// programme, avec les mêmes arguments, à la place de celui-ci.
#[cfg(unix)]
fn restart(exe: &std::path::Path) -> anyhow::Result<()> {
    use std::os::unix::process::CommandExt;
    tracing::info!("redémarrage");
    if std::env::var_os("INVOCATION_ID").is_some() {
        std::process::exit(strata_core_server::RESTART_EXIT);
    }
    Err(std::process::Command::new(exe).args(std::env::args_os().skip(1)).exec().into())
}

#[cfg(not(unix))]
fn restart(_exe: &std::path::Path) -> anyhow::Result<()> {
    anyhow::bail!("restart is only supported on Linux")
}
