// What the chat shows beside the conversation: the model and its mode, tasks, commands, quota and credits.
import { commandList, display, optional } from '../chat.mjs'
import { copilot, tell } from './link.mjs'

const QUOTA = ['remainingPercentage', 'isUnlimitedEntitlement', 'usageAllowedWithExhaustedQuota', 'resetDateEpochMs']
const NANO_PER_CREDIT = 1e9

// The commands that Copilot tells of, by each of their names.
export const offered = new Map()

export async function facts() {
  const { rpc, sessionId } = copilot.session
  const [current, mode, permissions, measured] = await Promise.all([
    optional(() => rpc.model.getCurrent()),
    optional(() => rpc.mode.get()),
    optional(() => rpc.permissions.getMode()),
    optional(() => rpc.metadata.contextInfo({ promptTokenLimit: 0, outputTokenLimit: 0, resolveOutputTokenLimit: false })),
  ])
  const context = measured?.contextInfo
  return {
    agent: 'copilot',
    session: sessionId,
    cwd: process.cwd(),
    model: current?.modelId,
    effort: current?.reasoningEffort,
    contextTier: current?.contextTier,
    mode,
    permissions: permissions?.mode,
    context: context && { currentTokens: context.totalTokens, tokenLimit: context.limit },
  }
}

// Reads something anew and tells it, unless it is read once more meanwhile or Copilot shows another conversation.
function reading(kind, read) {
  let latest = 0
  return async () => {
    const own = ++latest
    const { shown } = copilot
    const fields = await optional(() => read(copilot.session.rpc))
    if (fields && own === latest && shown === copilot.shown) tell(kind, fields)
  }
}

export const readTasks = reading('tasks', async rpc => {
  const todos = await rpc.plan.readSqlTodosWithDependencies()
  return todos && { rows: todos.rows.slice(0, 64).map(({ title, status }) => ({ title, status })) }
})

const readCommands = reading('commands', async rpc => {
  const { commands } = await rpc.commands.list()
  offered.clear()
  for (const command of commands) for (const name of [command.name, ...command.aliases ?? []]) offered.set(name, command)
  // Of what a skill takes Copilot says only that it takes instructions.
  return { commands: commandList(commands).map(({ name, description, input, kind }) => ({
    name, description: display(description, 400), hint: kind === 'skill' ? undefined : display(input?.hint, 400), origin: display(kind, 400),
  })) }
})

export const readQuota = reading('quota', async rpc => {
  const quota = (await rpc.quota.get())?.snapshots?.premium_interactions
  return quota && { quota: Object.fromEntries(QUOTA.map(field => [field, quota[field]])) }
})

export const readCredits = reading('credits', async rpc => {
  const [metrics, snapshot] = await Promise.all([
    optional(() => rpc.usage.getMetrics()),
    optional(() => rpc.metadata.snapshot()),
  ])
  if (!metrics) return undefined
  const known = metrics.aiCreditsStatus !== 'unavailable' && Number.isFinite(metrics.totalNanoAiu)
  return { used: known ? metrics.totalNanoAiu / NANO_PER_CREDIT : undefined, limit: snapshot?.sessionLimits?.maxAiCredits }
})

export function readAll() {
  readCommands()
  readTasks()
  readQuota()
  readCredits()
}
