//! Where the column's task lives (`data::task_place`): its folder on this
//! Mac, or the machine that owns it and its folder there.

use super::CodeColumn;
use crate::data::task_place::TaskPlace;

impl CodeColumn {
    pub(crate) fn place(&self) -> Option<TaskPlace> {
        if let Some(root) = self.root.as_deref() {
            return TaskPlace::of(root, None);
        }
        let mut place = TaskPlace::of(self.machine_root.as_deref()?, None)?;
        place.task = self.remote.task.clone();
        Some(place)
    }
}
