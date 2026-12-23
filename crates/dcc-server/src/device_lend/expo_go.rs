//! Expo Go on a lent simulator: the app Expo projects open in. The one on
//! the simulator must be of the project's SDK, so the project's own server
//! says which, Expo's list says where it is, and it is downloaded once and
//! installed when the person says so. The copies Expo's CLI keeps on this
//! Mac are used first.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

const BUNDLE: &str = "host.exp.Exponent";
/// Expo's own list of its clients, the one its CLI reads.
const VERSIONS: &str = "https://api.expo.dev/v2/versions/latest";
const MANIFEST_WITHIN: Duration = Duration::from_secs(20);
const DOWNLOAD_WITHIN: Duration = Duration::from_secs(10 * 60);

/// `54.0.0` or `exposdk:54.0.0` → 54.
fn sdk(version: &str) -> Option<u32> {
    version
        .trim_start_matches("exposdk:")
        .split('.')
        .next()?
        .parse()
        .ok()
}

/// The project's SDK, in the manifest its server gives an iOS client.
fn sdk_of(manifest: &Value) -> Option<u32> {
    [
        &manifest["extra"]["expoClient"]["sdkVersion"],
        &manifest["sdkVersion"],
        &manifest["runtimeVersion"],
    ]
    .into_iter()
    .find_map(|version| sdk(version.as_str()?))
}

/// The SDK of the project served on `port` here.
pub async fn project_sdk(port: u16) -> Option<u32> {
    let manifest: Value = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}/"))
        .header("expo-platform", "ios")
        .header("accept", "application/expo+json,application/json")
        .timeout(MANIFEST_WITHIN)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    sdk_of(&manifest)
}

fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// The SDK of an Expo Go version: it starts with it since SDK 54
/// (`54.0.6`); before, `2.32.17` was SDK 52's.
fn sdk_of_client(version: &str) -> Option<u32> {
    let mut parts = version.split('.').map(|part| part.parse::<u32>().ok());
    match (parts.next()??, parts.next()??) {
        (2, minor) => Some(minor + 20),
        (major, _) => Some(major),
    }
}

/// The SDK an Expo Go build is for.
fn sdk_of_build(app: &Path) -> Option<u32> {
    let plist = app.join("Info.plist");
    let version = output(
        "plutil",
        &[
            "-extract",
            "CFBundleShortVersionString",
            "raw",
            "-o",
            "-",
            plist.to_str()?,
        ],
    )
    .ok()?;
    sdk_of_client(&version)
}

/// Whether `udid` has the Expo Go of this SDK. Blocking.
pub fn installed(udid: &str, wanted: u32) -> bool {
    output(
        "xcrun",
        &["simctl", "get_app_container", udid, BUNDLE, "app"],
    )
    .ok()
    .and_then(|app| sdk_of_build(Path::new(&app)))
        == Some(wanted)
}

/// Where Expo publishes the client of an SDK, and its version.
fn client_of(versions: &Value, wanted: u32) -> Option<(String, String)> {
    let versions = versions.get("data").unwrap_or(versions);
    let (_, entry) = versions["sdkVersions"]
        .as_object()?
        .iter()
        .find(|(version, _)| sdk(version) == Some(wanted))?;
    let url = entry["iosClientUrl"].as_str()?;
    let version = entry["iosClientVersion"].as_str()?;
    let plain = version
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    (url.starts_with("https://") && plain).then(|| (url.to_string(), version.to_string()))
}

/// A copy already on this Mac: DCC's or the Expo CLI's.
fn kept(home: &Path, wanted: u32) -> Option<PathBuf> {
    [".dcc/expo-go", ".expo/ios-simulator-app-cache"]
        .iter()
        .filter_map(|dir| std::fs::read_dir(home.join(dir)).ok())
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "app"))
        .find(|path| sdk_of_build(path) == Some(wanted))
}

async fn download(home: &Path, wanted: u32) -> Result<PathBuf, String> {
    let failed =
        |error: reqwest::Error| format!("Não deu para baixar o Expo Go: {}", error.without_url());
    let client = reqwest::Client::builder()
        .timeout(DOWNLOAD_WITHIN)
        .build()
        .map_err(failed)?;
    let versions: Value = client
        .get(VERSIONS)
        .send()
        .await
        .and_then(|answer| answer.error_for_status())
        .map_err(failed)?
        .json()
        .await
        .map_err(failed)?;
    let (url, version) = client_of(&versions, wanted)
        .ok_or_else(|| format!("O Expo não publica mais o Expo Go do SDK {wanted}."))?;
    let archive = client
        .get(url)
        .send()
        .await
        .and_then(|answer| answer.error_for_status())
        .map_err(failed)?
        .bytes()
        .await
        .map_err(failed)?;
    let dir = home.join(".dcc/expo-go");
    tokio::task::spawn_blocking(move || unpack(&dir, &version, &archive))
        .await
        .map_err(|error| error.to_string())?
}

/// The archive holds the app's own contents: they become `<name>.app`,
/// whole or not at all.
fn unpack(dir: &Path, version: &str, archive: &[u8]) -> Result<PathBuf, String> {
    let app = dir.join(format!("Expo-Go-{version}.app"));
    let partial = dir.join(format!("Expo-Go-{version}.partial"));
    let packed = dir.join(format!("Expo-Go-{version}.tar.gz"));
    let text = |error: std::io::Error| format!("Não deu para guardar o Expo Go: {error}");
    let _ = std::fs::remove_dir_all(&partial);
    std::fs::create_dir_all(&partial).map_err(text)?;
    std::fs::write(&packed, archive).map_err(text)?;
    let unpacked = output(
        "tar",
        &[
            "-xzf",
            &packed.to_string_lossy(),
            "-C",
            &partial.to_string_lossy(),
        ],
    );
    let _ = std::fs::remove_file(&packed);
    unpacked?;
    if !partial.join("Info.plist").is_file() {
        let _ = std::fs::remove_dir_all(&partial);
        return Err("O Expo Go baixado não veio inteiro.".into());
    }
    let _ = std::fs::remove_dir_all(&app);
    std::fs::rename(&partial, &app).map_err(text)?;
    Ok(app)
}

/// Lets `exp://` links open Expo Go without iOS asking "Abrir com…?" each
/// time, as Expo's CLI does; the question is iOS's, so failing is fine.
fn open_links_with_it(home: &Path, udid: &str) {
    let plist = home
        .join("Library/Developer/CoreSimulator/Devices")
        .join(udid)
        .join("data/Library/Preferences/com.apple.launchservices.schemeapproval.plist");
    let entry = format!("Add :com.apple.CoreSimulator.CoreSimulatorBridge--\\>exp string {BUNDLE}");
    let _ = output(
        "/usr/libexec/PlistBuddy",
        &["-c", &entry, &plist.to_string_lossy()],
    );
}

/// Before a project opens: Expo Go's introduction does not cover it, and
/// with `fresh` the running one is closed first, for a link to the project
/// it already shows brings back the code it had. Blocking; both may fail
/// (it was not running), and the project opens all the same.
pub fn before_open(udid: &str, fresh: bool) {
    if fresh {
        let _ = output("xcrun", &["simctl", "terminate", udid, BUNDLE]);
    }
    let _ = output(
        "xcrun",
        &[
            "simctl",
            "spawn",
            udid,
            "defaults",
            "write",
            BUNDLE,
            "EXKernelDisableNuxDefaultsKey",
            "-bool",
            "YES",
        ],
    );
}

/// Puts the SDK's Expo Go on `udid`, downloading it when this Mac has none.
pub async fn install(udid: &str, wanted: u32) -> Result<(), String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("sem pasta do usuário")?;
    let found = {
        let home = home.clone();
        tokio::task::spawn_blocking(move || kept(&home, wanted))
            .await
            .map_err(|error| error.to_string())?
    };
    let app = match found {
        Some(app) => app,
        None => download(&home, wanted).await?,
    };
    let udid = udid.to_string();
    tokio::task::spawn_blocking(move || {
        output(
            "xcrun",
            &["simctl", "install", &udid, &app.to_string_lossy()],
        )
        .map_err(|error| format!("O simulador não instalou o Expo Go: {error}"))?;
        open_links_with_it(&home, &udid);
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_projects_server_says_its_sdk() {
        let served = json!({"runtimeVersion": "exposdk:54.0.0",
            "extra": {"expoClient": {"sdkVersion": "54.0.0"}}});
        assert_eq!(sdk_of(&served), Some(54));
        assert_eq!(
            sdk_of(&json!({"runtimeVersion": "exposdk:55.0.0"})),
            Some(55)
        );
        assert_eq!(sdk_of(&json!({"runtimeVersion": "abc"})), None);
        assert_eq!(sdk_of_client("54.0.6"), Some(54));
        assert_eq!(sdk_of_client("2.32.17"), Some(52));
        assert_eq!(sdk_of_client("abc"), None);
    }

    #[test]
    fn the_client_of_the_same_sdk_is_taken_from_expos_list() {
        let list = json!({"data": {"sdkVersions": {
            "54.0.0": {"iosClientUrl": "https://example.test/54.tar.gz", "iosClientVersion": "54.0.6"},
            "53.0.0": {"iosClientUrl": "http://example.test/53.tar.gz", "iosClientVersion": "2.33.1"},
            "52.0.0": {"iosClientUrl": "https://example.test/52.tar.gz", "iosClientVersion": "../x"},
        }}});
        assert_eq!(
            client_of(&list, 54),
            Some(("https://example.test/54.tar.gz".into(), "54.0.6".into()))
        );
        assert_eq!(client_of(&list, 53), None, "only over https");
        assert_eq!(client_of(&list, 52), None, "a version is not a path");
        assert_eq!(client_of(&list, 40), None);
    }

    #[test]
    fn a_broken_archive_leaves_no_app_behind() {
        let dir = tempfile::tempdir().unwrap();
        assert!(unpack(dir.path(), "54.0.6", b"not an archive").is_err());
        assert!(!dir.path().join("Expo-Go-54.0.6.app").exists());
    }
}
