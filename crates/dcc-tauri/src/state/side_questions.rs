//! Side questions ("À parte", `/btw`, `dcc_core::domain::side_question`):
//! a session of the same task, on the conversation's provider, model and
//! account, marked in `dcc_side_questions` so the task leaves it out. Every
//! turn is read-only: the provider's own sandbox where it has one, plan mode
//! where it does not (as the one-off read-only runs). The first turn carries
//! a snapshot of the conversation it is about.

use dcc_core::application::{close_session, CloseSessionInput, QueueTurnInput};
use dcc_core::domain::side_question::{side_question_context, side_question_tool_instructions};

use super::*;

/// Quick answers: the Reviewer's own default.
const SIDE_QUESTION_EFFORT: &str = "medium";
const TITLE_MAX_CHARS: usize = 60;

fn side_title(prompt: &str) -> String {
    let line = prompt
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.chars().count() <= TITLE_MAX_CHARS {
        return line.to_string();
    }
    let mut title: String = line.chars().take(TITLE_MAX_CHARS - 1).collect();
    title.push('…');
    title
}

fn invalid(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::InvalidInput(error.to_string())
}

impl SessionCommandState {
    /// The side questions of conversation `parent`, oldest first.
    pub fn list_side_questions(&self, parent: &str) -> Result<Vec<dcc_infra::db::SideQuestion>> {
        self.session_repo.list_side_questions(parent)
    }

    /// The conversation `session` is a side question of, if it is one.
    pub fn side_question_parent(&self, session: &str) -> Result<Option<String>> {
        self.session_repo.side_question_parent(session)
    }

    /// The sessions of task `workspace` that are side questions.
    pub fn side_question_ids(&self, workspace: &str) -> Result<HashSet<String>> {
        self.session_repo.side_question_ids(workspace)
    }

    /// Opens a side question about `parent` and sends `prompt` as its first
    /// turn. Answers the side question's session.
    pub async fn start_side_question(&self, parent: &SessionId, prompt: &str) -> Result<SessionId> {
        if prompt.trim().is_empty() {
            return Err(invalid("A pergunta está vazia."));
        }
        if self.side_question_parent(&parent.0)?.is_some() {
            return Err(invalid("Uma pergunta à parte não tem perguntas à parte."));
        }
        let source = self
            .peek_session(parent)
            .await?
            .ok_or_else(|| invalid("A conversa não existe mais."))?;
        let history = SessionEventRepo::list_events_by_session(self, parent).await?;
        let context = side_question_context(&history);
        let id = SessionId(uuid::Uuid::new_v4().to_string());
        let start = dcc_core::application::StartThreadInput {
            workspace_id: source.workspace_id.clone(),
            additional_workspace_ids: source.additional_workspace_ids.clone(),
            project_id: source.project_id.clone(),
            provider_id: source.provider_id.clone(),
            model: source.model.clone(),
            provider_runtime: source.provider_runtime.clone(),
            working_directory_override: source.working_directory_override.clone(),
            title: Some(side_title(prompt)),
            forked_from: None,
            // Marked before it exists: the task's lists never show it.
            session_id: Some(id.clone()),
        };
        self.session_repo
            .record_side_question(&id, parent, &source.workspace_id)?;
        let side =
            match crate::commands::session_commands::start_thread_with_state(self, start).await {
                Ok(output) => output.session,
                Err(error) => {
                    let _ = self.session_repo.forget_side_question(&id);
                    return Err(invalid(error));
                }
            };
        let sent = self.send_side_turn(&side, prompt, context.as_deref()).await;
        if let Err(error) = sent {
            // A side question that never asked would be an empty tab.
            let _ = close_session(
                self,
                self,
                self,
                CloseSessionInput {
                    session_id: side.id.clone(),
                    delete_history: true,
                },
            )
            .await;
            return Err(error);
        }
        Ok(side.id)
    }

    /// Asks side question `side` something more; after its open turn when
    /// one runs.
    pub async fn ask_side_question(&self, side: &SessionId, prompt: &str) -> Result<()> {
        if prompt.trim().is_empty() {
            return Err(invalid("A pergunta está vazia."));
        }
        if self.side_question_parent(&side.0)?.is_none() {
            return Err(invalid("Esta conversa não é uma pergunta à parte."));
        }
        let session = self
            .peek_session(side)
            .await?
            .ok_or_else(|| invalid("A pergunta à parte não existe mais."))?;
        self.send_side_turn(&session, prompt, None).await
    }

    /// Closes side question `side` and deletes it: it was never part of the
    /// task.
    pub async fn close_side_question(&self, side: &SessionId) -> Result<()> {
        if self.side_question_parent(&side.0)?.is_none() {
            return Err(invalid("Esta conversa não é uma pergunta à parte."));
        }
        close_session(
            self,
            self,
            self,
            CloseSessionInput {
                session_id: side.clone(),
                delete_history: true,
            },
        )
        .await
        .map(|_| ())
    }

    async fn send_side_turn(
        &self,
        session: &Session,
        prompt: &str,
        context: Option<&str>,
    ) -> Result<()> {
        let capabilities = registered_provider(&session.provider_id)?.capabilities;
        let (plan_mode, approval_policy) = ephemeral_turn_mode(&capabilities);
        let input = SendTurnInput {
            session_id: session.id.clone(),
            prompt: prompt.trim().to_string(),
            tool_instructions: Some(side_question_tool_instructions(context)),
            provider_id: Some(session.provider_id.clone()),
            model: session.model.clone(),
            provider_runtime: None,
            plan_mode,
            effort: Some(SIDE_QUESTION_EFFORT.to_string()),
            fast_mode: Some(false),
            approval_policy,
            evidence: None,
            retry_of_turn_id: None,
            decision_provider_model_route: None,
        };
        match crate::commands::session_commands::send_turn_with_state(self, input.clone()).await {
            Ok(_) => Ok(()),
            Err(error) if error.contains("already has an active turn") => {
                crate::commands::session_commands::queue_turn_with_state(
                    self,
                    QueueTurnInput { turn: input },
                )
                .await
                .map(|_| ())
                .map_err(invalid)
            }
            Err(error) => Err(invalid(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::side_title;

    #[test]
    fn the_title_is_the_questions_first_line_clipped() {
        assert_eq!(
            side_title("\n  Por que arredondar no fim?\nE o resto"),
            "Por que arredondar no fim?"
        );
        let long = "a".repeat(80);
        let title = side_title(&long);
        assert_eq!(title.chars().count(), 60);
        assert!(title.ends_with('…'));
    }
}
