//! System information the launcher reports when "Share hardware info" is on.
//!
//! Exactly these fields and nothing else: OS name/version/build, CPU model and
//! core/thread counts, RAM, GPU models with VRAM and driver version, display
//! resolutions, free space on the install drive and the launcher version.
//! No serial numbers, MAC addresses, user or computer names, or file paths.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Os {
    pub name: String,
    pub version: String,
    pub build: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Cpu {
    pub model: String,
    pub cores: u32,
    pub threads: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Gpu {
    pub name: String,
    pub vram_mb: u64,
    pub driver: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Display {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub refresh_hz: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HardwareReport {
    pub os: Os,
    pub cpu: Cpu,
    pub ram_mb: u64,
    pub gpus: Vec<Gpu>,
    pub displays: Vec<Display>,
    pub install_drive_free_mb: Option<u64>,
    pub launcher_version: String,
}

impl HardwareReport {
    /// Short, non-identifying label for the device list ("Windows 11 Pro · NVIDIA GeForce RTX 3070").
    pub fn label(&self) -> String {
        let gpu = self
            .gpus
            .iter()
            .max_by_key(|g| g.vram_mb)
            .map(|g| g.name.clone())
            .unwrap_or_default();
        [self.os.name.clone(), gpu]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Stable hash of everything except free disk space (which changes constantly),
    /// used to decide whether the report changed.
    pub fn fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut copy = self.clone();
        copy.install_drive_free_mb = copy.install_drive_free_mb.map(|mb| mb / (50 * 1024));
        let bytes = serde_json::to_vec(&copy).unwrap_or_default();
        format!("{:x}", Sha256::digest(&bytes))
    }
}

#[cfg(windows)]
fn reg_str(key: &winreg::RegKey, name: &str) -> String {
    key.get_value::<String, _>(name)
        .unwrap_or_default()
        .trim()
        .to_string()
}

#[cfg(windows)]
pub fn os_info() -> Os {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let hklm = winreg::RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(k) = hklm.open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion") else {
        return Os {
            name: "Windows".into(),
            version: String::new(),
            build: String::new(),
        };
    };
    let mut name = reg_str(&k, "ProductName");
    let build = reg_str(&k, "CurrentBuildNumber");
    let ubr: u32 = k.get_value("UBR").unwrap_or(0);
    // Windows 11 still reports "Windows 10" in ProductName; build 22000+ is 11.
    if build.parse::<u32>().unwrap_or(0) >= 22000 {
        name = name.replace("Windows 10", "Windows 11");
    }
    Os {
        name,
        version: reg_str(&k, "DisplayVersion"),
        build: if ubr > 0 {
            format!("{build}.{ubr}")
        } else {
            build
        },
    }
}

#[cfg(windows)]
fn cpu_info() -> Cpu {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let model = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0")
        .map(|k| reg_str(&k, "ProcessorNameString"))
        .unwrap_or_default();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(0);
    Cpu {
        model: model.split_whitespace().collect::<Vec<_>>().join(" "),
        cores: physical_cores().unwrap_or(threads),
        threads,
    }
}

#[cfg(windows)]
fn physical_cores() -> Option<u32> {
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformation, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
    };
    let mut len = 0u32;
    unsafe {
        let _ = GetLogicalProcessorInformation(None, &mut len);
    }
    let size = std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>() as u32;
    if len == 0 || size == 0 {
        return None;
    }
    let mut buf = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); (len / size) as usize + 1];
    unsafe { GetLogicalProcessorInformation(Some(buf.as_mut_ptr()), &mut len).ok()? };
    let n = buf
        .iter()
        .take((len / size) as usize)
        .filter(|i| i.Relationship == RelationProcessorCore)
        .count() as u32;
    (n > 0).then_some(n)
}

#[cfg(windows)]
fn ram_mb() -> u64 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            return m.ullTotalPhys / (1024 * 1024);
        }
    }
    0
}

#[cfg(windows)]
fn gpus() -> Vec<Gpu> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIDevice, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    let mut out: Vec<Gpu> = Vec::new();
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return out;
    };
    let mut i = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(i) } {
        i += 1;
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue; // Microsoft Basic Render Driver
        }
        let end = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end])
            .trim()
            .to_string();
        let driver = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
            .map(|v| {
                let v = v as u64;
                format!(
                    "{}.{}.{}.{}",
                    (v >> 48) & 0xffff,
                    (v >> 32) & 0xffff,
                    (v >> 16) & 0xffff,
                    v & 0xffff
                )
            })
            .unwrap_or_default();
        let vram_mb = desc.DedicatedVideoMemory as u64 / (1024 * 1024);
        if !name.is_empty() && !out.iter().any(|g| g.name == name && g.vram_mb == vram_mb) {
            out.push(Gpu {
                name,
                vram_mb,
                driver,
            });
        }
    }
    out
}

/// Collect the report. `displays` come from the window system (Tauri monitors).
pub fn collect(
    displays: Vec<Display>,
    install_dir: &std::path::Path,
    launcher_version: &str,
) -> HardwareReport {
    HardwareReport {
        os: os_info(),
        cpu: cpu_info(),
        ram_mb: ram_mb(),
        gpus: gpus(),
        displays,
        install_drive_free_mb: zirtola_core::install::available_space(install_dir)
            .ok()
            .map(|b| b / (1024 * 1024)),
        launcher_version: launcher_version.to_string(),
    }
}

#[cfg(windows)]
/// SMBIOS system UUID (type 1 table), read with GetSystemFirmwareTable.
fn smbios_uuid() -> Option<[u8; 16]> {
    use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, FIRMWARE_TABLE_PROVIDER};
    let rsmb = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));
    let size = unsafe { GetSystemFirmwareTable(rsmb, 0, None) };
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let got = unsafe { GetSystemFirmwareTable(rsmb, 0, Some(&mut buf)) };
    if got == 0 || got as usize > buf.len() || buf.len() < 8 {
        return None;
    }
    // RawSMBIOSData header: 4 bytes of versions, u32 length, then the tables.
    let len = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
    let data = &buf[8..(8 + len).min(buf.len())];
    let mut i = 0usize;
    while i + 4 <= data.len() {
        let ty = data[i];
        let hlen = data[i + 1] as usize;
        if hlen < 4 || i + hlen > data.len() {
            break;
        }
        if ty == 1 && hlen >= 0x19 {
            let mut uuid = [0u8; 16];
            uuid.copy_from_slice(&data[i + 8..i + 24]);
            let blank = uuid.iter().all(|&b| b == 0) || uuid.iter().all(|&b| b == 0xff);
            // A UUID some boards ship with for every unit.
            let generic = uuid == [0x03, 0, 0x02, 0, 0x04, 0, 0x05, 0, 0x00, 0x06, 0x00, 0x07, 0x00, 0x08, 0x00, 0x09];
            return (!blank && !generic).then_some(uuid);
        }
        if ty == 127 {
            break;
        }
        // Skip the formatted area and the string set (ends with two NULs).
        let mut j = i + hlen;
        while j + 1 < data.len() && !(data[j] == 0 && data[j + 1] == 0) {
            j += 1;
        }
        i = j + 2;
    }
    None
}

#[cfg(windows)]
fn machine_guid() -> Option<String> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags("SOFTWARE\\Microsoft\\Cryptography", KEY_READ | KEY_WOW64_64KEY)
        .ok()
        .and_then(|k| k.get_value::<String, _>("MachineGuid").ok())
        .filter(|g| g.len() >= 16)
}

#[cfg(windows)]
/// Stable, non-reversible device id for licence activations.
pub fn stable_device_id() -> Option<String> {
    use sha2::{Digest, Sha256};
    let basis = if let Some(u) = smbios_uuid() {
        format!("smbios:{}", u.iter().map(|b| format!("{b:02x}")).collect::<String>())
    } else {
        format!("machineguid:{}", machine_guid()?.to_ascii_lowercase())
    };
    let digest = Sha256::digest(format!("zirtola-device-v2|{basis}").as_bytes());
    Some(zirtola_core::b64::encode_url(&digest))
}

// ---------------------------------------------------------------- Linux

/// `/etc/os-release`: `PRETTY_NAME` ("Ubuntu 24.04.1 LTS"), `VERSION_ID`, and the kernel release as the build.
#[cfg(not(windows))]
pub fn os_info() -> Os {
    let rel = std::fs::read_to_string("/etc/os-release")
        .or_else(|_| std::fs::read_to_string("/usr/lib/os-release"))
        .unwrap_or_default();
    let field = |k: &str| {
        rel.lines()
            .find_map(|l| l.strip_prefix(k).and_then(|v| v.strip_prefix('=')))
            .map(|v| v.trim().trim_matches('"').to_string())
            .unwrap_or_default()
    };
    let name = Some(field("PRETTY_NAME")).filter(|s| !s.is_empty()).unwrap_or_else(|| field("NAME"));
    Os {
        name: if name.is_empty() { "Linux".into() } else { name },
        version: field("VERSION_ID"),
        build: std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string(),
    }
}

/// `/proc/cpuinfo`: the model name, and physical cores as distinct (physical id, core id) pairs.
#[cfg(not(windows))]
fn cpu_info() -> Cpu {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    parse_cpuinfo(&info, std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(0))
}

#[cfg(any(not(windows), test))]
fn parse_cpuinfo(info: &str, threads: u32) -> Cpu {
    let val = |l: &str| l.split_once(':').map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    let model = info.lines().find(|l| l.starts_with("model name")).map(val).unwrap_or_default();
    let mut cores = std::collections::HashSet::new();
    let (mut phys, mut core) = (String::new(), String::new());
    for l in info.lines().chain(std::iter::once("")) {
        if l.starts_with("physical id") {
            phys = val(l);
        } else if l.starts_with("core id") {
            core = val(l);
        } else if l.trim().is_empty() {
            if !core.is_empty() {
                cores.insert((std::mem::take(&mut phys), std::mem::take(&mut core)));
            }
        }
    }
    Cpu {
        model: model.split_whitespace().collect::<Vec<_>>().join(" "),
        cores: if cores.is_empty() { threads } else { cores.len() as u32 },
        threads,
    }
}

/// `MemTotal` from `/proc/meminfo`.
#[cfg(not(windows))]
fn ram_mb() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| {
            m.lines()
                .find_map(|l| l.strip_prefix("MemTotal:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        })
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

/// Display adapters from `/sys/class/drm/card*/device`: the name from `lspci` when it is installed (else the
/// vendor and PCI id), VRAM where the driver reports it (amdgpu), and the kernel driver with its version. Never
/// fails: what can't be read stays empty.
#[cfg(not(windows))]
fn gpus() -> Vec<Gpu> {
    let mut out: Vec<Gpu> = Vec::new();
    let Ok(cards) = std::fs::read_dir("/sys/class/drm") else { return out };
    let mut devs: Vec<std::path::PathBuf> = cards
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with("card") && n[4..].chars().all(|c| c.is_ascii_digit())
        })
        .map(|e| e.path().join("device"))
        .collect();
    devs.sort();
    let lspci = std::process::Command::new("lspci")
        .args(["-mm", "-nn"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default();
    for dev in devs {
        let vendor = read(dev.join("vendor")).trim_start_matches("0x").to_ascii_lowercase();
        let device = read(dev.join("device")).trim_start_matches("0x").to_ascii_lowercase();
        if vendor.is_empty() {
            continue;
        }
        let slot = std::fs::canonicalize(&dev)
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_default();
        let name = lspci_name(&lspci, &slot).unwrap_or_else(|| {
            let v = match vendor.as_str() {
                "10de" => "NVIDIA",
                "1002" => "AMD",
                "8086" => "Intel",
                _ => "GPU",
            };
            format!("{v} [{vendor}:{device}]")
        });
        let vram_mb = read(dev.join("mem_info_vram_total")).parse::<u64>().unwrap_or(0) / (1024 * 1024);
        let driver_name = std::fs::read_link(dev.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_default();
        let driver_ver = if driver_name.is_empty() { String::new() } else { read(std::path::PathBuf::from(format!("/sys/module/{driver_name}/version"))) };
        let driver = [driver_name, driver_ver].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        if !out.iter().any(|g| g.name == name && g.vram_mb == vram_mb) {
            out.push(Gpu { name, vram_mb, driver });
        }
    }
    out
}

/// The device name `lspci -mm -nn` gives for a PCI slot (`0000:01:00.0` in sysfs, `01:00.0` in lspci):
/// `01:00.0 "VGA compatible controller [0300]" "NVIDIA Corporation [10de]" "GA104 [GeForce RTX 3070] [2484]" ...`
/// becomes `NVIDIA Corporation GA104 [GeForce RTX 3070]`.
#[cfg(any(not(windows), test))]
fn lspci_name(lspci: &str, slot: &str) -> Option<String> {
    let short = slot.split_once(':').map(|(dom, rest)| if dom.len() == 4 { rest } else { slot }).unwrap_or(slot);
    if short.is_empty() {
        return None;
    }
    let line = lspci.lines().find(|l| l.starts_with(short) || l.starts_with(slot))?;
    let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
    let strip_id = |s: &str| {
        let s = s.trim();
        match s.rfind(" [") {
            Some(i) if s.ends_with(']') && s[i + 2..s.len() - 1].chars().all(|c| c.is_ascii_hexdigit()) => s[..i].to_string(),
            _ => s.to_string(),
        }
    };
    let vendor = strip_id(quoted.get(1)?);
    let device = strip_id(quoted.get(2)?);
    Some(format!("{vendor} {device}").trim().to_string()).filter(|s| !s.is_empty())
}

/// Stable, non-reversible device id for licence activations: the systemd/D-Bus machine id (the readable stand-in
/// for Windows' MachineGuid; the SMBIOS UUID is root-only on Linux).
#[cfg(not(windows))]
pub fn stable_device_id() -> Option<String> {
    use sha2::{Digest, Sha256};
    let id = ["/etc/machine-id", "/var/lib/dbus/machine-id"]
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .map(|s| s.trim().to_ascii_lowercase())
        .find(|s| s.len() >= 16)?;
    let digest = Sha256::digest(format!("zirtola-device-v2|machineid:{id}").as_bytes());
    Some(zirtola_core::b64::encode_url(&digest))
}

#[cfg(test)]
mod tests {
    #[test]
    fn lspci_and_cpuinfo_are_read() {
        let lspci = "00:02.0 \"VGA compatible controller [0300]\" \"Intel Corporation [8086]\" \"UHD Graphics 630 [3e92]\" -r02 \"Dell [1028]\" \"Device [085c]\"\n\
                     01:00.0 \"VGA compatible controller [0300]\" \"NVIDIA Corporation [10de]\" \"GA104 [GeForce RTX 3070] [2484]\" -ra1 \"\" \"\"";
        assert_eq!(super::lspci_name(lspci, "0000:01:00.0").as_deref(), Some("NVIDIA Corporation GA104 [GeForce RTX 3070]"));
        assert_eq!(super::lspci_name(lspci, "0000:00:02.0").as_deref(), Some("Intel Corporation UHD Graphics 630"));
        assert_eq!(super::lspci_name(lspci, "0000:02:00.0"), None);
        let info = "processor\t: 0\nmodel name\t: AMD Ryzen 7  5800X 8-Core Processor\nphysical id\t: 0\ncore id\t\t: 0\n\n\
                    processor\t: 1\nmodel name\t: AMD Ryzen 7  5800X 8-Core Processor\nphysical id\t: 0\ncore id\t\t: 0\n\n\
                    processor\t: 2\nmodel name\t: AMD Ryzen 7  5800X 8-Core Processor\nphysical id\t: 0\ncore id\t\t: 1\n";
        let c = super::parse_cpuinfo(info, 3);
        assert_eq!(c.model, "AMD Ryzen 7 5800X 8-Core Processor");
        assert_eq!((c.cores, c.threads), (2, 3));
    }

    #[test]
    fn device_id_is_stable_and_opaque() {
        // Same machine: same id every time (reinstalling the launcher reads the
        // same hardware ids), and it is a 32-byte hash, not the raw UUID.
        let a = super::stable_device_id().expect("a hardware id on this PC");
        let b = super::stable_device_id().unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 43);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }
}
