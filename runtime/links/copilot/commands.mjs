// What Kodosi wants from Copilot: a message, a command, another setting, a stop.
import { display, optional } from '../chat.mjs'
import { offered } from './facts.mjs'
import { copilot, tell } from './link.mjs'
import { fitting } from './questions.mjs'

const STOP_MS = 5000
const LATE = new Error()
// Its queue takes these two as well as what starts work.
const QUEUED = ['autopilot', 'compact']
// The terminal has these two and shows nothing for them: another conversation is there.
const START_ANEW = ['clear', 'new']
// What the chat shows of a command that went into the queue. For a message Copilot has words of its own.
const SHOWN = new Set([
  'user.message', 'session.mode_changed', 'session.model_change', 'session.permissions_changed', 'session.context_changed',
  'session.compaction_start', 'session.compaction_complete', 'session.error',
])
const SHOWN_MS = 10_000
// Copilot's words after somebody stopped the compaction for another model.
const STOPPED = /compaction cancelled|aborted/i
const BEGINS_MS = 500

// The messages into a running turn, which Copilot may not have read yet.
const steered = new Map()
let turns = 0
// The command that went into the queue last, until something shows what became of it.
let queued
// Goes on with a change that waits for the end of the turn.
let rested
let changes = Promise.resolve()

export function turnEnded() {
  turns += 1
  steered.clear()
  rested?.()
  rested = undefined
}

const DOES = {
  prompt: command => answer(command.n, send(command)),
  command: command => answer(command.n, obey(command)),
  change: command => answer(command.n, change(command)),
  stop,
}

export function run(command) {
  DOES[command.do]?.(command)
}

function reason(error) {
  return String(error?.message || error)
}

// Says what became of a command. Kodosi knows none of the numbers from before a rewind any more.
async function answer(n, work) {
  try {
    tell('did', { n, ...await work })
  } catch (error) {
    tell('did', { n, error: reason(error) })
  }
}

async function send({ n, text, mode, steer, pictures = [] }) {
  const { session, shown } = copilot
  if (mode) await session.rpc.mode.set({ mode })
  // A rewind meanwhile gave the message back.
  if (shown !== copilot.shown || !(text || pictures.length)) return
  const receipt = session.send({
    prompt: text,
    attachments: pictures.length ? pictures.map(path => ({ type: 'file', path, displayName: path.split(/[\\/]/).pop() })) : undefined,
    mode: steer ? 'immediate' : undefined,
  })
  if (steer) steered.set(n, { receipt, text })
  await receipt
}

// Copilot can answer a command directly or queue it. A queued command may start work or open a menu in the
// terminal. The queue does not distinguish these cases. Check for chat activity. The terminal may also
// report an unknown command.
async function obey({ text }) {
  const { commands } = copilot.session.rpc
  const [, name, input] = /^\/(\S*)\s*([^]*)$/.exec(text)
  const command = offered.get(name)
  const works = command && (command.kind !== 'builtin' || command.schedulable || QUEUED.includes(command.name))
  try {
    const result = command && !works ? await invoke({ name, input }) : undefined
    if (result?.kind === 'text') return { said: display(result.text) }
    if (result?.kind === 'add-timeline-entry') return { said: display(result.entry.text) }
    // Copilot calls `/model` done and changes nothing. What is more than the name of a model is for its terminal.
    const isLeft = command?.name === 'model' && result?.kind === 'completed'
    if (isLeft && /^\S+$/.test(input) && input !== 'plan') return { said: '', ...await change({ text: `/model ${input}` }) }
    if (result?.kind === 'completed' && !isLeft) {
      return result.message || await shows(text, BEGINS_MS) !== 'user.message' ? { said: display(result.message ?? '') } : {}
    }
    if (START_ANEW.includes(name) || ['agent-prompt', 'set-model', 'set-plan-model'].includes(result?.kind)) {
      await commands.enqueue({ command: text })
      return {}
    }
    const [shown] = await Promise.all([command && shows(text, SHOWN_MS), commands.enqueue({ command: text })])
    if (shown === 'user.message') return {}
    return shown ? { said: '' } : { terminal: true }
  } catch (error) {
    if (keptFromExtensions(error)) return { terminal: true }
    throw error
  } finally {
    queued = undefined
  }
}

async function invoke(command) {
  try {
    return await copilot.session.rpc.commands.invoke(command)
  } catch (error) {
    if (keptFromExtensions(error)) throw error
    return undefined
  }
}

// What widens the permissions of a session Copilot takes only from the person at its terminal.
function keptFromExtensions(error) {
  return reason(error).includes('not available to extensions')
}

// The first thing that the chat shows of the command, or nothing when the queue is through with it and rests.
function shows(text, ms) {
  return new Promise(resolve => {
    queued = { text, resolve }
    setTimeout(resolve, ms)
  })
}

export function follow({ type, agentId, data }) {
  if (!queued || agentId) return
  if (type === 'command.queued' && data.command === queued.text) queued.id = data.requestId
  else if (type === 'command.completed' && data.requestId === queued.id) queued.done = true
  else if (SHOWN.has(type)) queued.resolve(type)
  else if (type === 'session.idle' && queued.done) queued.resolve()
}

// One goes after the other, so a line without a name is for the model that the last one chose.
function change(command) {
  const change = changes.then(() => changeTo(command))
  changes = change.catch(() => {})
  return change
}

// `/rename name`, or `/model` with at least one of a name, `--effort=…` and `--context=…`.
async function changeTo({ text }) {
  const { name, model } = copilot.session.rpc
  const [command, ...words] = text.split(/\s+/)
  if (command === '/rename') {
    await name.set({ name: text.slice(command.length).trim() })
    return
  }
  const given = key => words.find(word => word.startsWith(`--${key}=`))?.slice(key.length + 3)
  const modelId = words.find(word => !word.startsWith('--'))
  const [reasoningEffort, contextTier] = [given('effort'), given('context')]
  if (!modelId && !contextTier) {
    await model.setReasoningEffort({ reasoningEffort })
    return
  }
  const wanted = {
    modelId: modelId ?? (await model.getCurrent())?.modelId,
    ...(reasoningEffort ? { reasoningEffort } : modelId && { reasoningEffort: await usualEffort(modelId) }),
    ...(contextTier && { contextTier }),
    requireAvailable: true,
  }
  try {
    return await switchTo(wanted)
  } catch (error) {
    if (STOPPED.test(reason(error))) return { refused: true }
    throw error
  }
}

// Says in Copilot's words what changed, or what kept Copilot from it. When the conversation does not fit into the
// model, Copilot changes nothing until a person decides.
async function switchTo(wanted) {
  const { model } = copilot.session.rpc
  for (;;) {
    const running = turns
    const { status, message, confirmation, deferred } = await model.switchTo(wanted)
    const said = display(message ?? '')
    if (deferred) {
      // A turn began meanwhile. Copilot changes the model at its end. A stop takes the change back.
      if (running === turns) await new Promise(resolve => { rested = resolve })
      const runs = await model.getCurrent()
      const took = ['modelId', 'reasoningEffort', 'contextTier'].every(key => !wanted[key] || runs?.[key] === wanted[key])
      return took ? { said } : { refused: true }
    }
    if (status !== 'cancelled' && status !== 'confirmation_required') return { said }
    if (!confirmation) return said ? { error: said } : { unavailable: true }
    const decision = await fitting(confirmation)
    if (decision === 'compact') {
      wanted = { ...wanted, compactionDecision: decision }
      continue
    }
    await model.switchTo({ ...wanted, compactionDecision: 'cancel' })
    if (decision !== 'long_context') return { refused: true }
    wanted = { ...wanted, contextTier: decision, compactionDecision: undefined }
  }
}

// The effort that a model has when nobody chose one. Copilot's own `/model` names it too, and so the chat can say it.
async function usualEffort(modelId) {
  const policy = await optional(() => copilot.session.rpc.model.getSelectionPolicy())
  return policy?.models?.find(model => model.modelId === modelId)?.defaultReasoningEffort ?? null
}

// Copilot's abort drops the messages that it has not read, so they are taken back first. Kodosi sends them again.
async function stop({ back }) {
  const { shown } = copilot
  const running = turns
  let timer
  const late = new Promise((_, reject) => { timer = setTimeout(reject, STOP_MS, LATE) })
  let became = {}
  try {
    let ended = false
    for (const n of back) if (await takeBack(n, late)) ended = true
    if (!ended && running === turns) await Promise.race([abort(), late])
  } catch (error) {
    became = error === LATE ? { timedOut: true } : { error: reason(error) }
  } finally {
    clearTimeout(timer)
  }
  // The end of a stop from before a rewind would end a stop from after it.
  if (shown === copilot.shown) tell('did', { stop: true, ...became })
}

// A compaction that a person asked for has a stop of its own, as in Copilot's terminal.
async function abort() {
  const { session } = copilot
  const compaction = await optional(() => session.rpc.history.abortManualCompaction())
  if (!compaction?.aborted) await session.abort()
}

// Takes a message back that Copilot has not read. Says whether its turn ended with that.
async function takeBack(n, late) {
  const message = steered.get(n)
  if (!message) return false
  const messageId = await Promise.race([message.receipt.catch(() => null), late])
  if (!messageId || steered.get(n) !== message) return false
  // A second stop waits for what the first one asked for.
  message.withdrawal ??= copilot.session.rpc.queue.withdrawMessage({ messageId, expectedPrompt: message.text })
    .catch(error => {
      message.withdrawal = null
      throw error
    })
  const result = await Promise.race([message.withdrawal, late])
  steered.delete(n)
  if (result.removed) tell('did', { n, back: true })
  return result.interrupted
}
