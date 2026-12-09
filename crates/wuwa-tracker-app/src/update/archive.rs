use super::BINARIES;
use anyhow::{ensure, Context, Result};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    path::Path,
};

const MAX_BINARY_BYTES: u64 = 128 * 1024 * 1024;

pub(super) fn extract(archive: &Path, package: &str, destination: &Path) -> Result<()> {
    let root = package
        .strip_suffix(if cfg!(windows) { ".zip" } else { ".tar.gz" })
        .context("Invalid release archive name")?;
    let mut found = [false; BINARIES.len()];
    let archive = File::open(archive)?;

    #[cfg(not(windows))]
    {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
        for entry in tar.entries()? {
            let mut entry = entry?;
            if let Some(index) = binary_index(&entry.path()?, root) {
                ensure!(
                    entry.header().entry_type().is_file(),
                    "Expected a regular executable"
                );
                let size = entry.size();
                extract_binary(&mut entry, size, destination, &mut found, index)?;
            }
        }
    }

    #[cfg(windows)]
    {
        let mut zip = zip::ZipArchive::new(archive)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if let Some(index) = entry
                .enclosed_name()
                .and_then(|path| binary_index(&path, root))
            {
                ensure!(
                    entry.is_file() && !entry.is_symlink(),
                    "Expected a regular executable"
                );
                let size = entry.size();
                extract_binary(&mut entry, size, destination, &mut found, index)?;
            }
        }
    }

    ensure!(
        found.into_iter().all(|present| present),
        "Release archive must contain both executables"
    );
    Ok(())
}

fn binary_index(path: &Path, root: &str) -> Option<usize> {
    BINARIES
        .iter()
        .position(|binary| path == Path::new(root).join(binary))
}

fn extract_binary(
    source: &mut impl Read,
    size: u64,
    destination: &Path,
    found: &mut [bool; BINARIES.len()],
    index: usize,
) -> Result<()> {
    let name = BINARIES[index];
    ensure!(!found[index], "Duplicate release executable {name}");
    ensure!(
        size > 0 && size <= MAX_BINARY_BYTES,
        "Invalid size for {name}"
    );
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination.join(name))?;
    let written = io::copy(&mut source.take(size + 1), &mut file)?;
    ensure!(written == size, "Incorrect unpacked size for {name}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o755))?;
    }
    file.sync_all()?;
    found[index] = true;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_the_pair_and_ignores_other_entries() {
        let stage = tempfile::tempdir().unwrap();
        let archive = stage.path().join("archive");
        let root = "wuwa-tracker-v9.0.0-test";
        let entries = BINARIES.into_iter().chain(["README.md"]);

        #[cfg(not(windows))]
        let package = {
            let encoder = flate2::write::GzEncoder::new(
                File::create(&archive).unwrap(),
                flate2::Compression::fast(),
            );
            let mut builder = tar::Builder::new(encoder);
            for name in entries {
                let mut header = tar::Header::new_gnu();
                header.set_mode(0o755);
                header.set_size(name.len() as u64);
                builder
                    .append_data(&mut header, format!("{root}/{name}"), name.as_bytes())
                    .unwrap();
            }
            builder.into_inner().unwrap().finish().unwrap();
            format!("{root}.tar.gz")
        };

        #[cfg(windows)]
        let package = {
            use std::io::Write;
            let mut writer = zip::ZipWriter::new(File::create(&archive).unwrap());
            for name in entries {
                let options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);
                writer
                    .start_file(format!("{root}/{name}"), options)
                    .unwrap();
                writer.write_all(name.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
            format!("{root}.zip")
        };

        extract(&archive, &package, stage.path()).unwrap();
        for name in BINARIES {
            assert_eq!(
                std::fs::read_to_string(stage.path().join(name)).unwrap(),
                name
            );
        }
        assert!(!stage.path().join("README.md").exists());
    }
}
