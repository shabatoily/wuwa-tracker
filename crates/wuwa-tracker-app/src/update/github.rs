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

pub(super) fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .user_agent(concat!("wuwa-tracker/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

pub(super) async fn latest(client: &Client, repair: bool) -> Result<Option<Candidate>> {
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

    let name = asset_name(&release.tag_name, consts::OS, consts::ARCH)?;
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == name)
        .with_context(|| format!("Release asset {name} is unavailable"))?;
    Ok(Some(Candidate { version, asset }))
}

fn asset_name(tag: &str, os: &str, arch: &str) -> Result<String> {
    let platform = match (os, arch) {
        ("linux", "x86_64") => "linux-amd64.tar.gz",
        ("macos", "x86_64") => "darwin-amd64.tar.gz",
        ("macos", "aarch64") => "darwin-arm64.tar.gz",
        ("windows", "x86_64") => "windows-amd64.zip",
        _ => bail!("No release package for {os}/{arch}"),
    };
    Ok(format!("wuwa-tracker-{tag}-{platform}"))
}

pub(super) async fn download(client: &Client, asset: &Asset, destination: &Path) -> Result<()> {
    let expected_digest = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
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
        size == asset.size
            && format!("{:x}", digest.finalize()).eq_ignore_ascii_case(expected_digest),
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
                asset_name("v1.2.3", os, arch).unwrap(),
                format!("wuwa-tracker-v1.2.3-{suffix}")
            );
        }
        assert!(asset_name("v1.2.3", "windows", "aarch64").is_err());
    }
}
