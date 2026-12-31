//! An agent's test on the phone: its card's answers, the code DCC types,
//! the pictures and taking the result to the pull request. Every path names
//! the session, so a machine's test is answered by the machine that runs it
//! (`machine_forward`).
use std::io::Cursor;

use super::test_runs::{code_given, reply, AnswerInput, CodeInput};
use super::*;
use crate::test_runs::{shot_path, shots_folder, test_runs, video_path};

/// As small as a card's thumbnail needs on the sharpest screen.
const THUMB_WIDTH: u32 = 420;
/// A picture opened large, still light over the relay.
const LARGE_WIDTH: u32 = 1600;

/// The test, when it is going on in this session.
fn of_session(session: &str, id: &str) -> Result<(), HttpApiError> {
    test_runs()
        .of(id, session)
        .map(|_| ())
        .ok_or_else(|| HttpApiError::Conflict("this test is no longer going on".into(), json!({})))
}

pub(super) async fn answer(
    State(backend): State<Arc<HttpBackend>>,
    Path((session, id)): Path<(String, String)>,
    Json(input): Json<AnswerInput>,
) -> Result<Json<Value>, HttpApiError> {
    of_session(&session, &id)?;
    reply(&backend, &id, input).await
}

pub(super) async fn code(
    Path((session, id)): Path<(String, String)>,
    Json(input): Json<CodeInput>,
) -> Result<Json<Value>, HttpApiError> {
    of_session(&session, &id)?;
    code_given(&id, input)
}

#[derive(Default, Deserialize)]
pub(super) struct ShotQuery {
    #[serde(default)]
    large: bool,
}

/// A picture as the phone shows it: the PNG of a whole page is heavy.
fn smaller(png: &[u8], width: u32) -> Option<Vec<u8>> {
    let picture = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
    let picture = if picture.width() > width {
        picture.resize(width, u32::MAX, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    let mut jpeg = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(Cursor::new(&mut jpeg), 82);
    picture.to_rgb8().write_with_encoder(encoder).ok()?;
    Some(jpeg)
}

pub(super) async fn shot(
    State(backend): State<Arc<HttpBackend>>,
    Path((_session, id, number)): Path<(String, String, u32)>,
    Query(query): Query<ShotQuery>,
) -> Result<Json<Value>, HttpApiError> {
    let gone = || HttpApiError::not_found("this picture is no longer kept");
    let folder = shots_folder(backend.sessions.database_file());
    // 0 is the video's first picture: the phone does not play it.
    let path = if number == 0 {
        video_path(&folder, &id).map(|video| video.with_extension("png"))
    } else {
        shot_path(&folder, &id, number)
    }
    .ok_or_else(gone)?;
    let width = if query.large { LARGE_WIDTH } else { THUMB_WIDTH };
    let jpeg = tokio::task::spawn_blocking(move || smaller(&std::fs::read(path).ok()?, width))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .ok_or_else(gone)?;
    let data = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, jpeg);
    Ok(Json(json!({ "dataUrl": format!("data:image/jpeg;base64,{data}") })))
}

pub(super) async fn proof(
    State(backend): State<Arc<HttpBackend>>,
    Path((session, id)): Path<(String, String)>,
    Json(asked): Json<test_proof::Asked>,
) -> Result<Json<Value>, HttpApiError> {
    test_proof::take(backend, session, id, asked).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_goes_to_the_phone_small_and_keeps_its_shape() {
        let picture = image::RgbImage::from_pixel(1200, 800, image::Rgb([20, 120, 90]));
        let mut png = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let size = |width| {
            let jpeg = smaller(&png, width).unwrap();
            let read = image::load_from_memory(&jpeg).unwrap();
            (read.width(), read.height())
        };
        assert_eq!(size(THUMB_WIDTH), (420, 280));
        assert_eq!(size(LARGE_WIDTH), (1200, 800), "never larger than it is");
        assert!(smaller(b"not a picture", 100).is_none());
    }
}
