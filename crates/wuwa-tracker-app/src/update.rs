mod archive;
mod github;

use anyhow::{ensure, Context, Result};
use github::Package;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

#[cfg(not(windows))]
const BINARIES: [&str; 2] = ["wuwa-tracker", "wuwa-tracker-cli"];
#[cfg(windows)]
const BINARIES: [&str; 2] = ["wuwa-tracker.exe", "wuwa-tracker-cli.exe"];
const WORK_DIR: &str = ".wuwa-update";
const USER_INSTALL_DIR: &str = ".wuwa-tracker";
const USER_WORK_DIR: &str = "update";
const HELPER_ARG: &str = "--apply-staged-update";
const ERROR_ENV: &str = "WUWA_TRACKER_UPDATE_ERROR";

type Installed = [Option<[u8; 32]>; BINARIES.len()];

#[derive(Serialize, Deserialize)]
struct Plan {
    version: String,
    installed: Installed,
    restart: bool,
}

impl Plan {
    fn binaries(&self) -> impl Iterator<Item = &'static str> + '_ {
        BINARIES
            .into_iter()
            .zip(&self.installed)
            .filter_map(|(name, digest)| digest.is_some().then_some(name))
    }

    fn print_success(&self) {
        let binaries = self.binaries().collect::<Vec<_>>().join(" and ");
        println!("Updated {binaries} to {}", self.version);
    }
}

#[cfg(feature = "gui")]
pub(crate) async fn check() -> Result<Option<wuwa_tracker_types::UpdateOffer>> {
    let root = install_root()?;
    let client = github::client()?;
    let download_only = is_macos_bundle(&root);
    let (package, repair) = if download_only {
        (Package::Dmg, false)
    } else {
        (Package::Archive, rollback_dir(&root).try_exists()?)
    };
    Ok(github::latest(&client, package, repair)
        .await?
        .map(|candidate| wuwa_tracker_types::UpdateOffer {
            version: candidate.version.to_string(),
            download_only,
        }))
}

pub(crate) async fn run_cli() -> Result<()> {
    let Some((stage, plan)) = prepare(None, false).await? else {
        println!("Wuwa Tracker is up to date ({})", env!("CARGO_PKG_VERSION"));
        return Ok(());
    };

    #[cfg(not(windows))]
    {
        let root = install_root()?;
        apply(&root, stage.path(), &plan)?;
        plan.print_success();
    }
    #[cfg(windows)]
    {
        start_helper(stage, &plan)?;
        println!("Applying update {} after the CLI exits", plan.version);
    }
    Ok(())
}

#[cfg(feature = "gui")]
pub(crate) async fn install_gui_update(version: &str) -> Result<bool> {
    if is_macos_bundle(&install_root()?) {
        let client = github::client()?;
        let candidate = github::latest(&client, Package::Dmg, false)
            .await?
            .context("The selected update is no longer available")?;
        ensure!(
            candidate.version.to_string() == version,
            "A newer release is available. Check for updates again."
        );
        let url = candidate.download_url();
        tokio::task::spawn_blocking(move || {
            let status = Command::new("/usr/bin/open").arg(url).status()?;
            ensure!(status.success(), "Could not open the macOS update download");
            Ok::<(), anyhow::Error>(())
        })
        .await??;
        return Ok(false);
    }

    let (stage, plan) = prepare(Some(version), true)
        .await?
        .context("The selected update is no longer available")?;
    start_helper(stage, &plan)?;
    Ok(true)
}

#[cfg(feature = "gui")]
fn is_macos_bundle(executable_directory: &Path) -> bool {
    cfg!(target_os = "macos")
        && executable_directory.ends_with("Contents/MacOS")
        && executable_directory
            .ancestors()
            .nth(2)
            .is_some_and(|bundle| bundle.extension().is_some_and(|ext| ext == "app"))
}

#[cfg(feature = "gui")]
pub(crate) fn restart_error() -> Option<String> {
    env::var(ERROR_ENV).ok()
}

async fn prepare(version: Option<&str>, restart: bool) -> Result<Option<(TempDir, Plan)>> {
    let root = install_root()?;
    let installed = tokio::task::spawn_blocking({
        let root = root.clone();
        move || installed_digests(&root)
    })
    .await??;
    let client = github::client()?;
    let Some(candidate) =
        github::latest(&client, Package::Archive, rollback_dir(&root).try_exists()?).await?
    else {
        return Ok(None);
    };
    let target = candidate.version.to_string();
    ensure!(
        version.is_none_or(|version| version == target),
        "A newer release is available. Check for updates again."
    );
    let plan = Plan {
        version: target,
        installed,
        restart,
    };

    let work = update_work_dir(&root);
    match fs::create_dir(&work) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            ensure!(
                work.symlink_metadata()?.is_dir(),
                "Invalid update directory"
            );
        }
        Err(error) => {
            return Err(error)
                .with_context(|| format!("Could not create update directory {}", work.display()));
        }
    }
    let stage = tempfile::Builder::new().prefix("stage-").tempdir_in(work)?;
    let path = stage.path().join("archive");
    github::download(&client, &candidate.asset, &path).await?;
    tokio::task::spawn_blocking(move || {
        archive::extract(&path, &candidate.asset.name, stage.path())?;
        fs::remove_file(path)?;
        Ok(Some((stage, plan)))
    })
    .await?
}

fn install_root() -> Result<PathBuf> {
    let executable = env::current_exe()?.canonicalize()?;
    ensure!(
        BINARIES
            .iter()
            .any(|name| executable.file_name().is_some_and(|file| file == *name)),
        "Run the update from the extracted Wuwa Tracker release"
    );
    let root = executable
        .parent()
        .context("Executable has no installation folder")?;
    Ok(root.to_path_buf())
}

fn update_work_dir(root: &Path) -> PathBuf {
    if root.ends_with(Path::new(USER_INSTALL_DIR).join("bin")) {
        root.with_file_name(USER_WORK_DIR)
    } else {
        root.join(WORK_DIR)
    }
}

fn installation_for_work_dir(work: &Path) -> Result<PathBuf> {
    let parent = work.parent().context("Missing installation folder")?;
    if work.file_name().is_some_and(|name| name == WORK_DIR) {
        return Ok(parent.to_path_buf());
    }
    ensure!(
        work.file_name().is_some_and(|name| name == USER_WORK_DIR)
            && parent
                .file_name()
                .is_some_and(|name| name == USER_INSTALL_DIR),
        "Invalid update work folder"
    );
    Ok(parent.join("bin"))
}

fn lock(root: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(update_work_dir(root).join("lock"))?;
    file.try_lock()
        .context("Another Wuwa Tracker update is in progress")?;
    Ok(file)
}

fn rollback_dir(root: &Path) -> PathBuf {
    update_work_dir(root).join("rollback")
}

fn digest(path: &Path) -> Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => hasher.update(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(hasher.finalize().into())
}

fn installed_digests(root: &Path) -> Result<Installed> {
    let mut installed = [None; BINARIES.len()];
    for (name, key) in BINARIES.into_iter().zip(&mut installed) {
        let path = root.join(name);
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_file() => *key = Some(digest(&path)?),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    ensure!(
        installed.iter().any(Option::is_some),
        "No installed Wuwa Tracker executables"
    );
    Ok(installed)
}

fn apply(root: &Path, stage: &Path, plan: &Plan) -> Result<()> {
    let _lock = lock(root)?;
    ensure!(
        installed_digests(root)? == plan.installed,
        "The installation changed while downloading. Check for updates again."
    );
    let rollback = rollback_dir(root);
    if rollback.try_exists()? {
        restore(root, &rollback).context("Could not recover an interrupted update")?;
    }

    let backups = stage.join("backups");
    fs::create_dir(&backups)?;
    for name in plan.binaries() {
        let backup = backups.join(name);
        fs::copy(root.join(name), &backup)?;
        File::options().write(true).open(backup)?.sync_all()?;
    }
    // 백업 디렉터리의 이동을 커밋 경계로 삼아 중단 시 교체 대상 전체를 복구할 수 있습니다.
    fs::rename(&backups, &rollback)?;
    let result = (|| -> Result<()> {
        for name in plan.binaries() {
            fs::rename(stage.join(name), root.join(name)).with_context(|| {
                format!("Could not replace {name}. Close running instances and retry")
            })?;
        }
        fs::rename(&rollback, &backups)?;
        Ok(())
    })();
    if let Err(error) = result {
        if let Err(recovery) = restore(root, &rollback) {
            anyhow::bail!("{error:#}. Restoring the previous version failed: {recovery:#}");
        }
        return Err(error);
    }
    Ok(())
}

fn restore(root: &Path, rollback: &Path) -> Result<()> {
    for name in BINARIES {
        let backup = rollback.join(name);
        let target = root.join(name);
        if backup.try_exists()? {
            if digest(&target).ok() == Some(digest(&backup)?) {
                fs::remove_file(backup)?;
            } else {
                fs::rename(backup, target)?;
            }
        }
    }
    fs::remove_dir(rollback)?;
    Ok(())
}

#[cfg(any(windows, feature = "gui"))]
fn start_helper(stage: TempDir, plan: &Plan) -> Result<()> {
    let root = install_root()?;
    let _lock = lock(&root)?;
    let helper = if cfg!(windows) {
        update_work_dir(&root).join("helper.exe")
    } else {
        stage.path().join("helper")
    };
    fs::copy(env::current_exe()?, &helper).context("Could not prepare the update helper")?;
    fs::write(stage.path().join("plan.json"), serde_json::to_vec(plan)?)?;
    let mut child = Command::new(helper)
        .arg(HELPER_ARG)
        .arg(stage.path())
        .arg(std::process::id().to_string())
        .stdin(std::process::Stdio::piped())
        .spawn()
        .context("Could not start the update helper")?;
    // 파이프 쓰기 끝은 호출 프로세스가 종료될 때 OS가 닫습니다.
    std::mem::forget(child.stdin.take().expect("helper stdin is piped"));
    let _ = stage.keep();
    Ok(())
}

pub fn run_helper() -> Result<bool> {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() != Some(HELPER_ARG.as_ref()) {
        return Ok(false);
    }
    let stage = PathBuf::from(args.next().context("Missing update staging folder")?);
    let work = stage.parent().context("Missing update work folder")?;
    ensure!(
        stage
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("stage-")),
        "Invalid update staging folder"
    );
    let root = installation_for_work_dir(work)?;
    let plan: Plan = serde_json::from_slice(&fs::read(stage.join("plan.json"))?)?;

    #[cfg(windows)]
    let parent = open_parent(args.next().context("Missing update parent process")?)?;
    io::copy(&mut io::stdin().lock(), &mut io::sink())?;
    #[cfg(windows)]
    wait_for_parent(parent)?;

    let result = apply(&root, &stage, &plan);
    if let Err(error) = fs::remove_dir_all(&stage) {
        eprintln!("Could not remove the update staging folder: {error}");
    }
    if plan.restart {
        let mut app = Command::new(root.join(BINARIES[0]));
        app.env_remove(ERROR_ENV);
        if let Err(error) = &result {
            app.env(ERROR_ENV, format!("{error:#}"));
        }
        app.spawn().context("Could not restart Wuwa Tracker")?;
    } else if result.is_ok() {
        plan.print_success();
    }
    result.map(|()| true)
}

#[cfg(windows)]
fn open_parent(pid: std::ffi::OsString) -> Result<Option<std::os::windows::io::OwnedHandle>> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::{
        Foundation::ERROR_INVALID_PARAMETER,
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE},
    };

    let pid = pid.to_str().context("Invalid parent process ID")?.parse()?;
    // 페어의 실행 파일을 교체하기 전 부모 프로세스가 완전히 종료되어야 합니다.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(None);
        }
        return Err(error.into());
    }
    Ok(Some(unsafe {
        std::os::windows::io::OwnedHandle::from_raw_handle(handle)
    }))
}

#[cfg(windows)]
fn wait_for_parent(parent: Option<std::os::windows::io::OwnedHandle>) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::WAIT_OBJECT_0,
        System::Threading::{WaitForSingleObject, INFINITE},
    };

    if let Some(parent) = parent {
        ensure!(
            unsafe { WaitForSingleObject(parent.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0,
            "Could not wait for the running application to exit: {}",
            io::Error::last_os_error()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepared_pair() -> (TempDir, TempDir, Plan) {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join(WORK_DIR);
        fs::create_dir(&work).unwrap();
        let stage = tempfile::tempdir_in(work).unwrap();
        for name in BINARIES {
            fs::write(root.path().join(name), format!("old {name}")).unwrap();
            fs::write(stage.path().join(name), format!("new {name}")).unwrap();
        }
        let plan = Plan {
            version: "9.0.0".to_string(),
            installed: installed_digests(root.path()).unwrap(),
            restart: false,
        };
        (root, stage, plan)
    }

    #[cfg(all(target_os = "macos", feature = "gui"))]
    #[test]
    fn treats_a_macos_app_bundle_as_a_disk_image_installation() {
        assert!(is_macos_bundle(Path::new(
            "/Applications/Wuwa Tracker.app/Contents/MacOS"
        )));
        assert!(!is_macos_bundle(Path::new("/usr/local/bin")));
    }

    #[test]
    fn keeps_home_installation_work_files_out_of_bin() {
        let home = tempfile::tempdir().unwrap();
        let app = home.path().join(USER_INSTALL_DIR);
        let root = app.join("bin");
        let work = app.join(USER_WORK_DIR);
        fs::create_dir_all(&root).unwrap();
        fs::create_dir(&work).unwrap();
        assert_eq!(update_work_dir(&root), work);
        assert_eq!(installation_for_work_dir(&work).unwrap(), root);

        let stage = tempfile::tempdir_in(&work).unwrap();
        let cli = BINARIES[1];
        fs::write(root.join(cli), "old").unwrap();
        fs::write(stage.path().join(cli), "new").unwrap();
        let plan = Plan {
            version: "9.0.0".to_string(),
            installed: installed_digests(&root).unwrap(),
            restart: false,
        };

        apply(&root, stage.path(), &plan).unwrap();
        assert_eq!(fs::read_to_string(root.join(cli)).unwrap(), "new");
        assert!(work.join("lock").is_file());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    }

    #[test]
    fn updates_only_the_executable_present_in_a_standalone_installation() {
        for (keep, omit) in [(BINARIES[0], BINARIES[1]), (BINARIES[1], BINARIES[0])] {
            let (root, stage, mut plan) = prepared_pair();
            fs::remove_file(root.path().join(omit)).unwrap();
            plan.installed = installed_digests(root.path()).unwrap();

            apply(root.path(), stage.path(), &plan).unwrap();
            assert_eq!(
                fs::read_to_string(root.path().join(keep)).unwrap(),
                format!("new {keep}")
            );
            assert!(!root.path().join(omit).exists());
        }
    }

    #[test]
    fn restores_both_files_if_the_second_replacement_fails() {
        let (root, stage, plan) = prepared_pair();
        fs::remove_file(stage.path().join(BINARIES[1])).unwrap();

        assert!(apply(root.path(), stage.path(), &plan).is_err());
        assert_eq!(installed_digests(root.path()).unwrap(), plan.installed);
        assert!(!rollback_dir(root.path()).exists());
    }

    #[test]
    fn recovers_an_interrupted_install_before_applying_a_new_pair() {
        let (root, stage, mut plan) = prepared_pair();
        let rollback = rollback_dir(root.path());
        fs::create_dir(&rollback).unwrap();
        for name in BINARIES {
            fs::copy(root.path().join(name), rollback.join(name)).unwrap();
        }
        fs::write(root.path().join(BINARIES[0]), "interrupted update").unwrap();
        plan.installed = installed_digests(root.path()).unwrap();

        apply(root.path(), stage.path(), &plan).unwrap();
        for name in BINARIES {
            assert_eq!(
                fs::read_to_string(root.path().join(name)).unwrap(),
                format!("new {name}")
            );
        }
        assert!(!rollback.exists());
    }

    #[test]
    fn stale_download_does_not_overwrite_a_newer_installation() {
        let (root, stage, plan) = prepared_pair();
        fs::write(root.path().join(BINARIES[0]), "another update").unwrap();
        let installed = installed_digests(root.path()).unwrap();

        assert!(apply(root.path(), stage.path(), &plan).is_err());
        assert_eq!(installed_digests(root.path()).unwrap(), installed);
    }
}
