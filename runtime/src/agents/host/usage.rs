//! How much of its plan each signed-in account of this computer has used.

use std::{sync::Arc, time::Duration};

use futures_util::{StreamExt as _, stream};
use serde_json::Value;

use super::{
    AccountUsage, Agent, AgentAccount, AgentInfo, AgentUsageReply, Launcher, UsageLevel,
    UsageLimit, runner, server::Process, shell,
};
use crate::identity::now_ms;

const READING_LIFE: Duration = Duration::from_secs(60);
const READS_AT_ONCE: usize = 3;
const READ_TIME: Duration = Duration::from_secs(20);
const MOST_SCOPE_CHARS: usize = 32;
pub(super) const MOST_ACCOUNT_CHARS: usize = 256;
const NEAR: u8 = 80;
pub(super) const SESSION_MINUTES: u32 = 5 * 60;
pub(super) const WEEK_MINUTES: u32 = 7 * 24 * 60;

/// What a session's agent said about its plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlanReading {
    pub(crate) agent: Agent,
    pub(crate) account: Option<String>,
    pub(crate) read_at_ms: u64,
    pub(crate) limits: Vec<UsageLimit>,
}

impl UsageLimit {
    pub(crate) fn active_at(&self, now_ms: u64) -> bool {
        self.resets_at_ms.is_none_or(|reset| reset > now_ms)
    }
}

impl Launcher {
    pub(crate) async fn usage(self: &Arc<Self>, reported: &[PlanReading]) -> AgentUsageReply {
        let catalog = self.known_catalog(false).await;
        let mut accounts = Vec::new();
        let mut shown = Vec::new();
        for info in &catalog.agents {
            if !info.installed || !info.reports_usage {
                continue;
            }
            if info.agent == Agent::Antigravity {
                let now = now_ms();
                let said = shown_by_sessions(info, reported, now);
                let fresh = said.filter(|usage| {
                    Duration::from_millis(now.saturating_sub(usage.read_at_ms)) < READING_LIFE
                });
                if fresh.is_some() {
                    shown.extend(fresh);
                } else if let Some(account) = self.antigravity_account(info).await {
                    accounts.push((info.agent, account));
                }
                continue;
            }
            let signed_in = info.accounts.iter().filter(|own| own.identity.is_some());
            accounts.extend(signed_in.map(|account| (info.agent, account.clone())));
        }
        self.plans.keep_only(|key| accounts.contains(key));
        let read: Vec<_> = stream::iter(accounts)
            .map(|(agent, account)| self.plan(agent, account))
            .buffered(READS_AT_ONCE)
            .collect()
            .await;
        let now = now_ms();
        let read = read.into_iter().flatten();
        shown.extend(read.filter_map(|usage| current(usage, now)));
        AgentUsageReply { accounts: shown }
    }

    async fn plan(&self, agent: Agent, account: AgentAccount) -> Option<AccountUsage> {
        let kept = self.plans.of((agent, account.clone()));
        let reading = async {
            match self.read_plan(agent, &account).await {
                Ok(limits) => Some(AccountUsage {
                    agent,
                    account: account.name.clone(),
                    limits,
                    read_at_ms: now_ms(),
                }),
                Err(error) => {
                    tracing::warn!(%error, agent = agent.name(), "plan usage not read; the last reading stays");
                    kept.last()?.1
                }
            }
        };
        kept.get(|at, _| at.elapsed() < READING_LIFE, reading).await
    }

    async fn read_plan(
        &self,
        agent: Agent,
        account: &AgentAccount,
    ) -> Result<Vec<UsageLimit>, String> {
        let label = agent.label();
        let plan = agent.known().plan.as_ref();
        let plan = plan.ok_or_else(|| format!("Kodosi reads no plan usage from {label}."))?;
        let runner = runner(&self.shell, &self.home, agent, account)
            .await
            .ok_or_else(|| format!("{label} is not installed."))?;
        let mut process =
            Process::start(agent, &runner, &self.home, plan.arguments, plan.is_asked)?;
        let limits = tokio::time::timeout(READ_TIME, (plan.read)(&mut process))
            .await
            .map_err(|_| format!("{label} did not report its usage in time."))??;
        process.finish().await;
        Ok(limits)
    }

    /// Only `--status` is safe before a sign-in. What it says tells one account from the next here,
    /// and no viewer gets it.
    async fn antigravity_account(&self, info: &AgentInfo) -> Option<AgentAccount> {
        let mut account = info.accounts.first()?.clone();
        let facts = shell::facts(&self.shell, false).await;
        let program = facts.executable(info.agent.program())?;
        let status = facts.run(&program, &["login", "--status"]).await?;
        let status = status.trim();
        account.identity = Some(status.to_owned());
        (!status.is_empty() && status.len() <= MOST_ACCOUNT_CHARS).then_some(account)
    }
}

/// What the sessions say, unless they are signed in to different accounts.
pub(super) fn shown_by_sessions(
    info: &AgentInfo,
    reported: &[PlanReading],
    now: u64,
) -> Option<AccountUsage> {
    let readings = reported
        .iter()
        .filter(|reading| reading.agent == info.agent);
    let mut accounts = readings
        .clone()
        .filter_map(|reading| reading.account.as_ref());
    let account = accounts.next();
    if accounts.any(|other| Some(other) != account) {
        return None;
    }
    let newest = readings
        .filter(|reading| reading.account.as_ref() == account)
        .max_by_key(|reading| reading.read_at_ms)?;
    let usage = AccountUsage {
        agent: info.agent,
        account: info.accounts.first()?.name.clone(),
        limits: newest.limits.clone(),
        read_at_ms: newest.read_at_ms,
    };
    current(usage, now)
}

fn current(mut usage: AccountUsage, now_ms: u64) -> Option<AccountUsage> {
    usage.limits.retain(|limit| limit.active_at(now_ms));
    (!usage.limits.is_empty()).then_some(usage)
}

/// One limit. Only a plan that is used up shows as full.
pub(super) fn limit(
    minutes: Option<u32>,
    percent: f64,
    warned: bool,
    continues: bool,
) -> Option<UsageLimit> {
    if !percent.is_finite() || minutes == Some(0) {
        return None;
    }
    let used = if percent >= 100.0 {
        100
    } else {
        percent.round().clamp(0.0, 99.0) as u8
    };
    Some(UsageLimit {
        minutes,
        scope: None,
        model: None,
        used,
        level: if used >= 100 && !continues {
            UsageLevel::Reached
        } else if warned || used >= NEAR {
            UsageLevel::Near
        } else {
            UsageLevel::Normal
        },
        resets_at_ms: None,
    })
}

pub(super) fn moment(text: &Value) -> Option<u64> {
    let format = &time::format_description::well_known::Rfc3339;
    let moment = time::OffsetDateTime::parse(text.as_str()?, format).ok()?;
    u64::try_from(moment.unix_timestamp_nanos() / 1_000_000).ok()
}

pub(super) fn scope_name(name: &Value) -> Option<String> {
    let name = name.as_str()?.trim();
    (!name.is_empty()
        && name.chars().count() <= MOST_SCOPE_CHARS
        && !name.chars().any(char::is_control))
    .then(|| name.to_owned())
}
