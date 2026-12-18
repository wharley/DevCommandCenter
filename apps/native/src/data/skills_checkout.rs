//! What the Skills dialog and its badge read of the open task's checkout,
//! on the computer that has it.

use dcc_infra::skills_context::{CheckoutSkills, read_checkout};
use serde_json::json;

use super::desktop_api::DesktopApi;
use super::task_place::TaskPlace;

/// `root` as the app names it. Blocking.
pub fn read(root: &str) -> Result<CheckoutSkills, String> {
    let place = TaskPlace::of(root, None).ok_or("no folder")?;
    if let Some(root) = place.local_root() {
        return Ok(read_checkout(root));
    }
    let api: DesktopApi = place
        .machine_api()
        .ok_or("DCC não está respondendo neste Mac.")?;
    let answer = api
        .post(
            "/api/v1/skills/checkout",
            &json!({ "workspaceRoot": place.root }),
        )
        .map_err(|error| error.to_string())?;
    serde_json::from_value(answer).map_err(|error| error.to_string())
}
