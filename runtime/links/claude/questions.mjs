// What Claude asks a person: whether it may do something, a question of its own, a plan.
import { answerTo, brief } from '../chat.mjs'
import { delivery, isOpen, link, post, tell } from './link.mjs'

const MOST_CHECKS = 64
// The tools with which Claude asks a person. A yes to them is the answer.
const PERSONS = new Set(['AskUserQuestion', 'ExitPlanMode'])

// The calls that Claude checked and has to ask for, until somebody decides.
export const checks = new Map()
let asks = 0

// The request does not name its call. Equal ones of one agent come in the order of their checks.
function takeCheck({ agent_id: agent, tool_name: tool, tool_input: asked }) {
  const input = JSON.stringify(asked)
  for (const [call, check] of checks) {
    if (check.agent !== agent || check.tool !== tool || check.input !== input) continue
    checks.delete(call)
    return { call, reads: check.reads }
  }
}

// While Claude plans, it does not hear a yes of a module, except for what only reads, for its questions
// and for the plan. It hears a no.
function hearsYes(e, check) {
  return e.permission_mode !== 'plan' || check?.reads || PERSONS.has(e.tool_name)
}

async function answerOf($, id, signal) {
  await delivery.settled()
  const answer = await answerTo(id, () => isOpen() && !signal.aborted, (path, body) => post($, path, body))
  return answer?.decision
}

export function hearQuestions(on) {
  on('tool.check', async ($, e, next) => {
    const decided = await next(e)
    if (isOpen() && !next.signal.aborted && decided?.decision === 'ask' && e.tool_use_id) {
      if (checks.size >= MOST_CHECKS) checks.delete(checks.keys().next().value)
      checks.set(e.tool_use_id, { agent: e.agentId, tool: e.tool, input: JSON.stringify(e.input), reads: e.isReadOnly })
    }
    return decided
  })

  on('classic.PermissionRequest', async ($, e, next) => {
    const { signal } = next
    if (!isOpen() || signal.aborted) return next(e)
    const id = `${link}-${++asks}`
    const check = takeCheck(e)
    tell('ask', {
      ask: id,
      call: check?.call,
      terminal: !hearsYes(e, check),
      tool: e.tool_name,
      input: brief(e.tool_input),
      suggestions: e.permission_suggestions,
      mode: e.permission_mode,
      agent: e.agent_id,
    })
    let cancel
    const cancelled = new Promise(resolve => { cancel = () => resolve() })
    signal.addEventListener('abort', cancel, { once: true })
    try {
      const decision = await Promise.race([answerOf($, id, signal), cancelled])
      if (!signal.aborted && decision) return { decision }
    } finally {
      signal.removeEventListener('abort', cancel)
    }
    tell('releaseAsk', { ask: id })
    return next(e)
  })
}
