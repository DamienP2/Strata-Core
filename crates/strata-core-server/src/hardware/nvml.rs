//! NVML (`libnvidia-ml.so.1`, livrée avec le pilote NVIDIA) : la charge des GPU NVIDIA et de
//! chaque processus, lue sans lancer `nvidia-smi` (qui prend près d'une seconde de processeur à
//! chaque lancement). Chargée et ouverte une fois ; absente ou en échec : `gpu` se rabat sur
//! `nvidia-smi` (espacé), qui dit l'erreur en clair. Réessayée au plus chaque minute.
use std::{
    collections::HashMap,
    ffi::{c_char, c_int, c_uint, c_ulonglong, c_void},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use super::gpu::ProcUse;

type Ret = c_int;
type Device = *mut c_void;

const SUCCESS: Ret = 0;
const ERROR_INSUFFICIENT_SIZE: Ret = 7;
/// `NVML_VALUE_NOT_AVAILABLE` : la mémoire d'un processus, inconnue.
const NOT_AVAILABLE: u64 = u64::MAX;

/// `nvmlPciInfo_t`.
#[repr(C)]
struct PciInfo {
    bus_id_legacy: [c_char; 16],
    domain: c_uint,
    bus: c_uint,
    device: c_uint,
    pci_device_id: c_uint,
    pci_sub_system_id: c_uint,
    bus_id: [c_char; 32],
}

/// `nvmlMemory_t` (octets).
#[repr(C)]
#[derive(Default)]
struct Memory {
    total: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

/// `nvmlUtilization_t` (%).
#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

/// `nvmlProcessUtilizationSample_t`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcSample {
    pid: c_uint,
    time_stamp: c_ulonglong,
    sm_util: c_uint,
    mem_util: c_uint,
    enc_util: c_uint,
    dec_util: c_uint,
}

/// `nvmlProcessInfo_t` (`_v2` et `_v3` : la même forme).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcInfo {
    pid: c_uint,
    used_gpu_memory: c_ulonglong,
    gpu_instance_id: c_uint,
    compute_instance_id: c_uint,
}

type ProcList = unsafe extern "C" fn(Device, *mut c_uint, *mut ProcInfo) -> Ret;

struct Lib {
    _lib: libloading::Library,
    count: unsafe extern "C" fn(*mut c_uint) -> Ret,
    handle: unsafe extern "C" fn(c_uint, *mut Device) -> Ret,
    pci: unsafe extern "C" fn(Device, *mut PciInfo) -> Ret,
    name: unsafe extern "C" fn(Device, *mut c_char, c_uint) -> Ret,
    driver: unsafe extern "C" fn(*mut c_char, c_uint) -> Ret,
    memory: unsafe extern "C" fn(Device, *mut Memory) -> Ret,
    utilization: unsafe extern "C" fn(Device, *mut Utilization) -> Ret,
    encoder: unsafe extern "C" fn(Device, *mut c_uint, *mut c_uint) -> Ret,
    decoder: unsafe extern "C" fn(Device, *mut c_uint, *mut c_uint) -> Ret,
    temperature: unsafe extern "C" fn(Device, c_int, *mut c_uint) -> Ret,
    power: unsafe extern "C" fn(Device, *mut c_uint) -> Ret,
    encoder_stats: Option<unsafe extern "C" fn(Device, *mut c_uint, *mut c_uint, *mut c_uint) -> Ret>,
    proc_util: Option<unsafe extern "C" fn(Device, *mut ProcSample, *mut c_uint, c_ulonglong) -> Ret>,
    compute_procs: Option<ProcList>,
    graphics_procs: Option<ProcList>,
}

// NVML s'appelle de n'importe quel fil.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

fn load() -> Result<Lib, String> {
    let mut last = String::from("libnvidia-ml.so.1 not found");
    for name in ["libnvidia-ml.so.1", "libnvidia-ml.so"] {
        // SAFETY: the NVIDIA library, loaded once and kept for the life of the Core.
        let lib = match unsafe { libloading::Library::new(name) } {
            Ok(l) => l,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        let why = |e: libloading::Error| e.to_string();
        // SAFETY: symbols of the NVML C API, with their documented signatures.
        unsafe {
            let first = |names: &[&[u8]]| names.iter().find_map(|n| lib.get::<ProcList>(n).ok().map(|f| *f));
            let init = *lib.get::<unsafe extern "C" fn() -> Ret>(b"nvmlInit_v2\0").map_err(why)?;
            let l = Lib {
                count: *lib.get(b"nvmlDeviceGetCount_v2\0").map_err(why)?,
                handle: *lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").map_err(why)?,
                pci: *lib.get(b"nvmlDeviceGetPciInfo_v3\0").or_else(|_| lib.get(b"nvmlDeviceGetPciInfo_v2\0")).map_err(why)?,
                name: *lib.get(b"nvmlDeviceGetName\0").map_err(why)?,
                driver: *lib.get(b"nvmlSystemGetDriverVersion\0").map_err(why)?,
                memory: *lib.get(b"nvmlDeviceGetMemoryInfo\0").map_err(why)?,
                utilization: *lib.get(b"nvmlDeviceGetUtilizationRates\0").map_err(why)?,
                encoder: *lib.get(b"nvmlDeviceGetEncoderUtilization\0").map_err(why)?,
                decoder: *lib.get(b"nvmlDeviceGetDecoderUtilization\0").map_err(why)?,
                temperature: *lib.get(b"nvmlDeviceGetTemperature\0").map_err(why)?,
                power: *lib.get(b"nvmlDeviceGetPowerUsage\0").map_err(why)?,
                encoder_stats: lib.get(b"nvmlDeviceGetEncoderStats\0").ok().map(|f| *f),
                proc_util: lib.get(b"nvmlDeviceGetProcessUtilization\0").ok().map(|f| *f),
                compute_procs: first(&[b"nvmlDeviceGetComputeRunningProcesses_v3\0", b"nvmlDeviceGetComputeRunningProcesses_v2\0"]),
                graphics_procs: first(&[b"nvmlDeviceGetGraphicsRunningProcesses_v3\0", b"nvmlDeviceGetGraphicsRunningProcesses_v2\0"]),
                _lib: lib,
            };
            let r = init();
            if r != SUCCESS {
                return Err(format!("nvmlInit failed ({r})"));
            }
            return Ok(l);
        }
    }
    Err(last)
}

/// NVML ouverte ; None : absente ou en échec (réessayée au plus chaque minute).
fn lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Lib> = OnceLock::new();
    static TRIED: Mutex<Option<Instant>> = Mutex::new(None);
    if let Some(l) = LIB.get() {
        return Some(l);
    }
    let mut tried = TRIED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(l) = LIB.get() {
        return Some(l);
    }
    if tried.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return None;
    }
    let first = tried.is_none();
    *tried = Some(Instant::now());
    match load() {
        Ok(l) => {
            tracing::info!("NVML loaded: GPU load read without nvidia-smi");
            Some(LIB.get_or_init(|| l))
        }
        Err(e) => {
            if first {
                tracing::info!("NVML not available ({e}): nvidia-smi, spaced out");
            }
            None
        }
    }
}

/// Une chaîne de NVML (terminée par NUL).
fn text(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

fn devices(l: &Lib) -> Option<Vec<Device>> {
    let mut n: c_uint = 0;
    // SAFETY: plain NVML calls with valid out-pointers.
    unsafe {
        if (l.count)(&mut n) != SUCCESS {
            return None;
        }
        let mut out = Vec::new();
        for i in 0..n {
            let mut d: Device = std::ptr::null_mut();
            if (l.handle)(i, &mut d) != SUCCESS {
                return None;
            }
            out.push(d);
        }
        Some(out)
    }
}

/// Ce que `nvidia-smi --query-gpu` dirait de chaque GPU, sous les mêmes noms de champ et dans les
/// mêmes unités (Mio, %, °C, W). None : NVML n'est pas là (ou ne répond pas).
pub fn rows() -> Option<Vec<HashMap<&'static str, String>>> {
    let l = lib()?;
    let list = devices(l)?;
    let mut drv = [0 as c_char; 96];
    // SAFETY: the buffer outlives the call; its length is given.
    let driver = (unsafe { (l.driver)(drv.as_mut_ptr(), drv.len() as c_uint) } == SUCCESS).then(|| text(&drv));
    let mut out = Vec::new();
    for (i, d) in list.into_iter().enumerate() {
        let mut r: HashMap<&'static str, String> = HashMap::new();
        r.insert("index", i.to_string());
        // SAFETY: plain NVML calls on a live device handle, with valid out-pointers.
        unsafe {
            let mut pci: PciInfo = std::mem::zeroed();
            if (l.pci)(d, &mut pci) == SUCCESS {
                r.insert("pci.bus_id", text(&pci.bus_id));
            }
            let mut name = [0 as c_char; 96];
            if (l.name)(d, name.as_mut_ptr(), name.len() as c_uint) == SUCCESS {
                r.insert("name", text(&name));
            }
            if let Some(v) = &driver {
                r.insert("driver_version", v.clone());
            }
            let mut m = Memory::default();
            if (l.memory)(d, &mut m) == SUCCESS {
                r.insert("memory.total", (m.total / 1_048_576).to_string());
                r.insert("memory.used", (m.used / 1_048_576).to_string());
            }
            let mut u = Utilization::default();
            if (l.utilization)(d, &mut u) == SUCCESS {
                r.insert("utilization.gpu", u.gpu.to_string());
            }
            let (mut v, mut period) = (0, 0);
            if (l.encoder)(d, &mut v, &mut period) == SUCCESS {
                r.insert("utilization.encoder", v.to_string());
            }
            if (l.decoder)(d, &mut v, &mut period) == SUCCESS {
                r.insert("utilization.decoder", v.to_string());
            }
            // NVML_TEMPERATURE_GPU.
            if (l.temperature)(d, 0, &mut v) == SUCCESS {
                r.insert("temperature.gpu", v.to_string());
            }
            if (l.power)(d, &mut v) == SUCCESS {
                r.insert("power.draw", format!("{:.2}", v as f64 / 1000.0));
            }
            if let Some(f) = l.encoder_stats {
                let (mut sessions, mut fps, mut latency) = (0, 0, 0);
                if f(d, &mut sessions, &mut fps, &mut latency) == SUCCESS {
                    r.insert("encoder.stats.sessionCount", sessions.to_string());
                }
            }
        }
        out.push(r);
    }
    Some(out)
}

/// Les processus d'une liste NVML (calcul ou graphique) et leur mémoire.
fn running(d: Device, f: Option<ProcList>) -> Vec<ProcInfo> {
    let Some(f) = f else { return Vec::new() };
    // SAFETY: NVML fills at most `n` entries of the buffer, `n` its length.
    unsafe {
        let mut n: c_uint = 0;
        let r = f(d, &mut n, std::ptr::null_mut());
        if r == SUCCESS || n == 0 {
            return Vec::new();
        }
        if r != ERROR_INSUFFICIENT_SIZE {
            return Vec::new();
        }
        let mut buf = vec![ProcInfo::default(); n as usize + 8];
        let mut n = buf.len() as c_uint;
        if f(d, &mut n, buf.as_mut_ptr()) != SUCCESS {
            return Vec::new();
        }
        buf.truncate(n as usize);
        buf
    }
}

/// Les derniers échantillons vus de chaque GPU (NVML ne rend que les plus récents).
static SEEN: Mutex<Option<HashMap<u32, u64>>> = Mutex::new(None);

/// La charge de chaque processus, moyennée sur les échantillons depuis la dernière fois.
fn samples(l: &Lib, index: u32, d: Device) -> Vec<ProcSample> {
    let Some(f) = l.proc_util else { return Vec::new() };
    let since = SEEN.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(HashMap::new).get(&index).copied().unwrap_or(0);
    // SAFETY: NVML fills at most `n` entries of the buffer, `n` its length.
    let got = unsafe {
        let mut n: c_uint = 0;
        match f(d, std::ptr::null_mut(), &mut n, since) {
            ERROR_INSUFFICIENT_SIZE if n > 0 => {
                let mut buf = vec![ProcSample::default(); n as usize + 8];
                let mut n = buf.len() as c_uint;
                if f(d, buf.as_mut_ptr(), &mut n, since) == SUCCESS {
                    buf.truncate(n as usize);
                    buf
                } else {
                    Vec::new()
                }
            }
            // Rien depuis la dernière fois (ERROR_NOT_FOUND), ou pas su.
            _ => Vec::new(),
        }
    };
    if let Some(last) = got.iter().map(|s| s.time_stamp).max() {
        SEEN.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(HashMap::new).insert(index, last);
    }
    got
}

/// Ce que chaque processus prend de chaque GPU (par numéro de GPU), comme `nvidia-smi pmon -s um`.
/// None : NVML n'est pas là.
pub fn processes() -> Option<HashMap<u32, HashMap<u32, ProcUse>>> {
    let l = lib()?;
    let list = devices(l)?;
    let mut out: HashMap<u32, HashMap<u32, ProcUse>> = HashMap::new();
    for (i, d) in list.into_iter().enumerate() {
        let i = i as u32;
        let per = out.entry(i).or_default();
        for p in running(d, l.compute_procs).into_iter().chain(running(d, l.graphics_procs)) {
            let mem = if p.used_gpu_memory == NOT_AVAILABLE { 0 } else { p.used_gpu_memory };
            let e = per.entry(p.pid).or_default();
            // Un processus des deux listes : sa mémoire une fois.
            e.memory = e.memory.max(mem);
        }
        let mut sums: HashMap<u32, (ProcUse, u32)> = HashMap::new();
        for s in samples(l, i, d) {
            let (u, n) = sums.entry(s.pid).or_default();
            u.add(&ProcUse { gpu: s.sm_util as f32, encoder: s.enc_util as f32, decoder: s.dec_util as f32, memory: 0 });
            *n += 1;
        }
        for (pid, (u, n)) in sums {
            let n = n.max(1) as f32;
            let e = per.entry(pid).or_default();
            e.gpu = u.gpu / n;
            e.encoder = u.encoder / n;
            e.decoder = u.decoder / n;
        }
    }
    out.retain(|_, m| !m.is_empty());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_nvml() {
        assert_eq!(std::mem::size_of::<PciInfo>(), 68);
        assert_eq!(std::mem::size_of::<ProcSample>(), 32);
        assert_eq!(std::mem::size_of::<ProcInfo>(), 24);
        assert_eq!(std::mem::size_of::<Memory>(), 24);
    }

    #[test]
    fn strings_stop_at_nul() {
        let mut b = [0 as c_char; 8];
        for (i, c) in b"ab c ".iter().enumerate() {
            b[i] = *c as c_char;
        }
        assert_eq!(text(&b), "ab c");
    }
}
