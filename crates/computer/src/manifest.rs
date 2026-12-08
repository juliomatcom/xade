//! The pinned `cua-driver` release (`trycua/cua`, MIT). Every archive is checked against its
//! SHA-256 before it is unpacked; the macOS app also against its code signature. A version bump
//! re-records `fixtures/`.

pub const VERSION: &str = "0.52.0";

const BASE: &str = "https://github.com/trycua/cua/releases/download/cua-driver-rs-v0.52.0";

/// The macOS app's identity: exact matches only.
pub(crate) const BUNDLE_ID: &str = "com.trycua.driver";
/// `YCK386LBJ7` signs this release (Cua AI, Inc.); `4YEC26S9KF` signed earlier ones.
pub(crate) const TEAM_IDS: [&str; 2] = ["YCK386LBJ7", "4YEC26S9KF"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Archive {
    TarGz,
    Zip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Asset {
    pub name: &'static str,
    pub sha256: &'static str,
    pub size_bytes: u64,
    pub kind: Archive,
    /// The folder inside the archive that holds everything, if any.
    pub root: Option<&'static str>,
}

impl Asset {
    pub fn url(&self) -> String {
        format!("{BASE}/{}", self.name)
    }
}

const MACOS: Asset = Asset {
    name: "cua-driver-rs-0.52.0-darwin-universal.tar.gz",
    sha256: "19e5e652db83cc0324e7a3898ee875b87b265ad7e1c09fd862ef78869480f61d",
    size_bytes: 69_444_196,
    kind: Archive::TarGz,
    root: Some("cua-driver-rs-0.52.0-darwin-universal"),
};
const LINUX_ARM64: Asset = Asset {
    name: "cua-driver-rs-0.52.0-linux-arm64-binary.tar.gz",
    sha256: "5c7d0a36c0e368fb2847f226ca1435c60bfb79ac3968d9b08a94d82c97da880a",
    size_bytes: 27_947_119,
    kind: Archive::TarGz,
    root: None,
};
const LINUX_X64: Asset = Asset {
    name: "cua-driver-rs-0.52.0-linux-x86_64-binary.tar.gz",
    sha256: "55c99ec4177170b1a440a5efd41e55bacae1e9fe257c96dcd9e5b81ef9085036",
    size_bytes: 30_050_882,
    kind: Archive::TarGz,
    root: None,
};
const WINDOWS_ARM64: Asset = Asset {
    name: "cua-driver-rs-0.52.0-windows-arm64-binary.zip",
    sha256: "73e0a7daae34b81a15aa16d3827cb44b975254130906f99dfcd49ea4c518d40c",
    size_bytes: 30_205_278,
    kind: Archive::Zip,
    root: None,
};
const WINDOWS_X64: Asset = Asset {
    name: "cua-driver-rs-0.52.0-windows-x86_64-binary.zip",
    sha256: "788178cbdcce4de0121f6d04ef6cb5e9d512503371e60a70563aa6f69cdd50af",
    size_bytes: 32_339_205,
    kind: Archive::Zip,
    root: None,
};

pub(crate) fn asset_for(os: &str, arch: &str) -> Option<Asset> {
    match (os, arch) {
        ("macos", "aarch64" | "x86_64") => Some(MACOS),
        ("linux", "aarch64") => Some(LINUX_ARM64),
        ("linux", "x86_64") => Some(LINUX_X64),
        ("windows", "aarch64") => Some(WINDOWS_ARM64),
        ("windows", "x86_64") => Some(WINDOWS_X64),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn all_six_targets_have_a_pinned_asset_from_this_version() {
        let mut hashes = std::collections::HashSet::new();
        for os in ["macos", "linux", "windows"] {
            for arch in ["aarch64", "x86_64"] {
                let asset = asset_for(os, arch).unwrap();
                assert!(asset.name.contains(VERSION), "{}", asset.name);
                assert!(asset.url().contains(&format!("cua-driver-rs-v{VERSION}/")));
                assert_eq!(asset.sha256.len(), 64);
                assert!(asset.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
                hashes.insert(asset.sha256);
            }
        }
        // macOS is one universal build.
        assert_eq!(hashes.len(), 5);
        assert!(asset_for("freebsd", "x86_64").is_none());
    }
}
