// What Copilot asks a person: whether it may do something, a form, a plan, how to fit into another model.
import { answerTo, brief } from '../chat.mjs'
import { copilot, delivery, isOpen, link, post, tell } from './link.mjs'

// Copilot goes on asking in its terminal as long as nothing comes from here.
const UNANSWERED = new Promise(() => {})
let asks = 0

async function ask(kind, request) {
  const { early, shown } = copilot
  if (early) {
    await shown
    if (shown !== copilot.shown) return { closed: true }
  }
  if (!isOpen()) return null
  const id = `${link}-${++asks}`
  tell('ask', { ask: id, [kind]: brief(request) })
  await delivery.settled()
  return answerTo(id, isOpen, post)
}

export async function decide(request) {
  const answer = await ask('request', request)
  return answer?.decision ?? { kind: 'no-result' }
}

export async function form({ message, requestedSchema }) {
  const answer = await ask('form', { message, requestedSchema })
  return answer?.decision ?? (answer?.closed ? { action: 'cancel' } : UNANSWERED)
}

export async function plan(request) {
  const answer = await ask('plan', request)
  const decision = answer?.decision
  if (!decision) return answer?.closed ? { approved: false } : UNANSWERED
  if (decision.approved && decision.selectedAction?.startsWith('autopilot')) {
    try {
      await copilot.session.rpc.permissions.setApproveAll({ enabled: true, source: 'autopilot_confirmation' })
    } catch (error) {
      tell('did', { plan: decision.selectedAction, error: String(error?.message || error) })
    }
  }
  return decision
}

// The question that Copilot's own `/model` asks only in the terminal, in its words. As a form it shows there and
// in the chat, and the first answer counts.
export async function fitting({ targetModelDisplayName: model, currentTokens, targetLimit, longContextLimit, historyConversionModelDisplayName: reader }) {
  const count = tokens => tokens.toLocaleString()
  const [title, message, options] = reader
    ? [`Switch to ${model}?`,
      `${reader} will summarize the earlier conversation as text so ${model} can read it, using one extra request.`,
      { compact: 'Summarize and switch' }]
    : ['Compact conversation before switching?',
      `Your conversation is using ~${count(currentTokens)} tokens, which exceeds ${model}'s prompt limit of ${count(targetLimit)} tokens.`,
      { compact: 'Compact and switch', ...longContextLimit && { long_context: `Switch with long context (${count(longContextLimit)}-token limit)` } }]
  const oneOf = Object.entries({ ...options, cancel: 'Keep current model' }).map(([value, label]) => ({ const: value, title: label }))
  const { action, content } = await copilot.session.ui.elicitation({
    message,
    requestedSchema: { type: 'object', properties: { decision: { type: 'string', title, oneOf } }, required: ['decision'] },
  })
  return action === 'accept' ? content.decision : 'cancel'
}
