export const VERSION = 1
const QUICK_MS = 200
const FAILURES = 3
export const MOST_PICTURE = 4 * 1024 * 1024
export const MOST_EVENT_PICTURES = 6 * 1024 * 1024
export const MOST_HISTORY_PICTURES = 32 * 1024 * 1024
export const MOST_BATCH = 2 * 1024 * 1024
const MOST_EVENTS = 4096
const MOST_COMMANDS = 256
const DISPLAY_WORDS = 48 * 1024

export async function optional(read) {
  try {
    return await read()
  } catch {
    return undefined
  }
}

// The room holds a request until it has something to say. One that comes back empty and at once,
// a few times in a row, has gone.
async function poll(open, request, pause) {
  let quick = 0
  while (open() && quick < FAILURES) {
    const began = Date.now()
    const found = await request()
    if (found) return found
    quick = Date.now() - began < QUICK_MS ? quick + 1 : 0
    if (pause && quick && quick < FAILURES && !(await pause(100))) return
  }
}

export async function runCommands(open, post, run, pause) {
  const next = async () => {
    const reply = await optional(() => post('/v1/next', {}))
    const commands = reply?.ok && reply.text && await optional(() => JSON.parse(reply.text).commands)
    return Array.isArray(commands) && commands.length > 0 && commands
  }
  for (let commands; (commands = await poll(open, next, pause));) {
    for (const command of commands) run(command)
  }
}

export function answerTo(id, open, post) {
  return poll(open, async () => {
    try {
      const reply = await post('/v1/ask', { ask: id })
      return reply?.ok ? reply.text && JSON.parse(reply.text) : { closed: true }
    } catch {
      return { closed: true }
    }
  })
}

// A large history row travels alone. Copilot also needs a final empty
// part when a rewind removes the whole conversation.
export function* batches(items, limit = MOST_EVENTS) {
  if (items.length <= 1) {
    yield { items, more: false }
    return
  }
  let start = 0
  let size = 0
  for (let i = 0; i < items.length; i++) {
    const length = JSON.stringify(items[i]).length
    if (i > start && (i - start >= limit || size + length > MOST_BATCH)) {
      yield { items: items.slice(start, i), more: true }
      start = i
      size = 0
    }
    size += length
  }
  yield { items: start ? items.slice(start) : items, more: false }
}

// One writer per link. It begins outside of every turn, because Claude ends the requests of everything
// that began in a turn when a person stops that turn. The room uses the batch number to recognize a
// retry after a lost reply. Permission requests wait on the same writer.
export function eventQueue(disconnect) {
  let pending = []
  let batch = 0
  let wake
  let settled
  let settle

  async function accepted(body, send) {
    for (let attempt = 0; attempt < FAILURES; attempt++) {
      const reply = await optional(() => send(body))
      if (reply?.ok) return true
      if (reply?.status === 410) break
    }
    return false
  }

  async function drain(send) {
    while (pending.length) {
      const queued = pending
      pending = []
      for (const { items: events } of batches(queued)) {
        if (!await accepted({ batch: ++batch, events }, send)) return false
      }
    }
    return true
  }

  return {
    push(event) {
      pending.push(event)
      settled ??= new Promise(resolve => { settle = resolve })
      wake?.()
    },
    settled() { return settled },
    async write(send) {
      do {
        if (!pending.length) {
          settle?.()
          settled = undefined
          await new Promise(resolve => { wake = resolve })
        }
      } while (await drain(send))
      pending = []
      disconnect()
      settle()
    },
  }
}

export function commandList(commands) {
  const shown = new Map()
  for (const command of commands) {
    const name = command?.name
    if (typeof name !== 'string' || !name || name.length > 400 || shown.has(name)) continue
    shown.set(name, command)
    if (shown.size === MOST_COMMANDS) break
  }
  return [...shown.values()]
}

export function display(value, limit = DISPLAY_WORDS) {
  if (typeof value !== 'string') return undefined
  if (value.length <= limit) return value
  const last = value.charCodeAt(limit - 1)
  return value.slice(0, last >= 0xd800 && last <= 0xdbff ? limit - 1 : limit)
}

export function mcpInput(input) {
  const out = {}
  for (const key of ['query', 'pattern', 'path', 'filename', 'owner', 'repo', 'name', 'title', 'url']) {
    const value = input?.[key]
    if (typeof value === 'string' && (key !== 'url' || value.length <= 2048)) out[key] = display(value, key === 'url' ? 2048 : 400)
  }
  return out
}

export function brief(value, depth = 0) {
  if (typeof value === 'string') {
    if (value.length <= 8000) return value
    const start = value.length - 3600
    const first = value.charCodeAt(start)
    return display(value, 4000) + '\n…\n' + value.slice(first >= 0xdc00 && first <= 0xdfff ? start + 1 : start)
  }
  if (value === null || typeof value !== 'object' || depth > 6) return value
  if (Array.isArray(value)) return value.slice(0, 100).map(each => brief(each, depth + 1))
  const out = {}
  for (const key of Object.keys(value)) out[key] = brief(value[key], depth + 1)
  return out
}
