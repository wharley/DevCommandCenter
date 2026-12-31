//! The pictures and the video of a test that ran on a machine, brought to
//! this computer's own folder when its card is on screen: from there the
//! card, the player and the pull request's dialog are the same as for a
//! test of this computer. They expire here as there.

use super::machine_tasks::{id as plain, operator};
use super::*;
use crate::test_runs::{forget_old_shots, shot_path, shots_folder, video_path};
use dcc_core::domain::test_run::MAX_RUN_SHOTS;

const WAIT: std::time::Duration = std::time::Duration::from_secs(120);

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/tests/:id/video", get(video))
        .route("/api/v1/tests/:id/poster", get(poster))
        .route("/api/v1/machines/:id/tests/:test/files", post(bring))
}

async fn kept(
    path: Option<std::path::PathBuf>,
    kind: &'static str,
) -> Result<Response, HttpApiError> {
    let gone = || HttpApiError::not_found("this test's video is no longer kept");
    let bytes = tokio::fs::read(path.ok_or_else(gone)?).await.map_err(|_| gone())?;
    Ok(([(axum::http::header::CONTENT_TYPE, kind)], bytes).into_response())
}

async fn video(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
) -> Result<Response, HttpApiError> {
    let folder = shots_folder(backend.sessions.database_file());
    kept(video_path(&folder, &id), "video/mp4").await
}

async fn poster(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
) -> Result<Response, HttpApiError> {
    let folder = shots_folder(backend.sessions.database_file());
    let path = video_path(&folder, &id).map(|video| video.with_extension("png"));
    kept(path, "image/png").await
}

#[derive(Deserialize)]
struct BringInput {
    shots: u32,
    video: bool,
}

/// Whether the bytes are what the name says: they came from elsewhere.
fn is_whole(name: &str, bytes: &[u8]) -> bool {
    if name.ends_with(".mp4") {
        bytes.get(4..8) == Some(b"ftyp")
    } else {
        bytes.starts_with(b"\x89PNG\r\n\x1a\n")
    }
}

/// `{ "missing": n }`: how many the machine no longer has. An error is a
/// machine that did not answer, to be asked again.
async fn bring(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path((machine, test)): Path<(String, String)>,
    Json(input): Json<BringInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let machine = plain(&machine).map_err(HttpApiError::bad_request)?;
    let shots = shots_folder(backend.sessions.database_file());
    let folder = shot_path(&shots, &test, 1)
        .and_then(|shot| shot.parent().map(|folder| folder.to_path_buf()))
        .ok_or_else(|| HttpApiError::not_found("this is not a test of DCC's"))?;
    let failed = |error: std::io::Error| HttpApiError::bad_request(error.to_string());
    tokio::fs::create_dir_all(&folder).await.map_err(failed)?;
    let old = shots.clone();
    let _ = tokio::task::spawn_blocking(move || {
        forget_old_shots(&old, std::time::SystemTime::now());
    })
    .await;
    let mut wanted: Vec<(String, String)> = (1..=input.shots.min(MAX_RUN_SHOTS as u32))
        .map(|number| (format!("{number}.png"), format!("shots/{number}")))
        .collect();
    if input.video {
        // The poster last: the card shows a video by it.
        wanted.push(("video.mp4".into(), "video".into()));
        wanted.push(("video.png".into(), "poster".into()));
    }
    let mut missing = 0;
    for (name, from) in wanted {
        let file = folder.join(&name);
        if file.is_file() {
            continue;
        }
        let path = format!("/api/v1/tests/{test}/{from}");
        let answer = backend
            .machines()
            .request_within(machine, "GET", &path, Default::default(), Vec::new(), WAIT)
            .await
            .map_err(|error| HttpApiError::service_unavailable(error.to_string()))?;
        if answer.status != 200 || !is_whole(&name, &answer.body) {
            missing += 1;
            continue;
        }
        let part = folder.join(format!("{name}.{}.part", uuid::Uuid::new_v4().simple()));
        tokio::fs::write(&part, &answer.body).await.map_err(failed)?;
        tokio::fs::rename(&part, &file).await.map_err(failed)?;
    }
    Ok(Json(json!({ "missing": missing })))
}

#[cfg(test)]
mod tests {
    use super::is_whole;

    #[test]
    fn only_a_picture_or_a_video_is_kept_as_one() {
        assert!(is_whole("1.png", b"\x89PNG\r\n\x1a\n...."));
        assert!(is_whole("video.mp4", b"\0\0\0\x20ftypisom"));
        assert!(!is_whole("1.png", b"{\"error\":1}"));
        assert!(!is_whole("video.mp4", b"\x89PNG\r\n\x1a\n"));
        assert!(!is_whole("video.mp4", b""));
    }
}
