//! What goes with a machine's team besides its agents (`TaskList::care`):
//! routines, watches and triggers, what waits on the person and who is past
//! the month's limit. The screens read one agent's the same way wherever it
//! lives — this computer's from its own globals, a machine's from here —
//! and a change goes to the computer the agent lives on: shown at once,
//! put back when that computer refuses it.

use std::collections::HashMap;

use dcc_core::domain::agent_reply::AgentReply;
use dcc_core::domain::agent_routine::Routine;
use dcc_core::domain::agent_watch::AgentWatch;
use dcc_server::team_care::TeamCare;
use dcc_tauri::agent_triggers::task_limit::DEFAULT_TASK_LIMIT;
use dcc_tauri::agent_triggers::{AgentTriggers as Triggers, TriggerChange};
use gpui::{App, Global};

use super::agent_place::{machine_of, on_machine, own};
use super::agent_replies::Replies;
use super::agent_triggers::{AgentTriggers, Run, Trigger};
use super::agents::{AgentRecord, REVIEWER_PRESET};
use super::desktop_api::{ApiError, DesktopApi, encode};
use super::machine_lists;
use super::machine_team::MachineTeam;
use super::routines::Routines;
use super::watches::Watches;
use crate::i18n::Translate;
use crate::ui::Toaster;

/// One machine's, as last read and as shown (a change on its way counts).
struct Care {
    read: TeamCare,
    shown: TeamCare,
    /// Its agents by their own ids there.
    triggers: Triggers,
}

impl Care {
    fn new(read: TeamCare) -> Self {
        Self {
            shown: read.clone(),
            triggers: Triggers::from_value(read.triggers.clone()),
            read,
        }
    }
}

/// By machine; none for one whose DCC says nothing of it (older), whose
/// agents are only talked to from here.
#[derive(Default)]
pub struct MachineCare(HashMap<String, Care>);

impl Global for MachineCare {}

/// `care` with its agents named as this app names them. What a proposal or
/// a change is about stays as that computer says it: it goes back there.
pub fn marked(machine: &str, mut care: TeamCare) -> TeamCare {
    let ids = (care
        .routines
        .iter_mut()
        .map(|routine| &mut routine.agent_id))
    .chain(care.watches.iter_mut().map(|watch| &mut watch.agent_id))
    .chain(care.proposals.iter_mut().map(|asked| &mut asked.agent_id))
    .chain(care.changes.iter_mut().map(|asked| &mut asked.agent_id))
    .chain(care.replies.iter_mut().map(|reply| &mut reply.agent_id))
    .chain(care.over_limit.iter_mut())
    .chain(care.reviews.iter_mut().map(|review| &mut review.agent_id));
    for id in ids {
        *id = on_machine(machine, id);
    }
    care
}

/// The machines' as the task list just read them.
pub fn sync(teams: &[MachineTeam], cx: &mut App) {
    if teams.is_empty() && cx.try_global::<MachineCare>().is_none() {
        return;
    }
    let mut kept = std::mem::take(&mut cx.default_global::<MachineCare>().0);
    let read = teams
        .iter()
        .filter_map(|team| {
            let read = team.care.as_ref()?;
            // The same as before: a change on its way stays on screen.
            let care = kept
                .remove(&team.machine)
                .filter(|care| care.read == *read)
                .unwrap_or_else(|| Care::new(read.clone()));
            Some((team.machine.clone(), care))
        })
        .collect();
    cx.set_global(MachineCare(read));
}

/// What `machine` said last, with the changes on their way.
pub fn of_machine<'a>(machine: &str, cx: &'a App) -> Option<&'a TeamCare> {
    Some(&cx.try_global::<MachineCare>()?.0.get(machine)?.shown)
}

/// Whether the agents of `place` can be looked after from here.
pub fn reachable(place: Option<&str>, cx: &App) -> bool {
    place.is_none_or(|machine| of_machine(machine, cx).is_some())
}

/// The triggers of the computer `agent` lives on, and its id there.
pub fn triggers_of<'a>(agent: &'a str, cx: &'a App) -> Option<(&'a Triggers, &'a str)> {
    let triggers = match machine_of(agent) {
        None => &**cx.try_global::<AgentTriggers>()?,
        Some(machine) => &cx.try_global::<MachineCare>()?.0.get(machine)?.triggers,
    };
    Some((triggers, own(agent)))
}

/// How many tasks at once the agents of a computer (none: this one) run.
pub fn task_limit_of(machine: Option<&str>, cx: &App) -> usize {
    let triggers: Option<&Triggers> = match machine {
        None => cx.try_global::<AgentTriggers>().map(|triggers| &**triggers),
        Some(machine) => cx
            .try_global::<MachineCare>()
            .and_then(|care| care.0.get(machine))
            .map(|care| &care.triggers),
    };
    triggers.map_or(DEFAULT_TASK_LIMIT, |triggers| triggers.task_limit())
}

/// Whether `agent` keeps a trigger on.
pub fn any_trigger_on(agent: &str, cx: &App) -> bool {
    triggers_of(agent, cx).is_some_and(|(triggers, id)| triggers.any_on(id))
}

/// Whether a machine's DCC does by itself all that this app's window does
/// for the agents here; one older than that says nothing.
pub fn works_alone(machine: &str, cx: &App) -> bool {
    of_machine(machine, cx).is_some_and(|care| care.works_alone)
}

/// Whether a machine's DCC watches `trigger` by itself.
pub fn runs_there(machine: &str, trigger: Trigger, cx: &App) -> bool {
    matches!(trigger, Trigger::CiFailed | Trigger::ReviewReceived) || works_alone(machine, cx)
}

/// The triggers offered for `agent`.
pub fn triggers_for(agent: &AgentRecord, cx: &App) -> Vec<Trigger> {
    let reviewer = agent.preset.as_deref() == Some(REVIEWER_PRESET);
    let machine = machine_of(&agent.id);
    Trigger::ALL
        .into_iter()
        .filter(|trigger| reviewer || !trigger.reviewer_only())
        .filter(|trigger| machine.is_none_or(|machine| runs_there(machine, *trigger, cx)))
        .collect()
}

/// Each time a trigger woke an agent of `place`.
pub fn runs_on(place: Option<&str>, cx: &App) -> Vec<Run> {
    let Some(machine) = place else {
        return cx
            .try_global::<AgentTriggers>()
            .map(|triggers| triggers.runs().to_vec())
            .unwrap_or_default();
    };
    let mut runs = cx
        .try_global::<MachineCare>()
        .and_then(|care| care.0.get(machine))
        .map(|care| care.triggers.runs().to_vec())
        .unwrap_or_default();
    for run in &mut runs {
        run.agent_id = on_machine(machine, &run.agent_id);
    }
    runs
}

/// `agent`'s routines, the ones it proposed among them.
pub fn routines_of(agent: &str, cx: &App) -> Vec<Routine> {
    let list = match machine_of(agent) {
        None => cx.try_global::<Routines>().map(|routines| &routines.list),
        Some(machine) => of_machine(machine, cx).map(|care| &care.routines),
    };
    list.into_iter()
        .flatten()
        .filter(|routine| routine.agent_id == agent)
        .cloned()
        .collect()
}

pub fn watches_of(agent: &str, cx: &App) -> Vec<AgentWatch> {
    let list = match machine_of(agent) {
        None => cx.try_global::<Watches>().map(|watches| &watches.list),
        Some(machine) => of_machine(machine, cx).map(|care| &care.watches),
    };
    list.into_iter()
        .flatten()
        .filter(|watch| watch.agent_id == agent)
        .cloned()
        .collect()
}

/// The replies the agents of `place` proposed, waiting for the person.
pub fn replies_on<'a>(place: Option<&str>, cx: &'a App) -> &'a [AgentReply] {
    match place {
        None => cx.try_global::<Replies>().map(|replies| &replies.list),
        Some(machine) => of_machine(machine, cx).map(|care| &care.replies),
    }
    .map_or(&[], Vec::as_slice)
}

/// Changes what is shown of `machine` now; its next reading decides.
pub fn show(machine: &str, cx: &mut App, change: impl FnOnce(&mut TeamCare)) {
    if let Some(care) = cx.default_global::<MachineCare>().0.get_mut(machine) {
        change(&mut care.shown);
    }
}

/// Changes the routines shown of the computer `agent` lives on.
pub fn show_routines(agent: &str, cx: &mut App, change: impl FnOnce(&mut Vec<Routine>)) {
    match machine_of(agent) {
        Some(machine) => show(machine, cx, |care| change(&mut care.routines)),
        None if cx.has_global::<Routines>() => change(&mut cx.global_mut::<Routines>().list),
        None => {}
    }
}

/// The same for what it watches.
pub fn show_watches(agent: &str, cx: &mut App, change: impl FnOnce(&mut Vec<AgentWatch>)) {
    match machine_of(agent) {
        Some(machine) => show(machine, cx, |care| change(&mut care.watches)),
        None if cx.has_global::<Watches>() => change(&mut cx.global_mut::<Watches>().list),
        None => {}
    }
}

/// The same for the replies of `place`.
pub fn show_replies(place: Option<&str>, cx: &mut App, change: impl FnOnce(&mut Vec<AgentReply>)) {
    match place {
        Some(machine) => show(machine, cx, |care| change(&mut care.replies)),
        None if cx.has_global::<Replies>() => change(&mut cx.global_mut::<Replies>().list),
        None => {}
    }
}

/// Runs `job` on the computer `agent` lives on (`api`: this computer's) and
/// reads its routines and watches again. Refused, a machine's go back to
/// what it said last.
pub fn run(
    agent: &str,
    api: Option<DesktopApi>,
    cx: &mut App,
    job: impl FnOnce(&DesktopApi) -> Result<(), ApiError> + Send + 'static,
) {
    let machine = machine_of(agent).map(str::to_string);
    let Some(api) = api.map(|api| api.of_agent(agent)) else {
        Toaster::error(cx.t("native.desktopClosed"), cx);
        return put_back(machine.as_deref(), cx);
    };
    let there = machine.clone();
    cx.spawn(async move |cx| {
        let done = cx
            .background_executor()
            .spawn(async move {
                job(&api)?;
                Ok::<_, ApiError>(match there {
                    None => Read::Here(super::routines::read(), super::watches::read()),
                    Some(machine) => {
                        let care = read_there(&machine);
                        Read::There(machine, care.map(Box::new))
                    }
                })
            })
            .await;
        cx.update(|cx| match done {
            Ok(Read::Here(routines, watches)) => {
                cx.set_global(Routines { list: routines });
                cx.set_global(Watches { list: watches });
            }
            Ok(Read::There(machine, Some(care))) => take(&machine, *care, cx),
            // Its next reading brings it.
            Ok(Read::There(_, None)) => {}
            Err(error) => {
                put_back(machine.as_deref(), cx);
                Toaster::error(error.to_string(), cx);
            }
        });
    })
    .detach();
}

/// What was read after a change.
enum Read {
    Here(Vec<Routine>, Vec<AgentWatch>),
    There(String, Option<Box<TeamCare>>),
}

/// Reads `machine` again now. Off the UI thread.
pub(super) fn read_there(machine: &str) -> Option<TeamCare> {
    machine_lists::read_now(machine);
    machine_lists::current()
        .into_iter()
        .find(|tasks| tasks.machine == machine)
        .and_then(|tasks| tasks.list.care)
        .map(|care| marked(machine, care))
}

/// What `machine` just said, after a change.
pub(super) fn take(machine: &str, care: TeamCare, cx: &mut App) {
    cx.default_global::<MachineCare>()
        .0
        .insert(machine.to_string(), Care::new(care));
}

/// Shows a change of a machine's agent before that machine answers.
pub(super) fn show_change(agent: &str, change: &TriggerChange, cx: &mut App) {
    let care =
        machine_of(agent).and_then(|machine| cx.default_global::<MachineCare>().0.get_mut(machine));
    if let Some(care) = care {
        care.triggers.apply(own(agent), change.clone());
    }
}

pub(super) fn put_back(machine: Option<&str>, cx: &mut App) {
    let Some(machine) = machine else {
        return;
    };
    let kept = cx.default_global::<MachineCare>();
    if let Some(care) = kept.0.remove(machine) {
        kept.0.insert(machine.to_string(), Care::new(care.read));
    }
}

/// Changes what wakes `agent`, on the computer it lives on.
pub fn change_triggers(agent: &str, change: TriggerChange, api: Option<DesktopApi>, cx: &mut App) {
    if machine_of(agent).is_none() {
        if cx.has_global::<AgentTriggers>() {
            cx.global_mut::<AgentTriggers>().apply(agent, change);
        }
        return;
    }
    show_change(agent, &change, cx);
    let id = agent.to_string();
    run(agent, api, cx, move |api| api.change_triggers(&id, &change));
}

impl DesktopApi {
    /// The API of the computer `agent` lives on (`self`: this computer's).
    pub fn of_agent(&self, agent: &str) -> Self {
        match machine_of(agent) {
            Some(machine) => self.on_machine(machine),
            None => self.clone(),
        }
    }

    /// After a change made with this API: a machine's list is read again, so
    /// the sidebar's next read shows it.
    pub fn read_back(&self) {
        if let Some(machine) = self.machine() {
            machine_lists::read_now(machine);
        }
    }

    pub(crate) fn change_triggers(
        &self,
        agent: &str,
        change: &TriggerChange,
    ) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/agents/{}/triggers", encode(own(agent))),
            &serde_json::json!(change),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
#[path = "machine_care_tests.rs"]
mod tests;
