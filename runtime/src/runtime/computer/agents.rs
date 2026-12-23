//! The agents of this computer for those who look at them: which there are, what they offer, how
//! the next one starts, and their installs.

use std::sync::Arc;

use super::{Here, Runtime};
use crate::{
    Command, Error, Result,
    agents::{Agent, AgentChoiceChange, AgentTaskKind, AgentsLook, PlanReading},
    protocol::Reply,
};

impl Here {
    /// What the sessions here say of their agents' plans.
    fn reported_plans(&self) -> Vec<PlanReading> {
        let mut plans = Vec::new();
        for local in self.local.values() {
            let chat = &local.terminal.chat;
            plans.extend(chat.app_plan());
            let linked = chat.linked();
            let linked = linked.borrow();
            let plan = linked.as_ref().and_then(|agent| agent.plan.as_ref());
            plans.extend(plan.map(|plan| plan.reading()));
        }
        plans
    }
}

impl Runtime {
    pub(super) fn read_agents(
        &mut self,
        command: &Command,
        after: Option<u64>,
        look: &AgentsLook,
    ) -> Result<()> {
        self.job_capacity()?;
        let (launcher, reported) = (Arc::clone(&self.here.launcher), self.here.reported_plans());
        let (look, wanted) = (look.clone(), look.clone());
        let looking = async move { Ok(launcher.look(wanted, after, reported).await) };
        self.spawn_for(command, looking, move |runtime, command, has_news| {
            // It is put together here, so that of two answers the later one is the newer one.
            let agents = has_news.then(|| runtime.here.launcher.shown(&look));
            runtime.reply(command, Reply::Agents { agents });
            Ok(())
        });
        Ok(())
    }

    pub(super) fn choose_agent(
        &mut self,
        command: &Command,
        change: &AgentChoiceChange,
    ) -> Result<()> {
        self.job_capacity()?;
        let launcher = Arc::clone(&self.here.launcher);
        launcher.choose(change);
        let saving = async move {
            launcher.saved().await;
            Ok(())
        };
        self.spawn_for(command, saving, |runtime, command, ()| {
            let choice = runtime.here.launcher.choice();
            runtime.reply(command, Reply::AgentChoice { choice });
            Ok(())
        });
        Ok(())
    }

    pub(super) fn set_up_agent(&mut self, command: &Command, agent: Agent, kind: AgentTaskKind) {
        self.postpone_restart();
        self.here.launcher.set_up(agent, kind);
        self.result(command);
    }

    pub(super) fn add_agent_account(
        &mut self,
        command: &Command,
        agent: Agent,
        name: &str,
    ) -> Result<()> {
        self.job_capacity()?;
        let (launcher, name) = (Arc::clone(&self.here.launcher), name.to_owned());
        let adding = async move {
            let added = launcher.add_account(agent, &name).await;
            added.map_err(Error::Text)
        };
        self.spawn_for(command, adding, |runtime, command, ()| {
            runtime.result(command);
            Ok(())
        });
        Ok(())
    }
}
