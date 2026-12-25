// What Claude does in a turn: its words, thoughts and calls, its helpers, and how it ends.
import { brief, display } from '../chat.mjs'
import { claude, isOpen, pause, tell } from './link.mjs'
import { checks } from './questions.mjs'
import { resultOf } from './rows.mjs'

// The turn that the chat stops, and the commands that Claude moved into the background because of that.
let stopping = ''
const moved = []

export async function stop($) {
  const stopped = claude.turn
  if (!stopped || stopping === stopped) return
  stopping = stopped
  try {
    await $.turn.abort({ turnId: stopped })
  } catch {
    if (stopping === stopped) stopping = ''
    return
  }
  // Claude tells of a moved command only when the turn is over already.
  for (let waited = 0; waited < 20; waited += 1) {
    while (moved.length) await halt($, moved.shift())
    if (!await pause($, 50)) break
  }
  if (stopping !== stopped) return
  stopping = ''
  moved.length = 0
}

async function halt($, { call, task }) {
  let ok = false
  try {
    ok = !(await $.tool.call({ tool: 'TaskStop', task_id: task }))?.deny
  } catch {
    // The chat says that it still runs.
  }
  tell('halted', { id: call, ok })
}

export function hearTurns(on) {
  on('turn.start', async ($, e, next) => {
    if (!e.agentId) claude.turn = e.turnId
    tell('turn', { agent: e.agentId })
    return next(e)
  })

  on('turn.step', async function* ($, e, next) {
    if (!isOpen() || e.agentId) return yield* next(e)
    const stream = next(e)
    tell('step', { model: e.model, effort: e.effort })
    let item
    try {
      item = await stream.next()
      while (!item.done) {
        const { kind, index: block, id, name, text } = item.value
        if (kind === 'text') tell('text', { block, text })
        else if (kind === 'tool') tell('tool', { id, name })
        else if (kind === 'thinking') tell('think', { block, text: display(text) })
        const input = yield item.value
        item = await stream.next(input)
      }
      return item.value
    } finally {
      const calls = item?.done ? item.value?.serverToolUses : undefined
      const serverTools = calls?.slice(0, 100).map(({ id, name, endedAt }) => ({ id, name: display(name, 400), finished: Number.isFinite(endedAt) }))
      tell('stepEnd', { serverTools })
      if (item && !item.done) await stream.return?.()
    }
  })

  on('turn.complete', async ($, e, next) => {
    if (!e.agentId && claude.turn === e.turnId) claude.turn = ''
    for (const [call, { agent }] of checks) if (agent === e.agentId) checks.delete(call)
    tell('turnEnd', { agent: e.agentId, ms: e.durationMs, reason: e.reason })
    return next(e)
  })

  // Using tool.call or tool.run here disables backgrounding and live output.
  on('classic.PostToolUse', async ($, e, next) => {
    const { tool_use_id: call, tool_name: name, tool_response: result } = e
    tell('done', { id: call, ...resultOf(name, result) })
    if (stopping && result?.backgroundedByTurnAbort && result.backgroundTaskId) moved.push({ call, task: result.backgroundTaskId })
    return next(e)
  })

  on('agent.spawn', async ($, e, next) => {
    const spawned = await next(e)
    tell('agent', { call: e.tool_use_id, id: spawned?.agentId, description: e.description })
    return spawned
  })

  on('session.stop', async ($, e, next) => {
    tell('stop', {})
    return next(e)
  })

  on('classic.StopFailure', async ($, e, next) => {
    if (!e.agent_id) tell('failure', { error: brief(e.error), details: brief(e.error_details) })
    return next(e)
  })

  on('classic.PreCompact', async ($, e, next) => {
    if (!e.agent_id) tell('compact', { phase: 'start' })
    return next(e)
  })

  on('classic.PostCompact', async ($, e, next) => {
    if (!e.agent_id) tell('compact', { phase: 'end' })
    return next(e)
  })
}
