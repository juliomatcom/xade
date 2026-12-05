//! What the machine can run: memory and the backend `llama-server` will use.
//! `detect_hardware` spawns short commands and reads files, so call it off the UI thread.

use std::process::Command;

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

/// Share of unified memory a GPU may wire on Apple Silicon.
const UNIFIED_GPU_PERCENT: u64 = 70;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccelBackend {
    Metal,
    Cuda,
    Vulkan,
    Cpu,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareInfo {
    /// One line for the UI, e.g. `Apple M5 Pro • 34 GB VRAM / 48 GB RAM (Metal)`.
    pub summary: String,
    /// What the GPU can hold; `None` without one.
    pub vram_bytes: Option<u64>,
    pub ram_bytes: u64,
    /// CPU and GPU share one pool (Apple Silicon), so VRAM is a slice of RAM, not extra memory.
    pub unified_memory: bool,
    pub backend: AccelBackend,
}

impl HardwareInfo {
    /// Apple Silicon: Metal over unified memory, 70% of it usable by the GPU.
    pub fn apple_silicon(brand: &str, ram_bytes: u64) -> Self {
        let vram = ram_bytes * UNIFIED_GPU_PERCENT / 100;
        Self {
            summary: format!(
                "{brand} • {} GB VRAM / {} GB RAM (Metal)",
                gb(vram),
                gb(ram_bytes)
            ),
            vram_bytes: Some(vram),
            ram_bytes,
            unified_memory: true,
            backend: AccelBackend::Metal,
        }
    }

    /// A discrete GPU with its own memory.
    pub fn discrete_gpu(
        name: &str,
        vram_bytes: u64,
        ram_bytes: u64,
        backend: AccelBackend,
    ) -> Self {
        let api = match backend {
            AccelBackend::Cuda => "CUDA",
            AccelBackend::Vulkan => "Vulkan",
            AccelBackend::Metal => "Metal",
            AccelBackend::Cpu => "CPU",
        };
        let summary = if ram_bytes > 0 {
            format!(
                "{name} • {} GB VRAM / {} GB RAM ({api})",
                gb(vram_bytes),
                gb(ram_bytes)
            )
        } else {
            format!("{name} • {} GB VRAM ({api})", gb(vram_bytes))
        };
        Self {
            summary,
            vram_bytes: Some(vram_bytes),
            ram_bytes,
            unified_memory: false,
            backend,
        }
    }

    /// No usable GPU: the model runs from RAM.
    pub fn cpu_only(label: &str, ram_bytes: u64) -> Self {
        Self {
            summary: format!("{label} • {} GB RAM (CPU)", gb(ram_bytes)),
            vram_bytes: None,
            ram_bytes,
            unified_memory: false,
            backend: AccelBackend::Cpu,
        }
    }
}

/// Whole GiB, rounded, as the "GB" people know their memory by.
fn gb(bytes: u64) -> u64 {
    (bytes + GIB / 2) / GIB
}

// ---- pure parsers -------------------------------------------------------------------------

/// `sysctl -n hw.memsize`: the byte count.
pub fn parse_sysctl_memsize(out: &str) -> Option<u64> {
    out.trim().parse().ok().filter(|b| *b > 0)
}

/// `sysctl -n machdep.cpu.brand_string`: the chip name.
pub fn parse_cpu_brand(out: &str) -> Option<String> {
    let brand = out.trim();
    (!brand.is_empty()).then(|| brand.to_string())
}

/// `/proc/meminfo`: `MemTotal` in bytes.
pub fn parse_meminfo(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let mut parts = line.split_whitespace().skip(1);
    let value: u64 = parts.next()?.parse().ok()?;
    let unit = match parts.next() {
        Some("kB") | Some("KB") | Some("kb") => 1024,
        Some("mB") | Some("MB") | Some("mb") => MIB,
        None => 1,
        Some(_) => return None,
    };
    value.checked_mul(unit).filter(|b| *b > 0)
}

/// One or more NVIDIA GPUs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub name: String,
    pub vram_bytes: u64,
}

/// `nvidia-smi --query-gpu=name,memory.total --format=csv,noheader,nounits` (memory in MiB). With
/// several GPUs the memory adds up, as `llama-server` splits a model across them.
pub fn parse_nvidia_smi(out: &str) -> Option<Gpu> {
    let mut first: Option<&str> = None;
    let mut count = 0u64;
    let mut total = 0u64;
    for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (name, mem) = line.rsplit_once(',')?;
        let mib: u64 = mem.trim().parse().ok()?;
        first.get_or_insert(name.trim());
        count += 1;
        total = total.checked_add(mib.checked_mul(MIB)?)?;
    }
    let name = first?;
    (total > 0).then(|| Gpu {
        name: if count > 1 {
            format!("{name} x{count}")
        } else {
            name.to_string()
        },
        vram_bytes: total,
    })
}

/// `/sys/class/drm/card*/device/mem_info_vram_total`: the byte count.
pub fn parse_amd_vram(text: &str) -> Option<u64> {
    text.trim().parse().ok().filter(|b| *b > 0)
}

// ---- probe --------------------------------------------------------------------------------

/// Runs a command and returns its stdout when it succeeded.
fn run(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flash from a GUI app.
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

#[cfg(any(target_os = "linux", windows))]
fn nvidia_gpu() -> Option<Gpu> {
    let out = run(
        "nvidia-smi",
        &[
            "--query-gpu=name,memory.total",
            "--format=csv,noheader,nounits",
        ],
    )?;
    parse_nvidia_smi(&out)
}

#[cfg(target_os = "macos")]
fn detect() -> HardwareInfo {
    let ram = run("sysctl", &["-n", "hw.memsize"])
        .and_then(|o| parse_sysctl_memsize(&o))
        .unwrap_or(0);
    let brand = run("sysctl", &["-n", "machdep.cpu.brand_string"])
        .and_then(|o| parse_cpu_brand(&o))
        .unwrap_or_else(|| "Mac".into());
    if brand.starts_with("Apple") || cfg!(target_arch = "aarch64") {
        HardwareInfo::apple_silicon(&brand, ram)
    } else {
        HardwareInfo::cpu_only(&brand, ram)
    }
}

#[cfg(target_os = "linux")]
fn detect() -> HardwareInfo {
    let ram = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| parse_meminfo(&t))
        .unwrap_or(0);
    if let Some(gpu) = nvidia_gpu() {
        return HardwareInfo::discrete_gpu(&gpu.name, gpu.vram_bytes, ram, AccelBackend::Cuda);
    }
    if let Some(vram) = amd_vram() {
        return HardwareInfo::discrete_gpu("AMD GPU", vram, ram, AccelBackend::Vulkan);
    }
    HardwareInfo::cpu_only(&format!("Linux {}", std::env::consts::ARCH), ram)
}

/// The largest AMD GPU memory the kernel reports.
#[cfg(target_os = "linux")]
fn amd_vram() -> Option<u64> {
    std::fs::read_dir("/sys/class/drm")
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|card| {
            let text =
                std::fs::read_to_string(card.path().join("device/mem_info_vram_total")).ok()?;
            parse_amd_vram(&text)
        })
        .max()
}

#[cfg(windows)]
fn detect() -> HardwareInfo {
    let ram = run(
        "powershell",
        &[
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
        ],
    )
    .and_then(|o| parse_sysctl_memsize(&o))
    .unwrap_or(0);
    match nvidia_gpu() {
        Some(gpu) => HardwareInfo::discrete_gpu(&gpu.name, gpu.vram_bytes, ram, AccelBackend::Cuda),
        None => HardwareInfo::cpu_only(&format!("Windows {}", std::env::consts::ARCH), ram),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn detect() -> HardwareInfo {
    HardwareInfo::cpu_only(std::env::consts::OS, 0)
}

/// The machine's memory and backend. Blocking: spawns `sysctl` / `nvidia-smi` and reads files.
pub fn detect_hardware() -> HardwareInfo {
    let info = detect();
    tracing::debug!(summary = %info.summary, "hardware detected");
    info
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn sysctl_output_parses() {
        assert_eq!(parse_sysctl_memsize("51539607552\n"), Some(48 * GIB));
        assert_eq!(parse_sysctl_memsize("0"), None);
        assert_eq!(parse_sysctl_memsize("sysctl: unknown oid"), None);
        assert_eq!(
            parse_cpu_brand("Apple M5 Pro\n").as_deref(),
            Some("Apple M5 Pro")
        );
        assert_eq!(parse_cpu_brand("  \n"), None);
    }

    #[test]
    fn meminfo_parses_total_in_bytes() {
        let text = "MemTotal:       16384000 kB\nMemFree:         1000 kB\n";
        assert_eq!(parse_meminfo(text), Some(16_384_000 * 1024));
        assert_eq!(parse_meminfo("MemFree: 1 kB\n"), None);
        assert_eq!(parse_meminfo("MemTotal: lots kB\n"), None);
        assert_eq!(parse_meminfo("MemTotal: 5 parsecs\n"), None);
    }

    #[test]
    fn nvidia_smi_parses_one_gpu_and_adds_several() {
        let one = "NVIDIA GeForce RTX 4090, 24564\n";
        assert_eq!(
            parse_nvidia_smi(one),
            Some(Gpu {
                name: "NVIDIA GeForce RTX 4090".into(),
                vram_bytes: 24564 * MIB
            })
        );
        let two = "NVIDIA RTX A6000, 49140\nNVIDIA RTX A6000, 49140\n";
        let gpu = parse_nvidia_smi(two).unwrap();
        assert_eq!(gpu.name, "NVIDIA RTX A6000 x2");
        assert_eq!(gpu.vram_bytes, 2 * 49140 * MIB);
        assert_eq!(parse_nvidia_smi(""), None);
        assert_eq!(parse_nvidia_smi("No devices were found\n"), None);
        assert_eq!(parse_nvidia_smi("GPU, [N/A]\n"), None);
    }

    #[test]
    fn amd_sysfs_parses() {
        assert_eq!(parse_amd_vram("17163091968\n"), Some(17_163_091_968));
        assert_eq!(parse_amd_vram(""), None);
        assert_eq!(parse_amd_vram("0\n"), None);
    }

    #[test]
    fn apple_silicon_gives_the_gpu_seventy_percent_of_ram() {
        let hw = HardwareInfo::apple_silicon("Apple M5 Pro", 48 * GIB);
        assert_eq!(hw.backend, AccelBackend::Metal);
        assert!(hw.unified_memory);
        assert_eq!(hw.ram_bytes, 48 * GIB);
        assert_eq!(hw.vram_bytes, Some(48 * GIB * 70 / 100));
        assert_eq!(hw.summary, "Apple M5 Pro • 34 GB VRAM / 48 GB RAM (Metal)");
    }

    #[test]
    fn gpu_and_cpu_summaries_name_the_backend() {
        let gpu = HardwareInfo::discrete_gpu("RTX 4090", 24 * GIB, 32 * GIB, AccelBackend::Cuda);
        assert_eq!(gpu.summary, "RTX 4090 • 24 GB VRAM / 32 GB RAM (CUDA)");
        assert!(!gpu.unified_memory);
        let cpu = HardwareInfo::cpu_only("Linux aarch64", 11 * GIB);
        assert_eq!(cpu.summary, "Linux aarch64 • 11 GB RAM (CPU)");
        assert_eq!(cpu.vram_bytes, None);
    }

    #[test]
    fn detection_reports_some_memory_here() {
        let hw = detect_hardware();
        assert!(!hw.summary.is_empty());
        assert!(hw.ram_bytes > 0, "{hw:?}");
    }
}
