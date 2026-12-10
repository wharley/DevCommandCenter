//! The access chip follows the level the conversation's latest turn ran
//! with. A pick made here stays until a new turn is recorded; then that
//! turn's level (sent from here, the phone or a room) becomes the task's
//! pick for its provider. Before, a task given "Acesso total" on the phone
//! showed "Auto" here and the next desktop message quietly ran with it.

use super::Composer;
use crate::data::composer_settings::policy_key;

impl Composer {
    pub(crate) fn sync_turn_access(&mut self) {
        let (Some(session), Some((turn, policy))) = (
            self.session.session_id.clone(),
            self.session.last_turn_access.clone(),
        ) else {
            return;
        };
        if self.access_synced.get(&session) == Some(&turn) {
            return;
        }
        self.access_synced.insert(session, turn);
        let Some(provider) = self.session.provider_id.clone() else {
            return;
        };
        // Another provider picked for the next message keeps its own level.
        if self.selected_provider_id().as_deref() != Some(provider.as_str()) {
            return;
        }
        let task = self.task().to_string();
        if self.settings.stored_approval(&task, &provider) == Some(policy_key(policy)) {
            return;
        }
        self.settings.set_approval(&task, &provider, policy);
        self.save_settings();
    }
}
