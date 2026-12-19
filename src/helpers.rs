//! Installs and updates the helper programs extensions share (CloakBrowser and FFmpeg).
//! Builds come from Flacora's Dependencies releases and are checked against the size and
//! SHA-256 GitHub publishes for each asset. Extensions use the newest installed version.

use crate::store::Paths;
use flate2::read::GzDecoder;
use reqwest::blocking::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

const RELEASES: &str = "https://api.github.com/repos/spotbye/Dependencies/releases?per_page=100";
/// Only assets under this prefix are downloaded.
const DOWNLOADS: &str = "https://github.com/spotbye/Dependencies/releases/download/";
const MAX_LISTING: u64 = 8 << 20;

const BROWSER_EXECUTABLE: &str = if cfg!(windows) {
    "chrome.exe"
} else if cfg!(target_os = "macos") {
    "Chromium.app/Contents/MacOS/Chromium"
} else {
    "chrome"
};
const FFMPEG: &str = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
const FFPROBE: &str = if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" };

/// Archive name suffix of this platform's CloakBrowser build.
const BROWSER_PLATFORM: Option<&str> = if cfg!(all(windows, target_arch = "x86_64")) {
    Some("windows-x64.zip")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("linux-x64.tar.gz")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("linux-arm64.tar.gz")
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("darwin-arm64.tar.gz")
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some("darwin-x64.tar.gz")
} else {
    None
};

/// Archive name suffix of this platform's FFmpeg build.
const FFMPEG_PLATFORM: Option<&str> = if cfg!(all(windows, target_arch = "x86_64")) {
    Some("windows")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("linux-amd64")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("linux-arm64v8")
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("macos-arm64")
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some("macos-amd64")
} else {
    None
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Helper {
    Ffmpeg,
    Browser,
}

impl Helper {
    pub fn name(self) -> &'static str {
        match self {
            Helper::Ffmpeg => "FFmpeg",
            Helper::Browser => "CloakBrowser",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub version: String,
    pub assets: Vec<Asset>,
}

/// Newest published build of each helper for this platform.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Latest {
    pub ffmpeg: Option<Build>,
    pub browser: Option<Build>,
}

impl Latest {
    pub fn get(&self, helper: Helper) -> Option<&Build> {
        match helper {
            Helper::Ffmpeg => self.ffmpeg.as_ref(),
            Helper::Browser => self.browser.as_ref(),
        }
    }
}

pub fn version_key(version: &str) -> Vec<u64> {
    version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

fn is_version(version: &str) -> bool {
    !version.is_empty() && version.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// True when `latest` is a newer version than `installed`.
pub fn is_newer(latest: &str, installed: &str) -> bool {
    version_key(latest) > version_key(installed)
}

pub fn check() -> Result<Latest, String> {
    let client = crate::store::client()?;
    let response = client.get(RELEASES)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|_| "Could not reach GitHub to check helper updates.".to_owned())?;
    if !response.status().is_success() {
        return Err(format!("GitHub returned HTTP {} for helper updates. Try again later.", response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    response.take(MAX_LISTING + 1).read_to_end(&mut bytes)
        .map_err(|_| "Could not read the helper releases.".to_owned())?;
    if bytes.len() as u64 > MAX_LISTING {
        return Err("The helper release listing is too large.".into());
    }
    let json: Value = serde_json::from_slice(&bytes).map_err(|_| "GitHub returned invalid helper releases.".to_owned())?;
    Ok(latest(&json, FFMPEG_PLATFORM, BROWSER_PLATFORM))
}

/// Picks the newest build of each helper from a GitHub release listing.
fn latest(json: &Value, ffmpeg_platform: Option<&str>, browser_platform: Option<&str>) -> Latest {
    let releases: Vec<(&str, Vec<Asset>)> = json.as_array().into_iter().flatten()
        .filter(|release| release["draft"] != true && release["prerelease"] != true)
        .filter_map(|release| Some((release["tag_name"].as_str()?, assets(release))))
        .collect();
    let newest = |builds: Vec<Build>| builds.into_iter().max_by(|a, b| version_key(&a.version).cmp(&version_key(&b.version)));
    let ffmpeg = ffmpeg_platform.and_then(|platform| newest(releases.iter().filter_map(|(tag, assets)| {
        let version = tag.strip_prefix("FFmpeg-").filter(|v| is_version(v))?;
        let find = |tool: &str| assets.iter().find(|asset| asset.name == format!("{tool}-{platform}.zip")).cloned();
        Some(Build { version: version.to_owned(), assets: vec![find("ffmpeg")?, find("ffprobe")?] })
    }).collect()));
    let browser = browser_platform.and_then(|platform| newest(releases.iter()
        .filter(|(tag, _)| tag.starts_with("CloakBrowser-"))
        .flat_map(|(_, assets)| assets)
        .filter_map(|asset| {
            let version = asset.name.strip_prefix("cloakbrowser-")?.strip_suffix(platform)?.strip_suffix('-')?;
            is_version(version).then(|| Build { version: version.to_owned(), assets: vec![asset.clone()] })
        })
        .collect()));
    Latest { ffmpeg, browser }
}

fn assets(release: &Value) -> Vec<Asset> {
    release["assets"].as_array().into_iter().flatten().filter_map(|asset| {
        let url = asset["browser_download_url"].as_str()?;
        let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
        let name = asset["name"].as_str()?;
        let size = asset["size"].as_u64()?;
        let valid = url.starts_with(DOWNLOADS) && size > 0 && sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        valid.then(|| Asset { name: name.to_owned(), url: url.to_owned(), size, sha256: sha256.to_ascii_lowercase() })
    }).collect()
}

/// Folder holding a helper's installs, and the name prefix of each `<prefix><version>` install.
fn location(paths: &Paths, helper: Helper) -> (PathBuf, &'static str) {
    match helper {
        Helper::Ffmpeg => (paths.root.join("ffmpeg"), "ffmpeg-"),
        Helper::Browser => (paths.browser(), "chromium-"),
    }
}

/// Complete installs of `helper`, newest first, as (version, folder).
pub fn installed(paths: &Paths, helper: Helper) -> Vec<(String, PathBuf)> {
    let (root, prefix) = location(paths, helper);
    let mut found: Vec<(String, PathBuf)> = fs::read_dir(root).into_iter().flatten().flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let version = name.to_str()?.strip_prefix(prefix)?.to_owned();
            let dir = entry.path();
            let complete = match helper {
                Helper::Ffmpeg => dir.join(FFMPEG).is_file() && dir.join(FFPROBE).is_file(),
                Helper::Browser => dir.join(BROWSER_EXECUTABLE).is_file(),
            };
            (is_version(&version) && complete).then_some((version, dir))
        })
        .collect();
    found.sort_by_key(|(version, _)| std::cmp::Reverse(version_key(version)));
    found
}

/// Downloads, verifies and unpacks `build`; returns its version.
pub fn install(paths: &Paths, helper: Helper, build: &Build, mut progress: impl FnMut(u64, u64)) -> Result<String, String> {
    let (root, prefix) = location(paths, helper);
    let fail = |error: &dyn std::fmt::Display| format!("Could not install {} {}: {error}", helper.name(), build.version);
    fs::create_dir_all(&root).map_err(|e| fail(&e))?;
    // Extensions take the same lock before they install a missing helper.
    let lock = fs::OpenOptions::new().create(true).read(true).write(true).truncate(false)
        .open(root.join(".install.lock")).map_err(|e| fail(&e))?;
    lock.lock().map_err(|e| fail(&e))?;
    if installed(paths, helper).iter().any(|(version, _)| *version == build.version) {
        return Ok(build.version.clone());
    }
    let staging = tempfile::Builder::new().prefix(&format!("{prefix}{}.", build.version)).suffix(".tmp")
        .tempdir_in(&root).map_err(|e| fail(&e))?;
    let client = Client::builder()
        .https_only(true)
        .user_agent(concat!("Flacora/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(60 * 60))
        .build()
        .map_err(|e| fail(&e))?;
    let total: u64 = build.assets.iter().map(|asset| asset.size).sum();
    let mut done = 0;
    for asset in &build.assets {
        let mut archive = tempfile::tempfile_in(&root).map_err(|e| fail(&e))?;
        download(&client, asset, &mut archive, |n| progress(done + n, total)).map_err(|e| fail(&e))?;
        done += asset.size;
        archive.rewind().map_err(|e| fail(&e))?;
        unpack(helper, asset, archive, staging.path()).map_err(|e| fail(&e))?;
    }
    let dir = root.join(format!("{prefix}{}", build.version));
    let mut attempt = 0;
    loop {
        match fs::rename(staging.path(), &dir) {
            Ok(()) => {
                let _ = staging.keep();
                return Ok(build.version.clone());
            }
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied && attempt < 4 => {
                attempt += 1;
                sleep(Duration::from_millis(250 * attempt));
            }
            Err(error) => return Err(fail(&error)),
        }
    }
}

fn download(client: &Client, asset: &Asset, file: &mut File, progress: impl FnMut(u64)) -> Result<(), String> {
    let response = client.get(&asset.url).send().and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
    if response.content_length().is_some_and(|size| size != asset.size) {
        return Err(format!("{} has an unexpected size", asset.name));
    }
    copy_verified(response, asset, file, progress)?;
    file.sync_all().map_err(|e| e.to_string())
}

fn copy_verified(mut reader: impl Read, asset: &Asset, file: &mut impl Write, mut progress: impl FnMut(u64)) -> Result<(), String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    let mut done = 0u64;
    loop {
        let read = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        done += read as u64;
        if done > asset.size {
            return Err(format!("{} is larger than expected", asset.name));
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(|e| e.to_string())?;
        progress(done);
    }
    if done != asset.size {
        return Err(format!("{} is incomplete", asset.name));
    }
    if format!("{:x}", hasher.finalize()) != asset.sha256 {
        return Err(format!("{} failed its SHA-256 check", asset.name));
    }
    Ok(())
}

fn unpack(helper: Helper, asset: &Asset, archive: File, target: &Path) -> Result<(), String> {
    match helper {
        Helper::Browser if asset.name.ends_with(".zip") => {
            zip::ZipArchive::new(archive).and_then(|mut zip| zip.extract(target)).map_err(|e| e.to_string())?;
        }
        Helper::Browser => {
            let mut tar = tar::Archive::new(GzDecoder::new(archive));
            tar.set_unpack_xattrs(false);
            tar.unpack(target).map_err(|e| e.to_string())?;
        }
        Helper::Ffmpeg => {
            let executable = if asset.name.starts_with("ffprobe-") { FFPROBE } else { FFMPEG };
            let mut zip = zip::ZipArchive::new(archive).map_err(|e| e.to_string())?;
            let mut entry = zip.by_name(executable).map_err(|e| e.to_string())?;
            let mut file = File::create(target.join(executable)).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
            file.sync_all().map_err(|e| e.to_string())?;
        }
    }
    let executable = match helper {
        Helper::Browser => BROWSER_EXECUTABLE,
        Helper::Ffmpeg if asset.name.starts_with("ffprobe-") => FFPROBE,
        Helper::Ffmpeg => FFMPEG,
    };
    if target.join(executable).is_file() { Ok(()) } else { Err(format!("{executable} is missing from {}", asset.name)) }
}

/// Removes staging folders of interrupted installs, every install of `helper` but the
/// newest, and for CloakBrowser the extension profiles of removed versions.
/// Run it before any extension starts; folders still in use are skipped.
pub fn remove_old(paths: &Paths, helper: Helper) {
    let (root, prefix) = location(paths, helper);
    // An install in progress holds the lock and owns its staging folder.
    let lock = fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(root.join(".install.lock"));
    if lock.is_ok_and(|file| file.try_lock().is_ok()) {
        for entry in fs::read_dir(&root).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let staging = name.to_str().is_some_and(|n| n.starts_with(prefix) && n.ends_with(".tmp"));
            if staging && entry.path().is_dir() {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
    let mut installs = installed(paths, helper).into_iter();
    let Some((newest, _)) = installs.next() else { return };
    for (_, dir) in installs {
        let _ = fs::remove_dir_all(dir);
    }
    if helper == Helper::Browser {
        let data = paths.root.join("data");
        for profiles in fs::read_dir(data).into_iter().flatten().flatten().map(|entry| entry.path().join("cloakbrowser")) {
            for entry in fs::read_dir(profiles).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let old = name.to_str().and_then(|n| n.strip_prefix("profile-"))
                    .is_some_and(|version| is_version(version) && version != newest);
                if old && entry.path().is_dir() {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asset(release: &str, name: &str) -> Value {
        json!({"name": name, "size": 10, "digest": format!("sha256:{}", "a".repeat(64)),
            "browser_download_url": format!("{DOWNLOADS}{release}/{name}")})
    }

    #[test]
    fn finds_the_newest_published_build_of_each_helper() {
        let listing = json!([
            {"tag_name": "CloakBrowser-159.0.8154.58.1", "assets": [
                asset("CloakBrowser-159.0.8154.58.1", "cloakbrowser-159.0.8154.58.1-windows-x64.zip")]},
            {"tag_name": "FFmpeg-9.1", "assets": [asset("FFmpeg-9.1", "ffmpeg-windows.zip"), asset("FFmpeg-9.1", "ffprobe-windows.zip")]},
            {"tag_name": "FFmpeg-9.2", "assets": [asset("FFmpeg-9.2", "ffmpeg-windows.zip")]},
            {"tag_name": "FFmpeg-9.3", "prerelease": true, "assets": [asset("FFmpeg-9.3", "ffmpeg-windows.zip"), asset("FFmpeg-9.3", "ffprobe-windows.zip")]},
            {"tag_name": "CloakBrowser-145.0.7632", "assets": [
                asset("CloakBrowser-145.0.7632", "cloakbrowser-145.0.7632.159.7-windows-x64.zip"),
                asset("CloakBrowser-145.0.7632", "cloakbrowser-145.0.7632.109.2-darwin-arm64.tar.gz"),
                {"name": "cloakbrowser-999.0-linux-x64.tar.gz", "size": 10, "digest": null,
                 "browser_download_url": format!("{DOWNLOADS}x/cloakbrowser-999.0-linux-x64.tar.gz")}]}
        ]);
        let windows = latest(&listing, Some("windows"), Some("windows-x64.zip"));
        assert_eq!(windows.ffmpeg.as_ref().unwrap().version, "9.1");
        assert_eq!(windows.ffmpeg.unwrap().assets.len(), 2);
        assert_eq!(windows.browser.unwrap().version, "159.0.8154.58.1");
        let mac = latest(&listing, Some("macos-arm64"), Some("darwin-arm64.tar.gz"));
        assert_eq!((mac.ffmpeg, mac.browser.unwrap().version.as_str()), (None, "145.0.7632.109.2"));
        assert_eq!(latest(&listing, None, Some("linux-x64.tar.gz")), Latest::default());
        assert!(is_newer("159.0.8154.58.1", "145.0.7632.159.7") && is_newer("9.10", "9.9") && !is_newer("9.1", "9.1"));
    }

    #[test]
    fn rejects_downloads_that_do_not_match_the_published_digest() {
        let body = b"helper bytes";
        let good = format!("{:x}", Sha256::digest(body));
        let asset = |size, sha256: &str| Asset { name: "a.zip".into(), url: String::new(), size, sha256: sha256.into() };
        let mut out = Vec::new();
        copy_verified(&body[..], &asset(body.len() as u64, &good), &mut out, |_| {}).unwrap();
        assert_eq!(out, body);
        assert!(copy_verified(&body[..], &asset(body.len() as u64, &"0".repeat(64)), &mut Vec::new(), |_| {}).is_err());
        assert!(copy_verified(&body[..], &asset(5, &good), &mut Vec::new(), |_| {}).is_err());
        assert!(copy_verified(&body[..], &asset(50, &good), &mut Vec::new(), |_| {}).is_err());
    }

    #[test]
    fn keeps_only_the_newest_install_and_its_profiles() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths { root: root.path().to_path_buf() };
        for version in ["145.0.7632.159.7", "159.0.8154.58.1"] {
            let exe = paths.browser().join(format!("chromium-{version}")).join(BROWSER_EXECUTABLE);
            fs::create_dir_all(exe.parent().unwrap()).unwrap();
            fs::write(exe, b"").unwrap();
            fs::create_dir_all(paths.data("squigly").join("cloakbrowser").join(format!("profile-{version}"))).unwrap();
        }
        fs::create_dir_all(paths.data("squigly").join("cloakbrowser").join("profile-custom-0123")).unwrap();
        let staging = paths.browser().join("chromium-160.0.1.abc.tmp");
        fs::create_dir_all(&staging).unwrap();
        for version in ["9.0", "9.1"] {
            let dir = root.path().join("ffmpeg").join(format!("ffmpeg-{version}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(FFMPEG), b"").unwrap();
            fs::write(dir.join(FFPROBE), b"").unwrap();
        }
        assert_eq!(installed(&paths, Helper::Ffmpeg)[0].0, "9.1");
        remove_old(&paths, Helper::Browser);
        remove_old(&paths, Helper::Ffmpeg);
        let versions = |helper| installed(&paths, helper).into_iter().map(|(v, _)| v).collect::<Vec<_>>();
        assert_eq!(versions(Helper::Browser), ["159.0.8154.58.1"]);
        assert_eq!(versions(Helper::Ffmpeg), ["9.1"]);
        let profiles = paths.data("squigly").join("cloakbrowser");
        assert!(profiles.join("profile-159.0.8154.58.1").is_dir());
        assert!(!profiles.join("profile-145.0.7632.159.7").exists());
        assert!(profiles.join("profile-custom-0123").is_dir());
        assert!(!staging.exists());
    }

    /// Installs the newest published helpers from GitHub: `cargo test -- --ignored live`.
    #[test]
    #[ignore = "downloads several hundred MB from GitHub"]
    fn live_installs_the_newest_published_helpers() {
        let root = std::env::var_os("FLACORA_LIVE_HOME").map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("flacora-helpers-live"));
        let paths = Paths { root };
        let latest = check().unwrap();
        for helper in [Helper::Ffmpeg, Helper::Browser] {
            let build = latest.get(helper).expect("a published build for this platform");
            let mut last = 0;
            let version = install(&paths, helper, build, |done, total| {
                assert!(done >= last && done <= total);
                last = done;
            }).unwrap();
            assert_eq!(installed(&paths, helper)[0].0, version);
            println!("{} {version} installed", helper.name());
        }
        let ffmpeg = installed(&paths, Helper::Ffmpeg)[0].1.join(FFMPEG);
        let output = std::process::Command::new(ffmpeg).arg("-version").output().unwrap();
        assert!(output.status.success());
        println!("{}", String::from_utf8_lossy(&output.stdout).lines().next().unwrap_or_default());
    }
}
