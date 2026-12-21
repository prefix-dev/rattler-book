#![allow(dead_code)]
// ~/~ begin <<book/src/ch06-lock.md#src/lock.rs>>[init]
// ~/~ begin <<book/src/ch06-lock.md#lock-imports>>[init]
use std::path::Path;

use miette::{Context, IntoDiagnostic};
use rattler_conda_types::{Channel, RepoDataRecord, Subdir};
use rattler_lock::LockFile;
// ~/~ end
// ~/~ begin <<book/src/ch06-lock.md#lock-filename>>[init]
/// The name of the lock file written alongside `moonshot.toml`.
pub const LOCK_FILENAME: &str = "moonshot.lock";
// ~/~ end
// ~/~ begin <<book/src/ch06-lock.md#lock-is-fresh>>[init]
/// Returns `true` when the lock file exists and is newer than the manifest.
pub fn is_lock_fresh(lock_path: &Path, manifest_path: &Path) -> bool {
    let (Ok(lock_meta), Ok(manifest_meta)) = (
        std::fs::metadata(lock_path),
        std::fs::metadata(manifest_path),
    ) else {
        return false;
    };
    let (Ok(lock_mtime), Ok(manifest_mtime)) = (lock_meta.modified(), manifest_meta.modified())
    else {
        return false;
    };
    lock_mtime >= manifest_mtime
}
// ~/~ end
// ~/~ begin <<book/src/ch06-lock.md#lock-read>>[init]
/// Read a lock file and extract the conda records for the given platform.
///
/// Returns the exact packages that were solved last time, ready to be
/// handed to the `Installer`.
pub fn read_lock_file(lock_path: &Path, platform: Subdir) -> miette::Result<Vec<RepoDataRecord>> {
    let lock_file = LockFile::from_path(lock_path)
        .into_diagnostic()
        .context("reading lock file")?;

    let env = lock_file
        .default_environment()
        .ok_or_else(|| miette::miette!("lock file has no default environment"))?;

    // Lock files declare their platforms up front; an unknown one means
    // nothing was locked for this machine yet.
    let Some(locked_platform) = lock_file.platform(platform.as_str()) else {
        return Ok(Vec::new());
    };

    let records = env
        .conda_repodata_records(locked_platform)
        .into_diagnostic()
        .context("extracting conda records from lock file")?
        .unwrap_or_default();

    Ok(records)
}
// ~/~ end
// ~/~ begin <<book/src/ch06-lock.md#lock-read-locked>>[init]
/// Read existing locked packages from the lock file, if it exists.
///
/// Returns the records from the lock or an empty vector if the file
/// is missing or unreadable.
pub fn read_locked_packages(lock_path: &std::path::Path, platform: Subdir) -> Vec<RepoDataRecord> {
    if lock_path.exists() {
        read_lock_file(lock_path, platform).unwrap_or_default()
    } else {
        Vec::new()
    }
}
// ~/~ end
// ~/~ begin <<book/src/ch06-lock.md#lock-write>>[init]
/// Write a lock file containing the solved packages.
///
/// The lock captures the exact solution so that future installs can skip
/// the solver when the manifest hasn't changed.
pub fn write_lock_file(
    lock_path: &Path,
    channels: &[Channel],
    solutions: &[(Subdir, Vec<RepoDataRecord>)],
) -> miette::Result<()> {
    let lock_channels: Vec<rattler_lock::Channel> = channels
        .iter()
        .map(|ch| rattler_lock::Channel::from(ch.base_url.to_string()))
        .collect();

    // Every platform we write packages for must be declared first.
    let platforms: Vec<rattler_lock::PlatformData> = solutions
        .iter()
        .map(|(platform, _)| rattler_lock::PlatformData {
            name: platform.into(),
            subdir: *platform,
            virtual_packages: Vec::new(),
        })
        .collect();
// ~/~ end
// ~/~ begin <<book/src/ch06-lock.md#lock-write>>[1]
    let mut builder = LockFile::builder()
        .with_platforms(platforms)
        .into_diagnostic()
        .context("declaring lock file platforms")?;
    builder.set_channels("default", lock_channels);

    for (platform, solution) in solutions {
        for record in solution {
            let conda_pkg: rattler_lock::CondaPackageData = record.clone().into();
            builder
                .add_conda_package("default", platform.as_str(), conda_pkg)
                .into_diagnostic()
                .context("adding a package to the lock file")?;
        }
    }

    let lock_file = builder.finish();
    lock_file
        .to_path(lock_path)
        .into_diagnostic()
        .context("writing lock file")?;

    Ok(())
}
// ~/~ end
// ~/~ begin <<book/src/ch06-lock.md#lock-tests>>[init]
#[cfg(test)]
mod tests {
    use super::*;
    use fs_err as fs;
    use rattler_conda_types::{
        package::CondaArchiveIdentifier, Channel, ChannelConfig, PackageName, PackageRecord,
        RepoDataRecord,
    };
    use std::str::FromStr;

    /// Build a minimal `RepoDataRecord` for testing.
    fn dummy_record(name: &str, version: &str) -> RepoDataRecord {
        let channel_config =
            ChannelConfig::default_with_root_dir(std::env::current_dir().expect("cwd"));
        let channel = Channel::from_str("conda-forge", &channel_config).unwrap();
        let mut record = PackageRecord::new(
            PackageName::from_str(name).unwrap(),
            rattler_conda_types::VersionWithSource::from_str(
                version,
                rattler_conda_types::ParseStrictness::Strict,
            )
            .unwrap(),
            "h0_0".parse().unwrap(),
        );
        record.subdir = crate::manifest::current_subdir().to_string();

        RepoDataRecord {
            package_record: record,
            url: format!(
                "https://conda.anaconda.org/conda-forge/{}/{name}-{version}-h0_0.conda",
                crate::manifest::current_subdir()
            )
            .parse()
            .unwrap(),
            channel: Some(channel.name().to_string()),
            identifier: CondaArchiveIdentifier::from_str(&format!("{name}-{version}-h0_0.conda"))
                .unwrap()
                .into(),
        }
    }
// ~/~ end
// ~/~ begin <<book/src/ch06-lock.md#lock-tests>>[1]
    #[test]
    fn write_then_read_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join(LOCK_FILENAME);
        let channel_config =
            ChannelConfig::default_with_root_dir(std::env::current_dir().expect("cwd"));
        let channels = vec![Channel::from_str("conda-forge", &channel_config).unwrap()];
        let platform = crate::manifest::current_subdir();
        let solution = vec![dummy_record("lua", "5.4.7")];
        let solutions = vec![(platform, solution)];

        write_lock_file(&lock_path, &channels, &solutions).unwrap();
        assert!(lock_path.exists());

        let records = read_lock_file(&lock_path, platform).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(
            records[0].package_record.name,
            PackageName::from_str("lua").unwrap()
        );
    }
// ~/~ end
// ~/~ begin <<book/src/ch06-lock.md#lock-tests>>[2]
    #[test]
    fn freshness_check() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_path = dir.path().join("moonshot.toml");
        let lock_path = dir.path().join(LOCK_FILENAME);

        // Neither file exists → stale.
        assert!(!is_lock_fresh(&lock_path, &manifest_path));

        // Only manifest exists → stale.
        fs::write(&manifest_path, "").unwrap();
        assert!(!is_lock_fresh(&lock_path, &manifest_path));

        // Lock written after manifest → fresh.
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::write(&lock_path, "").unwrap();
        assert!(is_lock_fresh(&lock_path, &manifest_path));

        // Manifest touched after lock → stale.
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::write(&manifest_path, "changed").unwrap();
        assert!(!is_lock_fresh(&lock_path, &manifest_path));
    }
}
// ~/~ end
// ~/~ end
