//! Where the column's task lives (`data::task_place`): this Mac, or the
//! machine that owns it. `root` is the folder as this app keeps it (marked
//! with the machine); what reads or changes the checkout goes through here,
//! to the computer that has it and with its own path there.

use super::CodeColumn;
use crate::data::checkout_reads::CheckoutReads;
use crate::data::desktop_api::{ApiError, DesktopApi};
use crate::data::task_place::TaskPlace;

impl CodeColumn {
    pub(crate) fn place(&self) -> Option<TaskPlace> {
        TaskPlace::of(self.root.as_deref()?, None)
    }

    /// The API of the computer the task lives on.
    pub(crate) fn api(&self) -> Result<DesktopApi, ApiError> {
        let root = self.root.as_deref().unwrap_or_default();
        TaskPlace::reach(root, self.endpoint.clone()).map(|(api, _)| api)
    }

    /// The checkout as that computer names it: what its API is given.
    pub(crate) fn checkout(&self) -> Option<String> {
        self.place().map(|place| place.root)
    }

    pub(crate) fn reads(&self) -> Option<Result<CheckoutReads, ApiError>> {
        Some(self.reads_at(&self.place()?))
    }

    pub(crate) fn reads_at(&self, place: &TaskPlace) -> Result<CheckoutReads, ApiError> {
        let endpoint = match place.machine {
            Some(_) => self.endpoint.clone().or_else(DesktopApi::load),
            None => None,
        };
        CheckoutReads::of(place, endpoint, self.db_path.clone())
    }

    /// Another folder of the task's computer (a delegation's worktree) as
    /// this app keeps it.
    pub(crate) fn beside(&self, folder: &str) -> String {
        match self.place() {
            Some(place) if TaskPlace::machine_of(folder).is_none() => TaskPlace {
                root: folder.to_string(),
                ..place
            }
            .path_here(),
            _ => folder.to_string(),
        }
    }
}
