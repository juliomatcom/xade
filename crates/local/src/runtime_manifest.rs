//! The pinned `llama-server` and `opencode` builds Xade Code installs, per platform. Every archive is
//! checked against its SHA-256 before it is unpacked.

use crate::hardware::{AccelBackend, HardwareInfo};
use crate::LocalError;

/// The pinned llama.cpp release.
pub const LLAMA_TAG: &str = "b13007";
/// The pinned OpenCode release (the tag is `v` + this).
pub const OPENCODE_VERSION: &str = "2.4.5";

const LLAMA_BASE: &str = "https://github.com/ggml-org/llama.cpp/releases/download/b13007";
const OPENCODE_BASE: &str = "https://github.com/anomalyco/opencode/releases/download/v2.4.5";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    TarGz,
    Zip,
}

/// One release asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetSpec {
    pub name: &'static str,
    pub sha256: &'static str,
    pub size_bytes: u64,
    pub kind: ArchiveKind,
}

const fn tar(name: &'static str, sha256: &'static str, size_bytes: u64) -> AssetSpec {
    AssetSpec {
        name,
        sha256,
        size_bytes,
        kind: ArchiveKind::TarGz,
    }
}

const fn zip(name: &'static str, sha256: &'static str, size_bytes: u64) -> AssetSpec {
    AssetSpec {
        name,
        sha256,
        size_bytes,
        kind: ArchiveKind::Zip,
    }
}

const LLAMA_MACOS_ARM64: AssetSpec = tar(
    "llama-b13007-bin-macos-arm64.tar.gz",
    "0b1f700ab0f40d4f147078c601a772503c4b70c02e93bff38b697917c6bbb60d",
    17_078_784,
);
const LLAMA_MACOS_X64: AssetSpec = tar(
    "llama-b13007-bin-macos-x64.tar.gz",
    "4134c6a57a80dedef50fb1f8e0dbd38f21253dd30b52dfe20ce272b29b78ff79",
    12_796_764,
);
const LLAMA_LINUX_X64_CPU: AssetSpec = tar(
    "llama-b13007-bin-ubuntu-x64.tar.gz",
    "c6b8e8aae5298804cb811eee195a4424464351ad2fa172eecf504a0da86fd7f1",
    23_787_952,
);
const LLAMA_LINUX_X64_VULKAN: AssetSpec = tar(
    "llama-b13007-bin-ubuntu-vulkan-x64.tar.gz",
    "4370a434692765106f6be3f57992286e4193bd868c282ee99e82a6b2c7275379",
    36_524_330,
);
const LLAMA_LINUX_ARM64_CPU: AssetSpec = tar(
    "llama-b13007-bin-ubuntu-arm64.tar.gz",
    "6bc06e67255e09cea266148697c9d5f653e03c369d42cc527f6146ac138f44a2",
    19_331_157,
);
const LLAMA_LINUX_ARM64_VULKAN: AssetSpec = tar(
    "llama-b13007-bin-ubuntu-vulkan-arm64.tar.gz",
    "200470bafc31450c5cca904b92ffb217d76b7078df30743e98a2e16a836d5a6c",
    29_317_665,
);
const LLAMA_WIN_X64_CPU: AssetSpec = zip(
    "llama-b13007-bin-win-cpu-x64.zip",
    "ccabb7900ef842f72679b64845596c9fe67f17e6a3881c820bee56c58991ad26",
    25_611_507,
);
const LLAMA_WIN_X64_VULKAN: AssetSpec = zip(
    "llama-b13007-bin-win-vulkan-x64.zip",
    "ee8d80dd6574c042df8693a0c2a4e872eae0fa4b11f7650fe1e3d6b8782d3db0",
    38_612_993,
);

const OPENCODE_MACOS_ARM64: AssetSpec = zip(
    "opencode-darwin-arm64.zip",
    "97077ee772f5ec5f6a5ab9c8365b1022c3fe83368f4aec83d38eb544dfb3400e",
    117_406_524,
);
const OPENCODE_MACOS_X64: AssetSpec = zip(
    "opencode-darwin-x64.zip",
    "22dd67fc7d02acae1e9d0a3241fc39212aad43357bfee97bd2344f8da2bf1c86",
    117_664_049,
);
const OPENCODE_LINUX_X64: AssetSpec = tar(
    "opencode-linux-x64.tar.gz",
    "51a439e5522d4dd05c2ac8e97cf3cfddeffdc3d4116f644acb901741d940fdff",
    133_365_866,
);
const OPENCODE_LINUX_ARM64: AssetSpec = tar(
    "opencode-linux-arm64.tar.gz",
    "d9728b00903624972871c9c19d5c66a1851f8499d532c93666acf5a465454a5e",
    131_209_032,
);
const OPENCODE_WIN_X64: AssetSpec = zip(
    "opencode-windows-x64.zip",
    "81c16317fe4edc8cdc550219b059cf57baa585bbf63c0233700add9eefe04c20",
    134_846_213,
);

/// Every pinned asset, for the checksum test.
#[cfg(test)]
const ALL: [AssetSpec; 13] = [
    LLAMA_MACOS_ARM64,
    LLAMA_MACOS_X64,
    LLAMA_LINUX_X64_CPU,
    LLAMA_LINUX_X64_VULKAN,
    LLAMA_LINUX_ARM64_CPU,
    LLAMA_LINUX_ARM64_VULKAN,
    LLAMA_WIN_X64_CPU,
    LLAMA_WIN_X64_VULKAN,
    OPENCODE_MACOS_ARM64,
    OPENCODE_MACOS_X64,
    OPENCODE_LINUX_X64,
    OPENCODE_LINUX_ARM64,
    OPENCODE_WIN_X64,
];

fn unsupported(os: &str, arch: &str) -> LocalError {
    LocalError::UnsupportedPlatform(format!("{os} {arch}"))
}

/// The `llama-server` archive for a platform; `gpu` picks the Vulkan build where there is one.
pub fn llama_asset_for(os: &str, arch: &str, gpu: bool) -> Result<AssetSpec, LocalError> {
    match (os, arch, gpu) {
        // Metal is in the one macOS build per arch (the Intel build runs on the CPU).
        ("macos", "aarch64", _) => Ok(LLAMA_MACOS_ARM64),
        ("macos", "x86_64", _) => Ok(LLAMA_MACOS_X64),
        ("linux", "x86_64", false) => Ok(LLAMA_LINUX_X64_CPU),
        ("linux", "x86_64", true) => Ok(LLAMA_LINUX_X64_VULKAN),
        ("linux", "aarch64", false) => Ok(LLAMA_LINUX_ARM64_CPU),
        ("linux", "aarch64", true) => Ok(LLAMA_LINUX_ARM64_VULKAN),
        ("windows", "x86_64", false) => Ok(LLAMA_WIN_X64_CPU),
        ("windows", "x86_64", true) => Ok(LLAMA_WIN_X64_VULKAN),
        _ => Err(unsupported(os, arch)),
    }
}

/// The `llama-server` archive for this machine: Vulkan when it has a GPU, else CPU.
pub fn llama_asset(hw: &HardwareInfo) -> Result<AssetSpec, LocalError> {
    llama_asset_for(
        std::env::consts::OS,
        std::env::consts::ARCH,
        hw.backend != AccelBackend::Cpu,
    )
}

pub fn opencode_asset_for(os: &str, arch: &str) -> Result<AssetSpec, LocalError> {
    match (os, arch) {
        ("macos", "aarch64") => Ok(OPENCODE_MACOS_ARM64),
        ("macos", "x86_64") => Ok(OPENCODE_MACOS_X64),
        ("linux", "x86_64") => Ok(OPENCODE_LINUX_X64),
        ("linux", "aarch64") => Ok(OPENCODE_LINUX_ARM64),
        ("windows", "x86_64") => Ok(OPENCODE_WIN_X64),
        _ => Err(unsupported(os, arch)),
    }
}

pub fn opencode_asset() -> Result<AssetSpec, LocalError> {
    opencode_asset_for(std::env::consts::OS, std::env::consts::ARCH)
}

pub fn llama_url(asset: &AssetSpec) -> String {
    format!("{LLAMA_BASE}/{}", asset.name)
}

pub fn opencode_url(asset: &AssetSpec) -> String {
    format!("{OPENCODE_BASE}/{}", asset.name)
}

/// A program's file name on this OS.
pub fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_checksum_is_64_lowercase_hex_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for asset in ALL {
            assert_eq!(asset.sha256.len(), 64, "{}", asset.name);
            assert!(
                asset
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{}",
                asset.name
            );
            assert!(seen.insert(asset.sha256), "{} repeats a hash", asset.name);
            assert!(asset.size_bytes > 0);
        }
        assert_eq!(seen.len(), 13);
    }

    #[test]
    fn the_supported_platforms_pick_cpu_or_vulkan() {
        let cpu = |os, arch| llama_asset_for(os, arch, false).unwrap().name;
        let gpu = |os, arch| llama_asset_for(os, arch, true).unwrap().name;
        assert_eq!(cpu("macos", "aarch64"), gpu("macos", "aarch64"));
        assert_eq!(cpu("macos", "x86_64"), "llama-b13007-bin-macos-x64.tar.gz");
        assert_eq!(cpu("macos", "x86_64"), gpu("macos", "x86_64"));
        assert_eq!(
            opencode_asset_for("macos", "x86_64").unwrap().name,
            "opencode-darwin-x64.zip"
        );
        assert_eq!(cpu("linux", "x86_64"), "llama-b13007-bin-ubuntu-x64.tar.gz");
        assert_eq!(
            gpu("linux", "x86_64"),
            "llama-b13007-bin-ubuntu-vulkan-x64.tar.gz"
        );
        assert_eq!(
            gpu("linux", "aarch64"),
            "llama-b13007-bin-ubuntu-vulkan-arm64.tar.gz"
        );
        assert_eq!(cpu("windows", "x86_64"), "llama-b13007-bin-win-cpu-x64.zip");
        assert_eq!(
            gpu("windows", "x86_64"),
            "llama-b13007-bin-win-vulkan-x64.zip"
        );
        assert_eq!(
            llama_asset_for("windows", "x86_64", true).unwrap().kind,
            ArchiveKind::Zip
        );
    }

    #[test]
    fn other_platforms_are_unsupported() {
        for (os, arch) in [
            ("windows", "aarch64"),
            ("freebsd", "x86_64"),
        ] {
            assert!(matches!(
                llama_asset_for(os, arch, false),
                Err(LocalError::UnsupportedPlatform(_))
            ));
            assert!(matches!(
                opencode_asset_for(os, arch),
                Err(LocalError::UnsupportedPlatform(_))
            ));
        }
    }

    #[test]
    fn urls_point_at_the_pinned_releases() {
        let llama = llama_asset_for("macos", "aarch64", true).unwrap();
        assert_eq!(
            llama_url(&llama),
            "https://github.com/ggml-org/llama.cpp/releases/download/b13007/llama-b13007-bin-macos-arm64.tar.gz"
        );
        let opencode = opencode_asset_for("linux", "x86_64").unwrap();
        assert_eq!(
            opencode_url(&opencode),
            "https://github.com/anomalyco/opencode/releases/download/v2.4.5/opencode-linux-x64.tar.gz"
        );
        assert!(LLAMA_TAG == "b13007" && OPENCODE_VERSION == "2.4.5");
    }
}
