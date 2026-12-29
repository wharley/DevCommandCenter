//! Who clones a project that is only on this Mac (`docs/mockups/
//! contas-de-codigo.html`, screen 5, local): the machine says, before it
//! clones, the account that has access or why none does. With an account the
//! task goes on by itself; without one it waits for the person to sign in.

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, SharedString, StyledText, Subscription,
    Window, div, prelude::*, px,
};

use super::NewTaskView;
use crate::data::code_accounts::WhoClones;
use crate::data::desktop_api::DesktopApi;
use crate::data::machine_clone::Clonable;
use crate::screens::code_accounts::parts::{said, status, warning};
use crate::screens::code_accounts::{Ask, CodeSignIn, CodeSignInEvent, Where};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, spinner};

/// What the line under the project says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CloneNote {
    Asking,
    Clones(WhoClones),
    Refused(WhoClones, Clonable),
}

pub(crate) struct Entering {
    sheet: Entity<CodeSignIn>,
    _events: Subscription,
}

/// The title and the rest of what stops the clone.
pub(crate) fn refusal(who: &WhoClones, machine: &str) -> (String, String) {
    if !who.reaches {
        return (
            format!("A {machine} não alcança {}.", who.host),
            "Pode ser VPN, túnel ou bloqueio de rede.".into(),
        );
    }
    (
        format!("Nenhuma conta da {machine} tem acesso a este projeto."),
        match who.logins.as_slice() {
            [] => format!("Ela ainda não tem conta em {}.", who.host),
            logins => format!("Ela está em {} com {}.", who.host, logins.join(", ")),
        },
    )
}

impl NewTaskView {
    fn place_name(&self) -> String {
        self.place
            .as_ref()
            .and_then(|id| self.machines.iter().find(|machine| &machine.id == id))
            .map(|machine| machine.name.clone())
            .unwrap_or_default()
    }

    /// "clonar na {máquina}" picked: who would clone it, then the clone.
    pub(crate) fn pick_to_clone(&mut self, project: &Clonable, cx: &mut Context<Self>) {
        let Some(machine) = self.place.clone() else {
            return;
        };
        if self.busy() {
            return;
        }
        self.pending = Some(project.project.id.clone());
        self.menu_open = false;
        self.clone_note = Some(CloneNote::Asking);
        let (endpoint, project) = (self.endpoint.clone(), project.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let url = project.url.clone();
            let asked = machine.clone();
            let who = cx
                .background_executor()
                .spawn(async move {
                    endpoint
                        .or_else(DesktopApi::load)?
                        .who_clones(&asked, &url)
                        .ok()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pending = None;
                // Another place was chosen meanwhile.
                if this.place.as_deref() != Some(machine.as_str()) {
                    return cx.notify();
                }
                match who {
                    Some(who) if !who.clones => {
                        this.clone_note = Some(CloneNote::Refused(who, project));
                    }
                    // An older machine does not say: its clone will.
                    who => {
                        this.clone_note = who.map(CloneNote::Clones);
                        this.clone_on_machine(&project, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn clone_note_for_test(&mut self, who: WhoClones) {
        self.machines = vec![crate::data::machines::Machine {
            id: "m1".into(),
            name: "VPS Exemplo".into(),
            connected: true,
            ..Default::default()
        }];
        self.place = Some("m1".into());
        self.remote = Some(Vec::new());
        self.clone_note = Some(if who.clones {
            CloneNote::Clones(who)
        } else {
            let project = super::tests::project("crm", "CRM");
            CloneNote::Refused(
                who,
                Clonable {
                    project,
                    url: String::new(),
                },
            )
        });
    }

    fn enter_to_clone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(CloneNote::Refused(who, project)) = self.clone_note.clone() else {
            return;
        };
        let (Some(forge), Some(machine)) = (who.provider, self.place.clone()) else {
            return;
        };
        let Some(api) = self.endpoint.clone().or_else(DesktopApi::load) else {
            return;
        };
        let api = api.on_machine(&machine);
        let place = Where::Machine(self.place_name());
        let ask = Ask::Host(forge, who.host);
        let sheet = cx.new(|cx| CodeSignIn::new(api, place, ask, window, cx));
        let events = cx.subscribe(&sheet, move |view, _, event, cx| {
            view.entering = None;
            // What the person asked for goes on with the new account.
            if matches!(event, CodeSignInEvent::SignedIn(_)) {
                view.pick_to_clone(&project, cx);
            }
            cx.notify();
        });
        self.entering = Some(Entering {
            sheet,
            _events: events,
        });
        cx.notify();
    }

    pub(super) fn entering_dialog(&self) -> Option<AnyElement> {
        let entering = self.entering.as_ref()?;
        Some(entering.sheet.clone().into_any_element())
    }

    pub(super) fn clone_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let machine = self.place_name();
        let line = match self.clone_note.as_ref()? {
            CloneNote::Asking => status(
                spinner("new-task-clone-asking", 12.0).into_any_element(),
                format!("Só neste Mac. Vendo que conta da {machine} tem acesso"),
                cx,
            ),
            CloneNote::Clones(who) => {
                let colors = &cx.theme().colors;
                let start = format!("Só neste Mac. A {machine} vai clonar");
                let icon = Icon::new("git-branch")
                    .size(14.0)
                    .color(colors.muted_foreground);
                let text = match &who.login {
                    Some(login) => {
                        let start = format!("{start} com a conta ");
                        let bold = start.len()..start.len() + login.len();
                        let style = gpui::HighlightStyle {
                            color: Some(colors.foreground),
                            font_weight: Some(FontWeight::SEMIBOLD),
                            ..Default::default()
                        };
                        StyledText::new(SharedString::from(format!("{start}{login}.")))
                            .with_highlights([(bold, style)])
                    }
                    None => StyledText::new(SharedString::from(format!(
                        "{start} sem precisar de conta."
                    ))),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .text_size(px(12.0))
                    .text_color(colors.muted_foreground)
                    .child(icon)
                    .child(div().min_w_0().child(text))
            }
            CloneNote::Refused(who, project) => {
                let (title, rest) = refusal(who, &machine);
                let again = project.clone();
                let button = Button::new("new-task-clone-enter")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Xs)
                    .text_size(11.5);
                let button = if !who.reaches {
                    Some(
                        button
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.pick_to_clone(&again, cx)),
                            )
                            .child("Tentar de novo"),
                    )
                } else {
                    who.provider.is_some().then(|| {
                        button
                            .on_click(
                                cx.listener(|view, _, window, cx| view.enter_to_clone(window, cx)),
                            )
                            .child(if who.logins.is_empty() {
                                "Entrar"
                            } else {
                                "Entrar em outra"
                            })
                    })
                };
                warning("key-round", said(title, rest), cx)
                    .w_full()
                    .items_center()
                    .children(button.map(|button| div().flex_none().child(button)))
            }
        };
        Some(
            line.debug_selector(|| "new-task-clone-line".into())
                .mt(px(10.0))
                .max_w_full()
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stops_the_clone_reads_as_what_to_do() {
        let mut who = WhoClones {
            host: "github.com".into(),
            logins: vec!["ana-souza".into()],
            reaches: true,
            ..WhoClones::default()
        };
        assert_eq!(
            refusal(&who, "VPS Exemplo"),
            (
                "Nenhuma conta da VPS Exemplo tem acesso a este projeto.".into(),
                "Ela está em github.com com ana-souza.".into()
            )
        );
        who.logins.clear();
        assert_eq!(
            refusal(&who, "VPS").1,
            "Ela ainda não tem conta em github.com."
        );
        who.reaches = false;
        assert_eq!(refusal(&who, "VPS").0, "A VPS não alcança github.com.");
    }
}
