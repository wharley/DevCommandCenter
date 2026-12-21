//! This computer's side of the memory it shares with another one
//! (`dcc_infra::memory_exchange`): what it has for it, and keeping what came.

use super::*;
use dcc_infra::db::MemoryExchange;
use dcc_infra::memory_exchange::{compare, own_database, slice, store, Said, Slice};

fn place(project: &str) -> Result<(std::path::PathBuf, AiMemoryConfig)> {
    own_database()
        .zip(AiMemoryConfig::from_env_for_project(project))
        .ok_or_else(|| failed("DCC's memory (ai-memory) is not running"))
}

fn failed(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

impl SessionCommandState {
    /// Whether there is a memory here to share.
    pub fn shares_memory(&self) -> bool {
        own_database().is_some()
    }

    /// What was said in the project after `after` that did not come from
    /// `peer`.
    pub async fn memory_for_peer(&self, peer: &str, project: &str, after: &str) -> Result<Slice> {
        let (database, config) = place(project)?;
        let after = after.to_string();
        let mut slice = tokio::task::spawn_blocking(move || slice(&database, &config, &after))
            .await
            .map_err(failed)?
            .map_err(failed)?;
        let mut own = Vec::with_capacity(slice.said.len());
        for said in slice.said {
            if !self
                .session_repo
                .is_memory_from_peer(peer, project, &said.key())?
            {
                own.push(said);
            }
        }
        slice.said = own;
        Ok(slice)
    }

    /// How much there is for `peer` after `after`.
    pub async fn memory_waiting(&self, peer: &str, project: &str, after: &str) -> Result<usize> {
        let mut keys = std::collections::HashSet::new();
        let mut after = after.to_string();
        loop {
            let slice = self.memory_for_peer(peer, project, &after).await?;
            keys.extend(slice.said.iter().map(Said::key));
            if !slice.more {
                return Ok(keys.len());
            }
            after = slice.next;
        }
    }

    /// Whether the person turned the exchange with a machine off.
    pub fn is_memory_kept_apart(&self, machine: &str) -> Result<bool> {
        self.session_repo.is_memory_kept_apart(machine)
    }

    pub fn keep_memory_apart(&self, machine: &str, apart: bool) -> Result<()> {
        self.session_repo.keep_memory_apart(machine, apart)
    }

    /// Keeps what `peer` said; what is already here stays as it is. Marked
    /// only once stored: a failure is sent again whole.
    pub async fn memory_from_peer(&self, peer: &str, project: &str, said: Vec<Said>) -> Result<()> {
        if said.is_empty() {
            return Ok(());
        }
        let (database, config) = place(project)?;
        let compared = |said: Vec<Said>| {
            let (database, config) = (database.clone(), config.clone());
            async move {
                tokio::task::spawn_blocking(move || compare(&database, &config, said))
                    .await
                    .map_err(failed)?
                    .map_err(failed)
            }
        };
        let (new, mut keys) = compared(said).await?;
        if !new.is_empty() {
            store(config.clone(), &new).await.map_err(failed)?;
            // As ai-memory stored them; one it refused stays out.
            keys.extend(compared(new).await?.1);
        }
        self.session_repo
            .mark_memory_from_peer(peer, project, &keys)
    }

    pub fn memory_exchange(&self, machine: &str, project: &str) -> Result<MemoryExchange> {
        self.session_repo.memory_exchange(machine, project)
    }

    pub fn save_memory_exchange(
        &self,
        machine: &str,
        project: &str,
        at: &MemoryExchange,
    ) -> Result<()> {
        self.session_repo.save_memory_exchange(machine, project, at)
    }

    pub fn forget_memory_from_peer(&self, peer: &str, project: &str) -> Result<()> {
        self.session_repo.forget_memory_from_peer(peer, project)
    }
}
