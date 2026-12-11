//! Updates from GitHub Releases: find a newer release, download this platform's binary, check
//! its SHA-256 against the release's checksum file, and swap it in for the running one. The new
//! version starts on the next launch, or now through "Restart to update".

use sha2::{Digest, Sha256};

pub const REPO: &str = "lassejlv/runtion";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The release asset built for this OS and CPU, as the release workflow names it.
pub fn asset_name() -> Option<String> {
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        ("windows", "aarch64") => "aarch64-pc-windows-msvc",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        _ => return None,
    };
    let suffix = if cfg!(windows) {
        ".exe"
    } else if cfg!(target_os = "macos") {
        ".app.zip"
    } else {
        ""
    };
    Some(format!("runtion-{target}{suffix}"))
}

/// "v1.10.2" as (1, 10, 2). Anything after a "-" (a pre-release) is ignored.
pub fn parse_version(tag: &str) -> Option<(u64, u64, u64)> {
    let core = tag
        .trim()
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
        parts.next().flatten().unwrap_or(0),
    ))
}

pub fn is_newer(tag: &str, current: &str) -> bool {
    matches!((parse_version(tag), parse_version(current)), (Some(a), Some(b)) if a > b)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    binary: String,
    checksum: String,
}

fn agent() -> ureq::Agent {
    crate::notion::agent(300)
}

/// The latest release, when it's newer than this build and has a binary for this platform.
pub fn check() -> Result<Option<Release>, String> {
    let Some(name) = asset_name() else {
        return Err("There are no builds for this platform.".into());
    };
    let mut res = agent()
        .get(&format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .header("User-Agent", &format!("runtion/{VERSION}"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| "Couldn't reach GitHub to check for updates.".to_owned())?;
    match res.status().as_u16() {
        404 => return Ok(None),
        s if s >= 400 => return Err(format!("GitHub answered {s} when checking for updates.")),
        _ => {}
    }
    let v: serde_json::Value = res.body_mut().read_json().map_err(|e| e.to_string())?;
    let tag = v["tag_name"].as_str().unwrap_or_default();
    if !is_newer(tag, VERSION)
        || v["draft"].as_bool() == Some(true)
        || v["prerelease"].as_bool() == Some(true)
    {
        return Ok(None);
    }
    let url = |want: &str| {
        v["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a["name"] == want)
            .and_then(|a| a["browser_download_url"].as_str())
            .map(str::to_owned)
    };
    match (url(&name), url(&format!("{name}.sha256"))) {
        (Some(binary), Some(checksum)) => Ok(Some(Release {
            version: tag.trim_start_matches('v').to_owned(),
            binary,
            checksum,
        })),
        _ => Ok(None),
    }
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut res = agent()
        .get(url)
        .header("User-Agent", &format!("runtion/{VERSION}"))
        .call()
        .map_err(|e| format!("The download failed: {e}"))?;
    if res.status().as_u16() >= 400 {
        return Err(format!("The download answered {}.", res.status().as_u16()));
    }
    res.body_mut()
        .with_config()
        .limit(512 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("The download failed: {e}"))
}

/// Whether `bytes` hash to the hex digest at the start of a `sha256sum` line.
pub fn checksum_matches(bytes: &[u8], sum_file: &str) -> bool {
    let want = sum_file
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let got: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    want.len() == 64 && want == got
}

/// Downloads the release's binary, checks it, and puts it in place of the running one.
pub fn install(release: &Release) -> Result<(), String> {
    let bytes = download(&release.binary)?;
    let sum = String::from_utf8(download(&release.checksum)?)
        .map_err(|_| "The checksum file isn't text.".to_owned())?;
    if !checksum_matches(&bytes, &sum) {
        return Err("The download didn't match its checksum, so it wasn't installed.".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    let installed = {
        let bundle = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .ok_or("Runtion isn't running from its app bundle, so it can't update itself.")?;
        replace_bundle(bundle, &bytes, true)
    };
    #[cfg(not(target_os = "macos"))]
    let installed = replace_binary(&exe, &bytes);
    installed
}

#[cfg(not(target_os = "macos"))]
fn replace_binary(exe: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let dir = exe.parent().ok_or("The app's folder couldn't be found.")?;
    let staged = dir.join(format!(".runtion-update-{}", std::process::id()));
    std::fs::write(&staged, bytes).map_err(|e| {
        format!("Couldn't write the update next to the app ({e}). Is its folder writable?")
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
    }
    let swapped =
        self_replace::self_replace(&staged).map_err(|e| format!("Couldn't replace the app: {e}"));
    let _ = std::fs::remove_file(&staged);
    swapped
}

/// macOS: unpacks the release's signed, notarized app next to the running one, checks its
/// signature, and swaps the whole bundle, so the installed app stays sealed and Gatekeeper keeps
/// trusting it. The running process carries on from the old files until it restarts.
#[cfg(target_os = "macos")]
pub fn replace_bundle(bundle: &std::path::Path, zip: &[u8], verify: bool) -> Result<(), String> {
    use std::process::Command;
    let parent = bundle
        .parent()
        .ok_or("The app's folder couldn't be found.")?;
    let work = parent.join(format!(".runtion-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| {
        format!("Couldn't unpack the update next to the app ({e}). Is its folder writable?")
    })?;
    let cleanup = |r: Result<(), String>| {
        let _ = std::fs::remove_dir_all(&work);
        r
    };
    let archive = work.join("update.zip");
    if let Err(e) = std::fs::write(&archive, zip) {
        return cleanup(Err(format!("Couldn't write the update: {e}")));
    }
    let unpack = work.join("unpacked");
    let ok = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(&archive)
        .arg(&unpack)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return cleanup(Err("Couldn't unpack the update.".into()));
    }
    let Some(new_app) = std::fs::read_dir(&unpack).ok().and_then(|d| {
        d.flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "app"))
    }) else {
        return cleanup(Err("The update has no app in it.".into()));
    };
    if verify {
        let signed = Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&new_app)
            .status()
            .is_ok_and(|s| s.success());
        if !signed {
            return cleanup(Err(
                "The update's signature didn't check out, so it wasn't installed.".into(),
            ));
        }
    }
    let old = work.join("previous.app");
    if let Err(e) = std::fs::rename(bundle, &old) {
        return cleanup(Err(format!("Couldn't move the old app aside: {e}")));
    }
    if let Err(e) = std::fs::rename(&new_app, bundle) {
        let _ = std::fs::rename(&old, bundle);
        return cleanup(Err(format!("Couldn't put the new app in place: {e}")));
    }
    cleanup(Ok(()))
}

/// Whether this build updates itself: release builds, unless RUNTION_NO_UPDATE is set.
pub fn enabled() -> bool {
    !cfg!(debug_assertions)
        && std::env::var_os("RUNTION_NO_UPDATE").is_none()
        && asset_name().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number_not_text() {
        assert!(is_newer("v0.10.0", "0.9.3"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0-beta.2", "0.1.0"));
        assert!(!is_newer("nightly", "0.1.0"));
        assert_eq!(parse_version("v2"), Some((2, 0, 0)));
    }

    #[test]
    fn checksums_are_checked_against_sha256sum_lines() {
        let sum = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824  runtion-x86_64-unknown-linux-gnu\n";
        assert!(checksum_matches(b"hello", sum));
        assert!(!checksum_matches(b"hello!", sum));
        assert!(!checksum_matches(b"hello", ""));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_whole_app_bundle_is_swapped() {
        use std::process::Command;
        let root = std::env::temp_dir().join(format!("runtion-bundle-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let make = |dir: &std::path::Path, version: &str| {
            let macos = dir.join("Runtion.app/Contents/MacOS");
            std::fs::create_dir_all(&macos).unwrap();
            std::fs::write(macos.join("runtion"), version).unwrap();
        };
        make(&root.join("installed"), "old");
        make(&root.join("release"), "new");
        let zip = root.join("release.zip");
        assert!(
            Command::new("/usr/bin/ditto")
                .args(["-c", "-k", "--keepParent"])
                .arg(root.join("release/Runtion.app"))
                .arg(&zip)
                .status()
                .unwrap()
                .success()
        );
        let bundle = root.join("installed/Runtion.app");
        replace_bundle(&bundle, &std::fs::read(&zip).unwrap(), false)
            .expect("the bundle is replaced");
        assert_eq!(
            std::fs::read_to_string(bundle.join("Contents/MacOS/runtion")).unwrap(),
            "new"
        );
        let leftovers: Vec<_> = std::fs::read_dir(root.join("installed"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(
            leftovers.len(),
            1,
            "only the new app is left: {leftovers:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn every_release_platform_has_an_asset_name() {
        let name = asset_name().expect("this platform is released");
        assert!(name.starts_with("runtion-"));
    }
}
