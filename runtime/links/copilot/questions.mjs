// What Copilot asks a person: whether it may do something, a form, a plan.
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
