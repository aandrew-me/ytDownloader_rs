//! Rust release discovery and verification of cargo-packager update assets.

use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Stdio};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use crate::config::ProxyPolicy;

mod blockmap;
pub use blockmap::write_block_map;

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
    #[serde(flatten)]
    file: AssetFile,
    // Parse optional metadata on demand so invalid maps cannot hide the full package.
    #[serde(default)]
    block_map: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize)]
struct AssetFile {
    name: String,
    size: u64,
    sha256: String,
}

impl AssetFile {
    fn validate(&self, max_size: u64) -> Result<(), String> {
        if self.size == 0
            || self.size > max_size
            || self.sha256.len() != 64
            || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || !self
                .name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        {
            return Err("Invalid update asset metadata".into());
        }
        Ok(())
    }

    fn verify(&self, size: u64, hash: &str) -> Result<(), String> {
        if size != self.size || !hash.eq_ignore_ascii_case(&self.sha256) {
            return Err("Update did not match the signed size or checksum".into());
        }
        Ok(())
    }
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
    proxy: &ProxyPolicy,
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
    asset.file.validate(MAX_PAYLOAD)?;
    Ok((version, asset))
}

/// Stages the update privately so a separate process can apply it after the UI exits.
pub fn download(
    offer: &Offer,
    proxy: &ProxyPolicy,
    local_package: Option<&Path>,
    mut progress: impl FnMut(u8),
) -> Result<TempDir, String> {
    let package = offer.package.as_ref().ok_or("No installable update")?;
    let dir = tempfile::Builder::new()
        .prefix("ytdl-update-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let path = dir.path();
    let asset = &package.asset.file;
    let url = offer.release.asset_url(&asset.name);
    stage_payload(
        &path.join(PAYLOAD),
        asset,
        &mut progress,
        |file, progress| {
            let local = local_package.ok_or("No local update package")?;
            let source = File::open(local).map_err(|e| e.to_string())?;
            let descriptor = AssetFile::deserialize(
                package
                    .asset
                    .block_map
                    .as_ref()
                    .ok_or("No update block map")?,
            )
            .map_err(|e| e.to_string())?;
            descriptor.validate(MAX_METADATA)?;
            if descriptor.size > asset.size * 85 / 100 {
                return Err("The block map exceeds the differential download budget".into());
            }
            let map = fetch(
                &offer.release.asset_url(&descriptor.name),
                proxy,
                descriptor.size,
            )?;
            descriptor.verify(map.len() as u64, &format!("{:x}", Sha256::digest(&map)))?;
            blockmap::reconstruct(
                source,
                &map,
                asset.size,
                file,
                progress,
                |range, sink, timeout| {
                    download_range(&url, proxy, asset.size, range, sink, timeout)
                },
            )
        },
        |file, progress| transfer(&url, proxy, asset.size, file, progress),
    )?;
    std::fs::write(path.join(MANIFEST), &package.manifest).map_err(|e| e.to_string())?;
    std::fs::write(path.join(SIGNATURE), &package.signature).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn stage_payload(
    path: &Path,
    asset: &AssetFile,
    progress: &mut dyn FnMut(u8),
    differential: impl FnOnce(&mut File, &mut dyn FnMut(u8)) -> Result<(), String>,
    full: impl FnOnce(&mut File, &mut dyn FnMut(u8)) -> Result<String, String>,
) -> Result<(), String> {
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    let differential_result = differential(&mut file, progress).and_then(|()| {
        file.rewind().map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        let size = io::copy(&mut (&mut file).take(asset.size + 1), &mut hasher)
            .map_err(|e| e.to_string())?;
        asset.verify(size, &format!("{:x}", hasher.finalize()))
    });
    if differential_result.is_err() {
        file.set_len(0).map_err(|e| e.to_string())?;
        file.rewind().map_err(|e| e.to_string())?;
        progress(0);
        let hash = full(&mut file, progress)?;
        asset.verify(file.stream_position().map_err(|e| e.to_string())?, &hash)?;
    }
    progress(100);
    Ok(())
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
    let bytes = read(&dir.join(PAYLOAD), asset.file.size)?;
    asset
        .file
        .verify(bytes.len() as u64, &format!("{:x}", Sha256::digest(&bytes)))?;
    Ok(bytes)
}

fn fetch(url: &str, proxy: &ProxyPolicy, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    curl(url, proxy, limit, "20", None, |source| {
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
    proxy: &ProxyPolicy,
    size: u64,
    sink: &mut impl Write,
    mut progress: impl FnMut(u8),
) -> Result<String, String> {
    let mut hasher = Sha256::new();
    curl(url, proxy, size, "600", None, |source| {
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
            let percent = (transferred * 99 / size) as u8;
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

fn download_range(
    url: &str,
    proxy: &ProxyPolicy,
    total: u64,
    range: Range<u64>,
    sink: &mut File,
    timeout: u64,
) -> Result<(), String> {
    let headers = tempfile::NamedTempFile::new()
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let size = range.end - range.start;
    let request = format!("{}-{}", range.start, range.end - 1);
    curl(
        url,
        proxy,
        size,
        &timeout.to_string(),
        Some((&request, &headers)),
        |source| {
            if io::copy(&mut source.take(size), sink)? != size || source.read(&mut [0])? != 0 {
                return Err(io::Error::other(
                    "Update range did not match the requested size",
                ));
            }
            Ok(())
        },
    )?;
    let mut bytes = Vec::new();
    File::open(&headers)
        .and_then(|file| file.take(MAX_METADATA + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_METADATA {
        return Err("Update response headers are too large".into());
    }
    verify_range_headers(
        &String::from_utf8_lossy(&bytes),
        &format!("bytes {request}/{total}"),
    )
}

fn verify_range_headers(headers: &str, expected: &str) -> Result<(), String> {
    let mut partial = false;
    let mut content_range = None;
    for line in headers.lines() {
        if line.starts_with("HTTP/") {
            partial = line.split_ascii_whitespace().nth(1) == Some("206");
            content_range = None;
        } else if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-range")
            && content_range.replace(value.trim()).is_some()
        {
            return Err("Duplicate update Content-Range header".into());
        }
    }
    if !partial || content_range != Some(expected) {
        return Err("Server did not return the requested partial update".into());
    }
    Ok(())
}

fn configure_update_proxy(command: &mut Command, proxy: &ProxyPolicy) {
    if matches!(proxy, ProxyPolicy::Unconfigured) {
        command.args(["--noproxy", "*"]);
        return;
    }
    if proxy.url().is_some() {
        command.args(["--noproxy", ""]);
    }
    proxy.configure_curl(command);
}

fn curl(
    url: &str,
    proxy: &ProxyPolicy,
    limit: u64,
    timeout: &str,
    range: Option<(&str, &Path)>,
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
    if let Some((range, headers)) = range {
        cmd.args(["--range", range, "--dump-header"]).arg(headers);
    }
    configure_update_proxy(&mut cmd, proxy);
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
    fn update_requests_respect_the_proxy_policy() {
        let cases = [
            (ProxyPolicy::System(None), &[][..]),
            (
                ProxyPolicy::System(Some("http://127.0.0.1:8080".into())),
                &["--noproxy", "", "--proxy", "http://127.0.0.1:8080"],
            ),
            (
                ProxyPolicy::Custom("socks5://127.0.0.1:1080".into()),
                &["--noproxy", "", "--proxy", "socks5h://127.0.0.1:1080"],
            ),
            (ProxyPolicy::Direct, &["--noproxy", "*"]),
            (ProxyPolicy::Unconfigured, &["--noproxy", "*"]),
        ];
        for (policy, expected) in cases {
            let mut command = Command::new("curl");
            configure_update_proxy(&mut command, &policy);
            assert!(
                command.get_args().eq(expected.iter().copied()),
                "{policy:?}"
            );
        }
    }

    #[test]
    fn validates_the_final_range_response() {
        let expected = "bytes 5-9/30";
        assert!(verify_range_headers(
            "HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 302\r\nlocation: https://example.com\r\n\r\nHTTP/2 206\r\nContent-Range: bytes 5-9/30\r\n\r\n",
            expected,
        ).is_ok());
        for headers in [
            "HTTP/2 200\r\nContent-Range: bytes 5-9/30\r\n",
            "HTTP/2 206\r\nContent-Range: bytes 4-8/30\r\n",
            "HTTP/2 206\r\nContent-Range: bytes 5-9/31\r\n",
            "HTTP/2 206\r\nContent-Range: bytes 5-9/30\r\nContent-Range: bytes 5-9/30\r\n",
            "HTTP/2 206\r\n",
        ] {
            assert!(verify_range_headers(headers, expected).is_err());
        }
    }

    #[test]
    fn retries_full_package_on_differential_failure_or_checksum_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let asset = AssetFile {
            name: "test.AppImage".into(),
            size: 3,
            sha256: format!("{:x}", Sha256::digest(b"abc")),
        };
        for (index, differential_result) in [
            Err("Missing local package".to_owned()),
            Err("Invalid block map or range".to_owned()),
            Ok(()),
        ]
        .into_iter()
        .enumerate()
        {
            let path = dir.path().join(index.to_string());
            let mut progress = Vec::new();
            stage_payload(
                &path,
                &asset,
                &mut |percent| progress.push(percent),
                |file, progress| {
                    if index != 0 {
                        file.write_all(b"bad").unwrap();
                        progress(90);
                    }
                    differential_result
                },
                |file, _| {
                    assert_eq!(file.stream_position().unwrap(), 0);
                    assert_eq!(file.metadata().unwrap().len(), 0);
                    file.write_all(b"abc").unwrap();
                    Ok(asset.sha256.clone())
                },
            )
            .unwrap();
            assert_eq!(std::fs::read(path).unwrap(), b"abc");
            assert!(progress.ends_with(&[0, 100]));
        }
    }

    #[test]
    fn older_manifest_format_can_read_the_full_asset_with_a_block_map() {
        #[derive(Deserialize)]
        struct LegacyManifest {
            version: String,
            platforms: std::collections::BTreeMap<String, AssetFile>,
        }

        let json = r#"{"version":"2.0.0","platforms":{"windows-x86_64":{"name":"app-setup.exe","size":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","block_map":{"name":"app-setup.exe.blockmap","size":1,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}}}}"#;
        let legacy: LegacyManifest = serde_json::from_str(json).unwrap();
        assert_eq!(legacy.version, "2.0.0");
        legacy.platforms["windows-x86_64"]
            .validate(MAX_PAYLOAD)
            .unwrap();
        let current: Manifest = serde_json::from_str(json).unwrap();
        assert!(current.platforms["windows-x86_64"].block_map.is_some());
    }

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
