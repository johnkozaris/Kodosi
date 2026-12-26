// The chat of Claude: tells Kodosi what happens in its conversation, and does what Kodosi says.
import { batches, optional, runCommands } from './chat.mjs'
import { facts, hearFacts, set, settings } from './claude/facts.mjs'
import { earlier } from './claude/history.mjs'
import { claude, delivery, isOpen, open, pause, post, tell } from './claude/link.mjs'
import { forget, hearMessages, send } from './claude/messages.mjs'
import { checks, hearQuestions } from './claude/questions.mjs'
import { hearRows } from './claude/rows.mjs'
import { hearTurns, stop } from './claude/turns.mjs'

const HISTORY_PART = 20

// Tells the conversation from its start, and then what happened while it was read.
async function hello($, rewound) {
  forget()
  const early = []
  claude.early = early
  const [known, rows] = await Promise.all([facts($), optional(() => earlier($))])
  if (claude.early !== early) return
  claude.early = undefined
  tell('hello', { ...known, rewound })
  const arrived = new Set(early.filter(event => event.k === 'row').map(event => event.uuid))
  const history = (rows ?? []).filter(row => !arrived.has(row.uuid))
  if (history.length) for (const { items, more } of batches(history, HISTORY_PART)) tell('history', { rows: items, more })
  for (const event of early) delivery.push(event)
}

function run($, command) {
  if (command.do === 'stop') stop($)
  else if (command.do === 'settings') settings($)
  else if (command.do === 'set') set($, command)
  else send($, command)
}

export function register(on) {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    const socket = e.isInteractive && await $.env.get('KODOSI_AGENT_LINK')
    const session = socket && await $.env.get('KODOSI_SESSION_ID')
    if (!session) return started
    open(socket, session)
    delivery.write(body => post($, '/v1/events', body))
    await hello($)
    await delivery.settled()
    runCommands(isOpen, (path, body) => post($, path, body), command => run($, command), ms => pause($, ms))
    return started
  })

  // Another conversation, or this one from an earlier point. Claude has it only when the load is over,
  // after the end of the old one.
  on('session.load', async ($, e, next) => {
    const result = await next(e)
    if (isOpen() && result.id) await hello($, (result.id === e.id && Boolean(e.messages)) || undefined)
    return result
  })

  on('session.end', ($, e, next) => {
    checks.clear()
    forget()
    claude.early = undefined
    tell('end', { reason: e.reason })
    return next(e)
  })

  hearMessages(on)
  hearRows(on)
  hearTurns(on)
  hearQuestions(on)
  hearFacts(on)
}
