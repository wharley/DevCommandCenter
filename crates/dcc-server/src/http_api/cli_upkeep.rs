//! `GET /api/v1/machine/cli-upkeep` and `POST` (`crate::cli_upkeep`): how
//! far this machine got keeping its agent CLIs current, and the paired
//! desktop's "Atualizar" (a pass now). Read from memory: no CLI runs to
//! answer, so the desktop may ask while an update runs.

use super::*;
use crate::cli_upkeep;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/machine/cli-upkeep", get(read).post(ask))
}

async fn read() -> Json<Value> {
    Json(json!(cli_upkeep::shared().snapshot()))
}

/// `{"force": true}`: the person's "Atualizar", checking anew.
#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct Ask {
    force: bool,
}

async fn ask(input: Option<Json<Ask>>) -> Json<Value> {
    let force = input.map(|Json(ask)| ask.force).unwrap_or_default();
    Json(json!(cli_upkeep::shared().ask(force)))
}
