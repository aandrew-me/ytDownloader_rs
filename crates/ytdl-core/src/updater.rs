//! Rust release discovery and verification of cargo-packager update assets.

use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

pub const RELEASES: &str = "https://github.com/aandrew-me/ytdownloader_rs/releases";
const RELEASE_API: &str =
    "https://api.github.com/repos/aandrew-me/ytdownloader_rs/releases?per_page=50";
const MANIFEST: &str = "updater.json";
const SIGNATURE: &str = "updater.json.sig";
const PAYLOAD: &str = "payload";
const MAX_METADATA: u64 = 4 * 1024 * 1024;
const MAX_PAYLOAD: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    pub notes: Option<String>,
    manifest_available: bool,
}

impl Release {
    pub fn url(&self) -> String {
        format!("{RELEASES}/tag/v{}", self.version)
    }

    fn asset_url(&self, name: &str) -> String {
        format!("{RELEASES}/download/v{}/{name}", self.version)
    }
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    platforms: std::collections::BTreeMap<String, Asset>,
}

#[derive(Clone, Debug, Deserialize)]
struct Asset {
    name: String,
    size: u64,
    sha256: String,
}

#[derive(Clone, Debug)]
pub struct Offer {
    pub release: Release,
    package: Option<Package>,
}

#[derive(Clone, Debug)]
struct Package {
    manifest: Vec<u8>,
    signature: Vec<u8>,
    asset: Asset,
}

impl Offer {
    pub fn can_install(&self) -> bool {
        self.package.is_some()
    }
}

/// Discovers the newest eligible release. Unpackaged installs and releases from before the
/// updater was introduced can still show their release page.
pub fn check(
    current: &str,
    beta: bool,
    target: Option<&str>,
    public_key: Option<&str>,
    proxy: Option<&str>,
) -> Result<Option<Offer>, String> {
    let current = Version::parse(current).map_err(|e| e.to_string())?;
    let data = fetch(RELEASE_API, proxy, MAX_METADATA)?;
    let releases =
        serde_json::from_slice(&data).map_err(|e| format!("Invalid release list: {e}"))?;
    let Some(release) = newest_release(releases, &current, beta) else {
        return Ok(None);
    };
    let package = match (target, public_key, release.manifest_available) {
        (Some(target), Some(key), true) => {
            let manifest = fetch(&release.asset_url(MANIFEST), proxy, MAX_METADATA)?;
            let signature = fetch(&release.asset_url(SIGNATURE), proxy, MAX_METADATA)?;
            let (version, asset) = verified_manifest(&manifest, &signature, key, target)?;
            if version != release.version {
                return Err("Update manifest does not match the release version".into());
            }
            Some(Package {
                manifest,
                signature,
                asset,
            })
        }
        _ => None,
    };
    Ok(Some(Offer { release, package }))
}

fn newest_release(releases: Vec<GitHubRelease>, current: &Version, beta: bool) -> Option<Release> {
    releases
        .into_iter()
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
            if release.draft
                || (!beta && (release.prerelease || !version.pre.is_empty()))
                || !version.cmp_precedence(current).is_gt()
            {
                return None;
            }
            let manifest_available = [MANIFEST, SIGNATURE]
                .iter()
                .all(|name| release.assets.iter().any(|asset| asset.name == *name));
            Some(Release {
                version,
                notes: release.body,
                manifest_available,
            })
        })
        .max_by(|a, b| a.version.cmp_precedence(&b.version))
}

fn verified_manifest(
    manifest: &[u8],
    signature: &[u8],
    public_key: &str,
    target: &str,
) -> Result<(Version, Asset), String> {
    let decode = |bytes: &[u8]| -> Result<String, String> {
        let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
        let decoded = STANDARD.decode(text.trim()).map_err(|e| e.to_string())?;
        String::from_utf8(decoded).map_err(|e| e.to_string())
    };
    let key = PublicKey::decode(&decode(public_key.as_bytes())?).map_err(|e| e.to_string())?;
    let signature = Signature::decode(&decode(signature)?).map_err(|e| e.to_string())?;
    key.verify(manifest, &signature, false)
        .map_err(|e| format!("Invalid update manifest signature: {e}"))?;
    let mut manifest: Manifest = serde_json::from_slice(manifest).map_err(|e| e.to_string())?;
    let version = Version::parse(&manifest.version).map_err(|e| e.to_string())?;
    let asset = manifest
        .platforms
        .remove(target)
        .ok_or_else(|| format!("No update package for {target}"))?;
    if asset.size == 0
        || asset.size > MAX_PAYLOAD
        || asset.sha256.len() != 64
        || !asset.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || !asset
            .name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !asset
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
    {
        return Err("Invalid update asset metadata".into());
    }
    Ok((version, asset))
}

/// Stages the update privately so a separate process can apply it after the UI exits.
pub fn download(
    offer: &Offer,
    proxy: Option<&str>,
    progress: impl FnMut(u8),
) -> Result<TempDir, String> {
    let package = offer.package.as_ref().ok_or("No installable update")?;
    let dir = tempfile::Builder::new()
        .prefix("ytdl-update-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let path = dir.path();
    let mut file = std::fs::File::create(path.join(PAYLOAD)).map_err(|e| e.to_string())?;
    let hash = transfer(
        &offer.release.asset_url(&package.asset.name),
        proxy,
        package.asset.size,
        &mut file,
        progress,
    )?;
    if hash != package.asset.sha256.to_ascii_lowercase() {
        return Err("Update did not match the signed checksum".into());
    }
    std::fs::write(path.join(MANIFEST), &package.manifest).map_err(|e| e.to_string())?;
    std::fs::write(path.join(SIGNATURE), &package.signature).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Rechecks the signed version, target and bytes in the installer process before use.
pub fn load_staged(
    dir: &Path,
    current: &str,
    target: &str,
    public_key: &str,
) -> Result<Vec<u8>, String> {
    fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > limit {
            return Err("Update data exceeded its expected size".into());
        }
        Ok(bytes)
    }
    let manifest = read(&dir.join(MANIFEST), MAX_METADATA)?;
    let signature = read(&dir.join(SIGNATURE), MAX_METADATA)?;
    let (version, asset) = verified_manifest(&manifest, &signature, public_key, target)?;
    let current = Version::parse(current).map_err(|e| e.to_string())?;
    if !version.cmp_precedence(&current).is_gt() {
        return Err("The update must be newer than the running version".into());
    }
    let bytes = read(&dir.join(PAYLOAD), asset.size)?;
    if bytes.len() as u64 != asset.size
        || format!("{:x}", Sha256::digest(&bytes)) != asset.sha256.to_ascii_lowercase()
    {
        return Err("Update did not match the signed checksum".into());
    }
    Ok(bytes)
}

fn fetch(url: &str, proxy: Option<&str>, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    curl(url, proxy, limit, "20", |source| {
        source.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(io::Error::other("Update metadata is too large"));
        }
        Ok(())
    })?;
    Ok(bytes)
}

fn transfer(
    url: &str,
    proxy: Option<&str>,
    size: u64,
    sink: &mut impl Write,
    mut progress: impl FnMut(u8),
) -> Result<String, String> {
    let mut hasher = Sha256::new();
    curl(url, proxy, size, "600", |source| {
        let mut transferred = 0;
        let mut last_percent = 0;
        let mut buffer = [0; 64 * 1024];
        loop {
            let count = source.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            transferred += count as u64;
            if transferred > size {
                return Err(io::Error::other("Update exceeded the signed size"));
            }
            let chunk = &buffer[..count];
            hasher.update(chunk);
            sink.write_all(chunk)?;
            let percent = (transferred * 100 / size) as u8;
            if percent != last_percent {
                progress(percent);
                last_percent = percent;
            }
        }
        if transferred != size {
            return Err(io::Error::other("Update did not match the signed size"));
        }
        Ok(())
    })?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn curl(
    url: &str,
    proxy: Option<&str>,
    limit: u64,
    timeout: &str,
    consume: impl FnOnce(&mut dyn Read) -> io::Result<()>,
) -> Result<(), String> {
    let mut cmd = Command::new("curl");
    cmd.args([
        "--disable",
        "-fsL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        timeout,
        "--max-filesize",
        &limit.to_string(),
        "-A",
        "ytDownloader-rs",
    ]);
    match proxy {
        Some(proxy) => {
            let proxy = proxy
                .strip_prefix("socks5://")
                .map_or_else(|| proxy.to_owned(), |addr| format!("socks5h://{addr}"));
            cmd.args(["--noproxy", "", "--proxy", &proxy]);
        }
        None => {
            cmd.args(["--noproxy", "*"]);
        }
    }
    cmd.arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch curl: {e}"))?;
    let result = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("No curl output"))
        .and_then(|mut source| consume(&mut source));
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    result.map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("Update request failed ({status})"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_newest_eligible_semver_without_downgrading() {
        let releases = || {
            serde_json::from_str(
                r#"[
            {"tag_name":"v9.0.0","draft":true,"prerelease":false,"assets":[]},
            {"tag_name":"v1.0.0","draft":false,"prerelease":false,"assets":[]},
            {"tag_name":"v2.0.0-beta.2","draft":false,"prerelease":true,"assets":[]},
            {"tag_name":"v2.0.0-beta.10","draft":false,"prerelease":true,"assets":[]},
            {"tag_name":"v1.2.0","draft":false,"prerelease":false,"assets":[]}
        ]"#,
            )
            .expect("fixture")
        };
        let current = Version::new(1, 0, 0);
        assert_eq!(
            newest_release(releases(), &current, false)
                .unwrap()
                .version
                .to_string(),
            "1.2.0"
        );
        assert_eq!(
            newest_release(releases(), &current, true)
                .unwrap()
                .version
                .to_string(),
            "2.0.0-beta.10"
        );
        assert!(newest_release(releases(), &Version::new(2, 0, 0), true).is_none());
    }

    #[test]
    fn staged_update_requires_the_signed_version_target_and_payload() {
        // Generated with cargo packager signer. The disposable private key is absent.
        const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDA4MDZEMEYwNjFGMUJBNUQKUldSZHV2Rmg4TkFHQ0xXdWFpK2ZPQWQ3NTVmZ0VGYmo5MHk3Ukg2YWVUWnliL1pDYXlxUXBYMm8K";
        const SIG: &str = concat!(
            "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIGNhcmdvLXBhY2thZ2VyIHNlY3JldCBrZXkK",
            "UlVSZHV2Rmg4TkFHQ0VOcG5aMW1Id0J1dkt0Q0pGU1ovTU5xemJOMHdUb3ZKczljVG1yL2VNRGZCUzUy",
            "WFFYM01pMk1Pa1B6alV0dXcybm0rZ2ppdlVacHdsVVVJeVRKZUFvPQp0cnVzdGVkIGNvbW1lbnQ6IHRp",
            "bWVzdGFtcDoxNzk2MjEzMjU4CWZpbGU6dXBkYXRlci5qc29uCktHcEFaU2UxbDg3VTdUN0t6SkkvTk1l",
            "SDY3eXQ5UmR2cTA5aGF4NVR2K1FSdVVWWFBwRHFDcEliOUJuN3d0WXlyZ0czQ3dWWXA4RXp3OCs4dmoy",
            "eUNBPT0K",
        );
        const DATA: &str = r#"{"version":"2.0.0","platforms":{"windows-x86_64":{"name":"example-setup.exe","size":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}}}"#;
        const TARGET: &str = "windows-x86_64";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        std::fs::write(path.join(MANIFEST), DATA).unwrap();
        std::fs::write(path.join(SIGNATURE), SIG).unwrap();
        std::fs::write(path.join(PAYLOAD), b"abc").unwrap();
        assert_eq!(load_staged(path, "1.0.0", TARGET, KEY).unwrap(), b"abc");
        assert!(load_staged(path, "2.0.0", TARGET, KEY).is_err());
        assert!(load_staged(path, "1.0.0", "linux-x86_64", KEY).is_err());
        std::fs::write(path.join(PAYLOAD), b"def").unwrap();
        assert!(load_staged(path, "1.0.0", TARGET, KEY).is_err());
        std::fs::write(path.join(PAYLOAD), b"abc").unwrap();
        std::fs::write(path.join(MANIFEST), DATA.replace("2.0.0", "3.0.0")).unwrap();
        assert!(load_staged(path, "1.0.0", TARGET, KEY).is_err());
    }
}
