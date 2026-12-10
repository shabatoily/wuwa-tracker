use anyhow::{bail, ensure, Context, Result};
use reqwest::Client;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{env::consts, path::Path, time::Duration};
use tokio::io::AsyncWriteExt;

const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub(super) struct Asset {
    pub name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: u64,
}

pub(super) struct Candidate {
    pub version: Version,
    pub asset: Asset,
}

#[derive(Clone, Copy)]
pub(super) enum Package {
    Archive,
    #[cfg(feature = "gui")]
    Dmg,
}

#[cfg(feature = "gui")]
impl Candidate {
    pub fn download_url(&self) -> String {
        format!(
            "{}/releases/download/v{}/{}",
            env!("CARGO_PKG_REPOSITORY"),
            self.version,
            self.asset.name
        )
    }
}

pub(super) fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .user_agent(concat!("wuwa-tracker/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

pub(super) async fn latest(
    client: &Client,
    package: Package,
    repair: bool,
) -> Result<Option<Candidate>> {
    let repository = env!("CARGO_PKG_REPOSITORY")
        .strip_prefix("https://github.com/")
        .context("Expected a GitHub repository URL")?;
    let release = client
        .get(format!(
            "https://api.github.com/repos/{repository}/releases/latest"
        ))
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?
        .json::<Release>()
        .await?;
    let version = Version::parse(
        release
            .tag_name
            .strip_prefix('v')
            .context("Expected a v-prefixed release tag")?,
    )?;
    let current = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let precedence = version.cmp_precedence(&current);
    if precedence.is_lt() || (precedence.is_eq() && !repair) {
        return Ok(None);
    }

    let name = asset_name(&release.tag_name, consts::OS, consts::ARCH, package)?;
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == name)
        .with_context(|| format!("Release asset {name} is unavailable"))?;
    Ok(Some(Candidate { version, asset }))
}

fn asset_name(tag: &str, os: &str, arch: &str, package: Package) -> Result<String> {
    let platform = match (os, arch, package) {
        ("linux", "x86_64", Package::Archive) => "linux-amd64.tar.gz",
        ("macos", "x86_64", Package::Archive) => "darwin-amd64.tar.gz",
        ("macos", "aarch64", Package::Archive) => "darwin-arm64.tar.gz",
        ("windows", "x86_64", Package::Archive) => "windows-amd64.zip",
        #[cfg(feature = "gui")]
        ("macos", "x86_64", Package::Dmg) => "darwin-amd64.dmg",
        #[cfg(feature = "gui")]
        ("macos", "aarch64", Package::Dmg) => "darwin-arm64.dmg",
        _ => bail!("No release package for {os}/{arch}"),
    };
    Ok(format!("wuwa-tracker-{tag}-{platform}"))
}

pub(super) async fn download(client: &Client, asset: &Asset, destination: &Path) -> Result<()> {
    let digest_hex = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .context("Release asset has no valid SHA-256 digest")?;
    let mut expected_digest = [0; 32];
    hex::decode_to_slice(digest_hex, &mut expected_digest)
        .context("Release asset has no valid SHA-256 digest")?;
    ensure!(
        asset.size > 0 && asset.size <= MAX_ARCHIVE_BYTES,
        "Invalid release asset size"
    );

    let mut response = client
        .get(&asset.browser_download_url)
        .send()
        .await?
        .error_for_status()?;
    let mut archive = tokio::fs::File::create_new(destination).await?;
    let mut digest = Sha256::new();
    let mut size = 0;
    while let Some(chunk) = response.chunk().await? {
        size += chunk.len() as u64;
        ensure!(
            size <= asset.size,
            "Release asset exceeds its declared size"
        );
        digest.update(&chunk);
        archive.write_all(&chunk).await?;
    }
    ensure!(
        size == asset.size && digest.finalize().as_slice() == expected_digest,
        "Release asset failed integrity verification"
    );
    archive.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_release_workflow_asset_names() {
        for (os, arch, suffix) in [
            ("macos", "x86_64", "darwin-amd64.tar.gz"),
            ("macos", "aarch64", "darwin-arm64.tar.gz"),
            ("linux", "x86_64", "linux-amd64.tar.gz"),
            ("windows", "x86_64", "windows-amd64.zip"),
        ] {
            assert_eq!(
                asset_name("v1.2.3", os, arch, Package::Archive).unwrap(),
                format!("wuwa-tracker-v1.2.3-{suffix}")
            );
        }
        assert!(asset_name("v1.2.3", "windows", "aarch64", Package::Archive).is_err());
    }

    #[cfg(feature = "gui")]
    #[test]
    fn selects_the_dmg_for_each_macos_architecture() {
        for (arch, suffix) in [("x86_64", "amd64"), ("aarch64", "arm64")] {
            assert_eq!(
                asset_name("v1.2.3", "macos", arch, Package::Dmg).unwrap(),
                format!("wuwa-tracker-v1.2.3-darwin-{suffix}.dmg")
            );
        }
    }
}
