//! "Instalar" and "Entrar" on a machine's agent (the E1 mockup's screen 5,
//! `docs/mockups/maquinas-remotas-e1.html`, local): the CLI's own installer
//! or sign-in runs in a shell of the machine, drawn here in a dialog. The
//! person reads and answers it; a link it prints opens in this computer's
//! browser. When it ends or the dialog closes, the agents are read again.

use crate::i18n::{say, say_with};
use gpui::{
    AnyElement, AppContext, Context, Entity, SharedString, Subscription, Window, prelude::*,
};

use super::super::Settings;
use crate::data::machine_agents::{
    AgentState, MachineAgent, install_command, login_command, machine_line,
};
use crate::screens::terminal::command_dialog::{CommandDialog, CommandDialogEvent};
use crate::ui::{Button, ButtonSize, ButtonVariant, Toaster};

/// What runs on the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Setup {
    Install,
    SignIn,
}

/// The dialog open over the page, and the machine it runs on.
pub(in crate::screens::settings) struct Running {
    pub(in crate::screens::settings) dialog: Entity<CommandDialog>,
    _events: Subscription,
}

/// What an agent's row offers, by its state and what DCC knows to run.
pub(super) fn offered(agent: &MachineAgent) -> Option<Setup> {
    match agent.state {
        AgentState::NotInstalled | AgentState::Problem(_)
            if install_command(&agent.id).is_some()
                || crate::data::machine_prepare::installable(&agent.id) =>
        {
            Some(Setup::Install)
        }
        AgentState::SignedOut if login_command(&agent.id).is_some() => Some(Setup::SignIn),
        _ => None,
    }
}

impl Settings {
    /// The row's button: "Instalar" (or "Reinstalar" where it is there but
    /// broken) and "Entrar".
    pub(in crate::screens::settings) fn setup_button(
        &self,
        machine_id: &str,
        agent: &MachineAgent,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let setup = offered(agent)?;
        let label = match (setup, &agent.state) {
            (Setup::SignIn, _) => say("machines.common.signIn"),
            (Setup::Install, AgentState::Problem(_)) => say("machines.setup.reinstall"),
            (Setup::Install, _) => say("machines.common.install"),
        };
        let busy = self.connections.machines.setup.is_some();
        let (machine_id, agent) = (machine_id.to_string(), agent.clone());
        Some(
            Button::new(SharedString::from(format!("machine-setup-{}", agent.id)))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .text_size(12.0)
                .disabled(busy)
                .on_click(cx.listener(move |settings, _, window, cx| {
                    settings.run_setup(&machine_id, &agent, setup, window, cx)
                }))
                .child(label)
                .into_any_element(),
        )
    }

    fn run_setup(
        &mut self,
        machine_id: &str,
        agent: &MachineAgent,
        setup: Setup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The machine installs it itself where its DCC does.
        if setup == Setup::Install
            && crate::data::machine_prepare::installable(&agent.id)
            && self.machine_installs_itself(machine_id)
        {
            self.install_on_machine(machine_id, &agent.id, cx);
            return;
        }
        // The login shown here, where the machine's DCC reads it out.
        if setup == Setup::SignIn && crate::data::machine_sign_in::kind(&agent.id).is_some() {
            self.sign_in_on_machine(machine_id, &agent.id, &agent.label, None, window, cx);
            return;
        }
        let command = match setup {
            Setup::Install => install_command(&agent.id),
            Setup::SignIn => login_command(&agent.id),
        };
        let Some(command) = command else {
            return;
        };
        let verb = match setup {
            Setup::Install => say("machines.common.install"),
            Setup::SignIn => say("machines.setup.signInTo"),
        };
        self.run_on_machine(
            machine_id,
            &agent.id,
            &agent.label,
            &verb,
            command,
            window,
            cx,
        );
    }

    /// `command` in a shell of the machine, in a dialog titled
    /// "<verb> <label> em <máquina>"; the agents are read again as it ends.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::screens::settings) fn run_on_machine(
        &mut self,
        machine_id: &str,
        agent_id: &str,
        agent_label: &str,
        verb: &str,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.general.api() else {
            return;
        };
        if self.connections.machines.setup.is_some() {
            return;
        }
        let machine = self
            .connections
            .machines
            .list
            .iter()
            .find(|machine| machine.id == machine_id)
            .map(|machine| machine.name.clone())
            .unwrap_or_default();
        // The one folder outside a task where its DCC opens a shell for the
        // app's own commands; an older DCC does not say which it is.
        let home = match self.connections.machines.reach.get(machine_id) {
            Some(super::machines::Reach::Online(card)) => card.home.clone(),
            _ => String::new(),
        };
        if home.is_empty() {
            Toaster::error(say_with("machines.setup.old", &[("machine", &machine)]), cx);
            return;
        }
        // A shell of its own each time: one left from before is not reused.
        // `cli-update:` is one of the app's own commands the machine opens
        // in its home.
        let owner = format!(
            "cli-update:machine:{agent_id}:{}",
            uuid::Uuid::new_v4().simple()
        );
        let api = api.on_machine(machine_id);
        let title = say_with(
            "machines.setup.title",
            &[
                ("verb", &verb),
                ("agentLabel", &agent_label),
                ("machine", &machine),
            ],
        );
        let detail = Some(SharedString::from(format!("· {command}")));
        let line = machine_line(command);
        let provider = agent_id.to_string();
        let dialog = cx.new(|cx| {
            CommandDialog::on_machine(
                "machine-setup",
                owner,
                home,
                line,
                title,
                detail,
                provider,
                api,
                window,
                cx,
            )
        });
        let id = machine_id.to_string();
        let events = cx.subscribe(&dialog, move |settings, _, event, cx| {
            if matches!(event, CommandDialogEvent::Closed) {
                settings.connections.machines.setup = None;
            }
            settings.load_machine_agents(id.clone(), cx);
            // Provedores "em" that machine reads it again too.
            if settings.providers.machine.place.as_deref() == Some(id.as_str()) {
                settings.load_machine_providers(cx);
            }
            cx.notify();
        });
        self.connections.machines.setup = Some(Running {
            dialog,
            _events: events,
        });
        cx.notify();
    }

    /// Over the page while it runs.
    pub(in crate::screens::settings) fn machine_setup_dialog(&self) -> Option<AnyElement> {
        use gpui::IntoElement;
        let running = self.connections.machines.setup.as_ref()?;
        Some(running.dialog.clone().into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, state: AgentState) -> MachineAgent {
        MachineAgent {
            id: id.into(),
            label: id.into(),
            state,
            signed_in_as: None,
        }
    }

    #[test]
    fn a_row_offers_what_dcc_knows_how_to_run() {
        assert_eq!(
            offered(&agent("codex", AgentState::NotInstalled)),
            Some(Setup::Install)
        );
        assert_eq!(
            offered(&agent("codex", AgentState::Problem("x".into()))),
            Some(Setup::Install)
        );
        assert_eq!(
            offered(&agent("grok", AgentState::SignedOut)),
            Some(Setup::SignIn)
        );
        // Ready, off, or nothing known to run: no button.
        assert_eq!(offered(&agent("claude_code", AgentState::Ready)), None);
        assert_eq!(offered(&agent("codex", AgentState::Off)), None);
        // The machine installs Antigravity's verified runtime itself.
        assert_eq!(
            offered(&agent("antigravity", AgentState::NotInstalled)),
            Some(Setup::Install)
        );
        assert_eq!(offered(&agent("nope", AgentState::NotInstalled)), None);
        assert_eq!(offered(&agent("gemini", AgentState::SignedOut)), None);
    }
}
