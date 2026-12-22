//! What the in-app updater (`src/components/AppUpdate.tsx`) needs to know about this copy.

use crate::portable;
use serde_json::Value;

/// End of the updater endpoint; the part before it is the releases page of the repository.
const LATEST_JSON: &str = "/latest/download/latest.json";

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    name: String,
    version: String,
    /// The updater can replace this copy. Otherwise (portable build, .deb / .rpm) a new version
    /// is only offered as a link to the release page.
    self_update: bool,
    releases_url: String,
    /// Where the portable build keeps its data, `null` for other copies.
    portable_dir: Option<String>,
}

/// `None` when the app has no in-app updates: on phones, or when they are not set up in
/// `tauri.conf.json` (the public key is empty in the template).
#[tauri::command]
pub fn update_info(app: tauri::AppHandle) -> Option<UpdateInfo> {
    if cfg!(mobile) {
        return None;
    }
    let releases_url = releases_url(app.config().plugins.0.get("updater")?)?;
    let package = app.package_info();
    let portable_dir = portable::data_dir();
    let replaceable = !cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some();
    Some(UpdateInfo {
        name: package.name.clone(),
        version: package.version.to_string(),
        self_update: replaceable && portable_dir.is_none(),
        releases_url,
        portable_dir: portable_dir.map(|dir| dir.to_string_lossy().into_owned()),
    })
}

/// Releases page taken from the updater config, so the repository is only written down once.
fn releases_url(updater: &Value) -> Option<String> {
    if updater["pubkey"].as_str()?.is_empty() {
        return None;
    }
    let endpoint = updater["endpoints"][0].as_str()?;
    endpoint.strip_suffix(LATEST_JSON).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::releases_url;
    use serde_json::json;

    const ENDPOINT: &str = "https://github.com/me/my-app/releases/latest/download/latest.json";

    #[test]
    fn releases_page_comes_from_the_endpoint() {
        let config = json!({ "pubkey": "key", "endpoints": [ENDPOINT] });
        assert_eq!(
            releases_url(&config).as_deref(),
            Some("https://github.com/me/my-app/releases")
        );
    }

    #[test]
    fn updates_are_off_until_set_up() {
        assert_eq!(
            releases_url(&json!({ "pubkey": "", "endpoints": [ENDPOINT] })),
            None
        );
        assert_eq!(
            releases_url(&json!({ "pubkey": "key", "endpoints": [] })),
            None
        );
        assert_eq!(releases_url(&json!({})), None);
    }
}
