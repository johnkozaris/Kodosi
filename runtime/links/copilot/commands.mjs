// What Kodosi wants from Copilot: a message, a command, another setting, a stop.
import { display, optional } from '../chat.mjs'
import { offered } from './facts.mjs'
import { copilot, tell } from './link.mjs'

const STOP_MS = 5000
const LATE = new Error()
// What these two do shows in the chat by itself.
const SHOW_THEMSELVES = ['autopilot', 'compact']
// The terminal has these two and shows nothing for them: another conversation is there.
const START_ANEW = ['clear', 'new']

// The messages into a running turn, which Copilot may not have read yet.
const steered = new Map()
let turns = 0

export function turnEnded() {
  turns += 1
  steered.clear()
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

// Copilot gives the answer to a command of its own back. Its queue takes what starts work, and what only its terminal
// has or leaves to the person there. The queue never says which of the two it was.
async function obey({ text }) {
  const { commands } = copilot.session.rpc
  const [, name, input] = /^\/(\S*)\s*([^]*)$/.exec(text)
  const command = offered.get(name)
  const works = command && (command.kind !== 'builtin' || command.schedulable || SHOW_THEMSELVES.includes(command.name))
  const result = command && !works ? await optional(() => commands.invoke({ name, input })) : undefined
  if (result?.kind === 'text') return { said: display(result.text) }
  if (result?.kind === 'completed') return { said: display(result.message ?? '') }
  if (result?.kind === 'add-timeline-entry') return { said: display(result.entry.text) }
  await commands.enqueue({ command: text })
  return { terminal: !works && !START_ANEW.includes(name) && !['agent-prompt', 'set-model', 'set-plan-model'].includes(result?.kind) }
}

// `/rename name`, or `/model name --effort=… --context=…` with at least one of the three.
async function change({ text }) {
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
  const result = await model.switchTo({
    modelId: modelId ?? (await model.getCurrent())?.modelId,
    ...(reasoningEffort ? { reasoningEffort } : modelId && { reasoningEffort: null }),
    ...(contextTier && { contextTier }),
  })
  if (result?.status === 'confirmation_required') throw new Error(result.message || result.status)
}

// Copilot's abort drops the messages that it has not read, so they are taken back first. Kodosi sends them again.
async function stop({ back }) {
  const { session, shown } = copilot
  const running = turns
  let timer
  const late = new Promise((_, reject) => { timer = setTimeout(reject, STOP_MS, LATE) })
  let became = {}
  try {
    let ended = false
    for (const n of back) if (await takeBack(n, late)) ended = true
    if (!ended && running === turns) await Promise.race([session.abort(), late])
  } catch (error) {
    became = error === LATE ? { timedOut: true } : { error: reason(error) }
  } finally {
    clearTimeout(timer)
  }
  // The end of a stop from before a rewind would end a stop from after it.
  if (shown === copilot.shown) tell('did', { stop: true, ...became })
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
