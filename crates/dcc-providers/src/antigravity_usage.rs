//! How much of the Antigravity sign-in's Gemini quota is left. The official
//! runtime reads it the same way: it renews an access token from the profile's
//! saved Google sign-in, asks `loadCodeAssist` which backend serves the plan
//! (consumer plans live on the daily endpoint), then `fetchAvailableModels`,
//! whose agent models carry `quotaInfo`. Every Gemini agent model shares one
//! bucket, so the window is the tightest of them. Claude models offered through
//! Antigravity are left out on purpose: the Gemini quota is the one that stops
//! a task.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};

use dcc_core::{
    domain::provider::{
        ProviderAccountUsage, ProviderAccountUsageState, ProviderId, ProviderUsageWindow,
    },
    CoreError, Result,
};

const TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
const PROD_ENDPOINT: &str = "https://cloudcode-pa.googleapis.com";
const DAILY_ENDPOINT: &str = "https://daily-cloudcode-pa.googleapis.com";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Renew a little before Google's hour runs out.
const TOKEN_MARGIN: Duration = Duration::from_secs(120);

#[derive(Deserialize)]
struct SavedSignIn {
    client_id: String,
    client_secret: String,
    refresh_token: String,
    #[serde(default)]
    token_uri: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
}

#[derive(Clone)]
struct Session {
    refresh_token: String,
    access_token: String,
    expires_at: Instant,
    endpoint: String,
    project: String,
    plan: Option<String>,
}

fn sessions() -> &'static Mutex<HashMap<PathBuf, Session>> {
    static SESSIONS: OnceLock<Mutex<HashMap<PathBuf, Session>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `Ok(None)` when the profile has no Google sign-in yet.
pub(crate) async fn read(profile: &Path) -> Result<Option<ProviderAccountUsage>> {
    let Some(saved) = saved_sign_in(profile)? else {
        return Ok(None);
    };
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(user_agent())
        .build()
        .map_err(|error| failed(format!("could not build the usage client: {error}")))?;
    let session = session(&client, profile, saved).await?;
    if session.project.is_empty() {
        return Ok(None);
    }
    let models = post(
        &client,
        &session,
        "fetchAvailableModels",
        json!({ "project": session.project }),
    )
    .await?;
    Ok(gemini_window(&models).map(|window| ProviderAccountUsage {
        provider_id: ProviderId("antigravity".into()),
        state: ProviderAccountUsageState::Available,
        windows: vec![window],
        reset_credits: None,
        plan_type: session.plan.clone(),
        extras: Vec::new(),
        updated_at: Utc::now().to_rfc3339(),
        is_cached: false,
    }))
}

fn saved_sign_in(profile: &Path) -> Result<Option<SavedSignIn>> {
    let path = profile.join("antigravity-acp/acp_token.json");
    let Ok(raw) = std::fs::read(&path) else {
        return Ok(None);
    };
    let saved: SavedSignIn = serde_json::from_slice(&raw)
        .map_err(|error| failed(format!("the saved Google sign-in is unreadable: {error}")))?;
    // The secrets only ever go to Google's own token endpoint.
    if saved
        .token_uri
        .as_deref()
        .is_some_and(|uri| uri != TOKEN_URI)
    {
        return Err(failed("the saved Google sign-in names an unknown token endpoint"));
    }
    if saved.refresh_token.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(saved))
}

/// The cached token, endpoint and plan, renewed when the hour runs out or the
/// person signed in again.
async fn session(
    client: &reqwest::Client,
    profile: &Path,
    saved: SavedSignIn,
) -> Result<Session> {
    let cached = sessions()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(profile)
        .cloned();
    if let Some(cached) = cached.filter(|cached| {
        cached.refresh_token == saved.refresh_token
            && cached.expires_at > Instant::now() + TOKEN_MARGIN
    }) {
        return Ok(cached);
    }

    let response = client
        .post(TOKEN_URI)
        .form(&[
            ("client_id", saved.client_id.as_str()),
            ("client_secret", saved.client_secret.as_str()),
            ("refresh_token", saved.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|error| failed(format!("Google sign-in renewal failed: {error}")))?;
    let status = response.status();
    if !status.is_success() {
        return Err(failed(format!(
            "Google refused to renew the sign-in (HTTP {status}); connect Antigravity again"
        )));
    }
    let token: Value = response
        .json()
        .await
        .map_err(|error| failed(format!("invalid Google token response: {error}")))?;
    let access_token = token
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| failed("Google returned no access token"))?
        .to_string();
    let expires_in = token.get("expires_in").and_then(Value::as_u64).unwrap_or(0);

    let mut session = Session {
        refresh_token: saved.refresh_token,
        access_token,
        expires_at: Instant::now() + Duration::from_secs(expires_in),
        endpoint: PROD_ENDPOINT.into(),
        project: String::new(),
        plan: None,
    };
    let load = post(
        client,
        &session,
        "loadCodeAssist",
        json!({ "metadata": { "ideType": "ANTIGRAVITY" } }),
    )
    .await?;
    let paid = load.get("paidTier");
    let gcp_terms = paid
        .and_then(|tier| tier.get("usesGcpTos"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !gcp_terms {
        session.endpoint = DAILY_ENDPOINT.into();
    }
    session.plan = paid
        .and_then(|tier| tier.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    session.project = saved
        .project_id
        .filter(|project| !project.trim().is_empty())
        .or_else(|| {
            load.get("cloudaicompanionProject")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();

    sessions()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(profile.to_path_buf(), session.clone());
    Ok(session)
}

async fn post(
    client: &reqwest::Client,
    session: &Session,
    method: &str,
    body: Value,
) -> Result<Value> {
    let response = client
        .post(format!("{}/v1internal:{method}", session.endpoint))
        .bearer_auth(&session.access_token)
        .json(&body)
        .send()
        .await
        .map_err(|error| failed(format!("{method} failed: {error}")))?;
    let status = response.status();
    if !status.is_success() {
        return Err(failed(format!("{method} returned HTTP {status}")));
    }
    response
        .json()
        .await
        .map_err(|error| failed(format!("invalid {method} response: {error}")))
}

/// The tightest Gemini agent model. A `quotaInfo` without
/// `remainingFraction` is an empty bucket (proto3 leaves zero out).
fn gemini_window(response: &Value) -> Option<ProviderUsageWindow> {
    let models = response.get("models")?.as_object()?;
    let mut ids: Vec<&str> = response
        .get("agentModelSorts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|sort| sort.get("groups")?.as_array())
        .flatten()
        .filter_map(|group| group.get("modelIds")?.as_array())
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| id.starts_with("gemini-"))
        .collect();
    if ids.is_empty() {
        ids = models
            .keys()
            .map(String::as_str)
            .filter(|id| id.starts_with("gemini-"))
            .collect();
    }
    let (fraction, resets_at) = ids
        .into_iter()
        .filter_map(|id| models.get(id)?.get("quotaInfo"))
        .map(|quota| {
            let fraction = quota
                .get("remainingFraction")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            let resets_at = quota
                .get("resetTime")
                .and_then(Value::as_str)
                .map(str::to_string);
            (fraction, resets_at)
        })
        .min_by(|left, right| left.0.total_cmp(&right.0))?;
    let remaining = (fraction * 1000.0).round() / 10.0;
    Some(ProviderUsageWindow {
        id: "gemini".into(),
        used_percent: 100.0 - remaining,
        remaining_percent: remaining,
        resets_at,
        window_duration_minutes: None,
        is_exhausted: fraction <= 0.0,
    })
}

/// The structured agent the official runtime sends, with DCC as the surface.
fn user_agent() -> String {
    format!(
        "antigravity/acp/dcc (aidev_client; os_type={}; arch={}; host_path=dcc/{}; proxy_client=antigravity/sdk)",
        std::env::consts::OS,
        std::env::consts::ARCH,
        env!("CARGO_PKG_VERSION"),
    )
}

fn failed(message: impl Into<String>) -> CoreError {
    CoreError::Provider(format!("Antigravity usage: {}", message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response() -> Value {
        json!({
            "models": {
                "gemini-4-neon-high": { "quotaInfo": { "resetTime": "2026-12-10T07:51:00Z" } },
                "gemini-4-neon-low": { "quotaInfo": { "remainingFraction": 0.4, "resetTime": "2026-12-10T07:51:00Z" } },
                "gemini-nano-banana-3": { "quotaInfo": { "resetTime": "2026-12-10T09:00:00Z" } },
                "claude-opus-5-5-high": { "quotaInfo": { "remainingFraction": 1, "resetTime": "2026-12-10T08:21:03Z" } },
                "tab_flash_lite_preview": { "quotaInfo": { "remainingFraction": 1 } }
            },
            "agentModelSorts": [{ "groups": [{ "modelIds": [
                "gemini-4-neon-high", "gemini-4-neon-low", "claude-opus-5-5-high"
            ] }] }]
        })
    }

    #[test]
    fn an_empty_gemini_bucket_is_exhausted_and_claude_is_left_out() {
        let window = gemini_window(&response()).expect("gemini window");
        assert_eq!(window.id, "gemini");
        assert!(window.is_exhausted);
        assert_eq!(window.remaining_percent, 0.0);
        assert_eq!(window.used_percent, 100.0);
        assert_eq!(window.resets_at.as_deref(), Some("2026-12-10T07:51:00Z"));
    }

    #[test]
    fn the_tightest_agent_model_sets_the_window() {
        let mut value = response();
        value["models"]["gemini-4-neon-high"]["quotaInfo"]["remainingFraction"] = json!(0.75);
        let window = gemini_window(&value).expect("gemini window");
        assert!(!window.is_exhausted);
        assert_eq!(window.remaining_percent, 40.0);
        assert_eq!(window.used_percent, 60.0);
    }

    #[test]
    fn without_agent_sorts_every_gemini_model_counts() {
        let mut value = response();
        value.as_object_mut().expect("object").remove("agentModelSorts");
        let window = gemini_window(&value).expect("gemini window");
        assert!(window.is_exhausted);
    }

    #[test]
    fn no_gemini_quota_means_no_window() {
        let value = json!({ "models": { "claude-opus-5-5-high": { "quotaInfo": { "remainingFraction": 1 } } } });
        assert!(gemini_window(&value).is_none());
    }

    fn profile() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dcc-antigravity-usage-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("antigravity-acp")).expect("profile");
        dir
    }

    #[test]
    fn a_profile_without_a_sign_in_reports_nothing() {
        let dir = profile();
        assert!(saved_sign_in(&dir).expect("read").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn secrets_never_go_to_an_unknown_token_endpoint() {
        let dir = profile();
        std::fs::write(
            dir.join("antigravity-acp/acp_token.json"),
            br#"{"client_id":"a","client_secret":"b","refresh_token":"c","token_uri":"https://example.com/token"}"#,
        )
        .expect("token");
        assert!(saved_sign_in(&dir).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
