// The way from Claude to Kodosi, and what Claude does now.
import { VERSION, eventQueue } from '../chat.mjs'

let socket = ''
let terminal = ''

export const link = Date.now().toString(36)
export const delivery = eventQueue(() => { socket = '' })

// `turn` is the turn that runs. While Kodosi reads a conversation from its start, what happens waits in `early`.
export const claude = { turn: '', early: undefined }

export function open(to, session) {
  socket = to
  terminal = session
}

export function isOpen() {
  return Boolean(socket)
}

export function post($, path, body) {
  return $.http.fetch('http://kodosi' + path, {
    method: 'POST',
    socketPath: socket,
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ v: VERSION, terminal, link, ...body }),
  })
}

export function tell(kind, fields) {
  if (!socket) return
  const event = { k: kind, t: Date.now(), ...fields }
  if (claude.early) claude.early.push(event)
  else delivery.push(event)
}

export async function pause($, ms) {
  try {
    await $.clock.sleep(ms)
    return true
  } catch {
    return false
  }
}

export function reason(error) {
  const words = String(error?.message || error).replace(/^[\w-]+: \$\.[\w.]+: /, '')
  return words.charAt(0).toUpperCase() + words.slice(1)
}
