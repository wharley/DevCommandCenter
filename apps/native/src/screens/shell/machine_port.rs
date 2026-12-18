//! A machine task's port in the Browser: `localhost:<port>` is the task's
//! server on the machine, so it opens through the machine's SSH route
//! (`DesktopApi::forward_machine_port`) on a port of this Mac. A task of
//! this computer opens as it always did.

use gpui::{Context, Window};

use super::Shell;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_ssh::{local_port, on_port};
use crate::data::task_place::TaskPlace;
use crate::ui::Toaster;

impl Shell {
    pub(super) fn open_task_url(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let machine = self
            .conversation
            .read(cx)
            .workspace_path()
            .as_deref()
            .and_then(TaskPlace::machine_of);
        let (Some(machine), Some(port)) = (machine, local_port(&url)) else {
            self.open_browser(Some(url), window, cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(async move {
                    DesktopApi::load()
                        .ok_or(crate::data::desktop_api::ApiError::DesktopClosed)?
                        .forward_machine_port(&machine, port)
                })
                .await;
            let _ = this.update_in(cx, |shell, window, cx| match opened {
                Ok(here) => shell.open_browser(Some(on_port(&url, port, here)), window, cx),
                Err(error) => Toaster::error_with(
                    format!("A porta {port} da máquina não abriu aqui"),
                    error.to_string(),
                    cx,
                ),
            });
        })
        .detach();
    }
}
