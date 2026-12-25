import {
  VERSION,
  answerTo, batches, brief, commandList, display, eventQueue, mcpInput, optional, runCommands,
  MOST_EVENT_PICTURES, MOST_HISTORY_PICTURES, MOST_PICTURE,
} from './chat.mjs'

const HISTORY = 1000
const HISTORY_PART = 20
const ASKED = 64
const COMMAND_WORDS = 160
const SHOWN_MS = 1500
const ENTER_MS = 3000
const MOST_WRITTEN = 64
const PICKERS = new Set(['rewind'])
const moved = []
const asked = new Map()
const loaded = Date.now().toString(36)
let socket = ''
let sessionId = ''
let turn = ''
let stopping = ''
let greeting
let catalog = 0
let asks = 0
let mode = ''
let bypass = false
let picking = 0
let chosen = ''
// What a person wrote, in the chat or in Claude's own prompt box, until the conversation has it.
const written = []
let entering
let saying = Promise.resolve()

function post($, path, body) {
  return $.http.fetch('http://kodosi' + path, {
    method: 'POST',
    socketPath: socket,
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ v: VERSION, terminal: sessionId, link: loaded, ...body }),
  })
}

const delivery = eventQueue(() => { socket = '' })

function tell($, kind, fields) {
  if (!socket) return
  const event = { k: kind, t: Date.now(), ...fields }
  if (greeting) greeting.push(event)
  else delivery.push(event)
}

function newMode($, to, from, fields) {
  if (typeof to !== 'string' || !to) return
  mode = to
  if (to === 'bypassPermissions' || from === 'bypassPermissions') bypass = true
  tell($, 'mode', { mode: to, from: typeof from === 'string' ? from : undefined, ...fields })
}

async function modesOff($) {
  const [permissions, auto] = await Promise.all([
    optional(() => $.settings.read({ key: 'permissions' })),
    optional(() => $.settings.read({ key: 'disableAutoMode' })),
  ])
  return {
    autoOff: auto === 'disable' || permissions?.disableAutoMode === 'disable',
    bypassOff: permissions?.disableBypassPermissionsMode === 'disable',
  }
}

async function slashCommands($) {
  try {
    return commandList((await $.command.list()).filter(command => !command.name.startsWith('_')))
      .map(command => ({
        name: command.name,
        description: display(String(command.description || ''), COMMAND_WORDS),
        origin: display(command.plugin || command.source, COMMAND_WORDS),
        hint: display(command.argumentHint, COMMAND_WORDS),
      }))
  } catch (error) {
    return undefined
  }
}

async function refreshCommands($) {
  if (!socket) return
  const current = ++catalog
  const commands = await slashCommands($)
  if (commands && current === catalog) tell($, 'commands', { commands })
}

function reason(error) {
  const words = String(error && error.message ? error.message : error).replace(/^[\w-]+: \$\.[\w.]+: /, '')
  return words.charAt(0).toUpperCase() + words.slice(1)
}

function toolInput(name, input) {
  if (typeof name !== 'string' || !name.startsWith('mcp__')) return brief(input)
  return mcpInput(input)
}

function source(hit) {
  if (!hit || typeof hit.url !== 'string' || hit.url.length > 2048) return []
  return [{ title: display(hit.title, COMMAND_WORDS), url: hit.url }]
}

function searchSources(result) {
  if (!Array.isArray(result?.results)) return undefined
  const sources = []
  for (const group of result.results.slice(0, 64)) {
    if (!Array.isArray(group?.content)) continue
    sources.push(...group.content.slice(0, 16 - sources.length).flatMap(source))
    if (sources.length === 16) break
  }
  return sources
}

function blocks(content, visible = false, left = { pictures: MOST_EVENT_PICTURES }, words = display) {
  if (typeof content === 'string') return [{ type: 'text', text: words(content) }]
  if (!Array.isArray(content)) return []
  return content.slice(0, 100).map(block => {
    if (!block || typeof block !== 'object') return { type: 'unknown' }
    if ((block.type === 'text' || block.type === 'thinking') && Array.isArray(block.annotations?.audience) && !block.annotations.audience.includes('user')) return { type: 'unknown' }
    if (block.type === 'text') {
      const sources = visible && Array.isArray(block.citations) ? block.citations
        .slice(0, 64).filter(citation => citation?.type === 'web_search_result_location').flatMap(source).slice(0, 16) : undefined
      return { type: 'text', text: typeof block.text === 'string' ? words(block.text) : '', sources }
    }
    if (visible && block.type === 'thinking' && block.display !== 'omitted' && typeof block.signature === 'string' && block.signature && typeof block.thinking === 'string') {
      return { type: 'thinking', text: display(block.thinking) }
    }
    if (block.type === 'tool_use') return { type: 'tool_use', id: block.id, name: block.name, input: toolInput(block.name, block.input) }
    if (block.type === 'tool_result') {
      return { type: 'tool_result', tool_use_id: block.tool_use_id, is_error: block.is_error === true, content: blocks(block.content, false, left, brief) }
    }
    if (block.type === 'image') return { type: 'image', picture: picture(block.source, left) }
    return { type: String(block.type) }
  })
}

function picture(source, left) {
  const data = source && source.type === 'base64' ? source.data : undefined
  if (typeof data !== 'string' || data.length > MOST_PICTURE || data.length > left.pictures) return undefined
  left.pictures -= data.length
  return data
}

function unpictured(response) {
  if (!response || response.type !== 'image' || !response.file) return response
  const { base64, ...file } = response.file
  return { ...response, file }
}

function resultPictures(result, left) {
  return (Array.isArray(result) ? result : [result])
    .filter(image => image && image.type === 'image')
    .slice(0, 8)
    .map(image => ({
      type: 'image',
      picture: picture(image.file ? { type: 'base64', data: image.file.base64 } : image.source, left),
    }))
}

function earlier(rows) {
  const out = []
  for (const row of Array.isArray(rows) ? rows : []) {
    if (!row || (!row.text && !(row.toolUses && row.toolUses.length))) continue
    if (row.role === 'assistant' && row.text === 'No response requested.' && !row.toolUses?.length
      && out.at(-1)?.toolUses.some(use => use.interrupted)) continue
    const left = { pictures: MOST_EVENT_PICTURES }
    out.push({
      role: row.role,
      text: display(row.text),
      uuid: row.uuid,
      toolUses: (row.toolUses || []).map(use => ({
        tool: use.tool,
        input: toolInput(use.tool, use.input),
        text: brief(use.text),
        isError: use.isError === true,
        interrupted: use.isError && typeof use.text === 'string' && use.text.startsWith('[Tool call interrupted:'),
        pending: use.text === undefined && use.result === undefined && !use.isError ? use.tool_use_id : undefined,
        pictures: resultPictures(use.result, left),
        sources: use.tool === 'WebSearch' ? searchSources(use.result) : undefined,
      })),
    })
  }
  const left = { pictures: MOST_HISTORY_PICTURES }
  for (const row of out.slice().reverse()) {
    for (const use of row.toolUses) {
      for (const image of use.pictures) image.picture = picture({ type: 'base64', data: image.picture }, left)
    }
  }
  return out
}

async function hello($, rewoundSession) {
  catalog += 1
  written.length = 0
  const early = []
  greeting = early
  const [session, model, cwd, usage, disabled, commands, settings, rows] = await Promise.all([
    rewoundSession ?? optional(() => $.session.id()),
    optional(() => $.session.model()),
    optional(() => $.session.cwd()),
    optional(() => $.session.usage()),
    modesOff($),
    slashCommands($),
    offersSettings($),
    optional(async () => earlier(await $.session.messages({ last: HISTORY }))),
  ])
  if (greeting !== early) return
  greeting = undefined
  if (picking) tell($, 'did', { n: picking })
  picking = 0
  const facts = { agent: 'claude', session, model, cwd, usage, ...disabled, commands, settings, mode: mode || undefined, bypass }
  if (rewoundSession) facts.rewound = true
  tell($, 'hello', facts)
  const arriving = new Set(early.filter(event => event.k === 'row' && event.uuid).map(event => event.uuid))
  const history = (rows || []).filter(row => !arriving.has(row.uuid))
  if (history.length) {
    for (const { items } of batches(history, HISTORY_PART)) tell($, 'history', { rows: items })
  }
  for (const event of early) delivery.push(event)
}

async function pause($, ms) {
  try {
    await $.clock.sleep(ms)
    return true
  } catch {
    return false
  }
}

async function stop($) {
  const stopped = turn
  if (!stopped || stopping === stopped) return
  stopping = stopped
  try {
    await $.turn.abort({ turnId: stopped })
  } catch (error) {
    if (stopping === stopped) stopping = ''
    return
  }
  for (let waited = 0; waited < 20; waited += 1) {
    while (moved.length > 0) {
      const command = moved.shift()
      let ok = false
      try {
        const stopped = await $.tool.call({ tool: 'TaskStop', task_id: command.task })
        ok = !(stopped && stopped.deny)
      } catch (error) {
        ok = false
      }
      tell($, 'halted', { id: command.call, ok })
    }
    if (!(await pause($, 50))) break
  }
  if (stopping !== stopped) return
  stopping = ''
  moved.length = 0
}

async function offersSettings($) {
  try {
    await $.config.list()
    return true
  } catch (error) {
    return false
  }
}

async function settings($) {
  let rows = []
  try {
    rows = await $.config.list()
  } catch (error) {
    rows = []
  }
  tell($, 'settings', { rows: Array.isArray(rows) ? rows : [] })
}

async function set($, command) {
  const key = String(command.key)
  try {
    const result = await $.config.set({ key, value: command.value })
    if (result && result.deny !== undefined) {
      tell($, 'set', { key, deny: String(result.deny) })
      return
    }
    tell($, 'set', { key, value: result && result.value !== undefined ? result.value : command.value })
  } catch (error) {
    tell($, 'set', { key, deny: reason(error) })
    return
  }
  settings($)
}

// Claude names whoever submits a prompt as its author. So the words of a person go into Claude's own
// prompt box, and Kodosi's terminal gives the Enter. Then the box has their draft again.
async function enter($, n, text) {
  const draft = await optional(() => $.prompt.read())
  const filled = draft && await optional(() => $.prompt.fill({ text, cursor: 0 }))
  if (!filled?.isFilled) return false
  const entered = new Promise(resolve => { entering = { n, resolve } })
  const pressed = await optional(() => post($, '/v1/enter', {}))
  if (pressed?.ok) await Promise.race([entered, pause($, ENTER_MS)])
  // A late Enter finds nothing, so the words cannot go in twice.
  if (entering || draft.text) await optional(() => $.prompt.fill(draft))
  const missed = Boolean(entering)
  entering = undefined
  return !missed
}

// Gives Claude the words, and says what became of the message of the chat that they are.
async function submit($, words, send) {
  if (written.push(words) > MOST_WRITTEN) written.shift()
  words.enters = true
  let result
  let error
  try {
    result = await send()
    words.text = result?.text ?? words.text
    return result
  } catch (failure) {
    error = failure
    throw failure
  } finally {
    words.enters = false
    const drop = result?.drop && String(result.drop)
    if ((drop || error) && written.includes(words)) written.splice(written.indexOf(words), 1)
    if (words.n) tell($, 'did', { n: words.n, drop, error: error && reason(error) })
  }
}

async function say($, { n, text }) {
  if (await enter($, n, text)) return
  await optional(() => submit($, { n, text }, () => $.prompt.submit({ text, asUser: true, wait: false })))
}

// What a person wrote, for the row that has it. Claude wraps what it reads while it works into a sentence of its own.
function wordsOf(content) {
  const text = typeof content === 'string' ? content : content?.find(block => block?.type === 'text')?.text ?? ''
  const at = written.findIndex(words => words.enters || text.trim() === words.text.trim() || text.includes('\n' + words.text.trim() + '\n'))
  return at < 0 ? undefined : written.splice(at, 1)[0]
}

function runCommand($, { n, text }) {
  const [, name, args] = /^\s*\/(\S+)\s*([\s\S]*)$/.exec(text)
  const model = name === 'model' ? args.trim().toLowerCase() : ''
  if (model) chosen = model
  let ended = false
  $.command.run({ command: name, args }).then(
    result => {
      const drop = result && result.drop ? String(result.drop) : undefined
      if (!drop && ['reload-plugins', 'plugin', 'skills', 'mcp'].includes(name)) refreshCommands($)
      if (PICKERS.has(name) && !drop) {
        picking = n
        tell($, 'waits', { n, picker: true })
      } else tell($, 'did', { n, drop })
    },
    error => tell($, 'did', { n, error: reason(error) }),
  ).finally(() => {
    ended = true
    if (model && chosen === model) chosen = ''
  })
  pause($, SHOWN_MS).then(elapsed => {
    if (elapsed && !ended && !turn) tell($, 'waits', { n })
  })
}

function run($, command) {
  if (command.do === 'stop') stop($)
  if (command.do === 'settings') settings($)
  if (command.do === 'set') set($, command)
  if (!['prompt', 'command', 'change'].includes(command.do)) return
  if (picking) tell($, 'did', { n: picking })
  picking = 0
  if (command.do === 'prompt') saying = saying.then(() => say($, command))
  else runCommand($, command)
}

function listen($) {
  runCommands(() => socket, (path, body) => post($, path, body), command => run($, command), ms => pause($, ms))
}

async function ask($, id, signal) {
  await delivery.settled()
  const answer = await answerTo(id, () => socket && !signal.aborted, (path, body) => post($, path, body))
  return answer?.decision
}

// PermissionRequest omits tool_use_id. Keep identical checks in arrival
// order within the agent that made them.
function takeCall(e) {
  const input = JSON.stringify(e.tool_input)
  for (const [id, check] of asked) {
    if (check.agent === e.agent_id && check.tool === e.tool_name && check.input === input) {
      asked.delete(id)
      return id
    }
  }
}

export function register(on) {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    const link = e.isInteractive ? (await $.env.get('KODOSI_AGENT_LINK')) || '' : ''
    const id = link ? (await $.env.get('KODOSI_SESSION_ID')) || '' : ''
    if (!id) return started
    sessionId = id
    socket = link
    delivery.write(body => post($, '/v1/events', body))
    await hello($)
    await delivery.settled()
    listen($)
    return started
  })

  on('session.load', async ($, e, next) => {
    const result = await next(e)
    if (socket && result.id && result.id === e.id && Array.isArray(e.messages)) {
      asked.clear()
      await hello($, result.id)
    }
    return result
  })

  on('session.end', async ($, e, next) => {
    catalog += 1
    asked.clear()
    greeting = undefined
    tell($, 'end', { reason: e.reason })
    const ended = await next(e)
    if (socket && (e.reason === 'clear' || e.reason === 'resume')) hello($)
    return ended
  })

  on('session.stop', async ($, e, next) => {
    tell($, 'stop', {})
    return next(e)
  })

  on('session.measure', async ($, e, next) => {
    tell($, 'measure', { context: e.context, limits: e.rateLimits, cost: e.cost })
    return next(e)
  })

  // The box was empty and nobody types, so what the Enter sends that this module waits for is its message.
  on('prompt.submit', ($, e, next) => {
    if (!socket || e.origin.kind !== 'composer' || e.command) return next(e)
    const n = entering?.n
    entering?.resolve()
    entering = undefined
    return submit($, { n, text: e.text }, () => next(e))
  })

  on('session.append', async ($, e, next) => {
    const appended = await next(e)
    if (!appended.message) return appended
    const message = appended.message
    const door = message.name === 'queued_command' ? 'prompt' : e.door
    const people = e.origin?.kind === 'composer' || (e.origin?.kind === 'plugin' && e.origin.asUser)
    if ((door === 'prompt' && people) || door === 'command' || door === 'response' || door === 'tool-result') {
      const words = door === 'prompt' ? wordsOf(message.content) : undefined
      tell($, 'row', {
        door,
        n: words?.n,
        said: words?.text,
        origin: e.origin,
        uuid: appended.uuid,
        agent: e.agentId,
        content: blocks(message.content, door === 'response' && !e.agentId),
      })
    } else if (message.type === 'system' && message.name === 'away_summary' && !e.agentId) {
      tell($, 'recap', { uuid: appended.uuid, content: blocks(message.content) })
    }
    return appended
  })

  on('turn.start', async ($, e, next) => {
    if (!e.agentId) turn = e.turnId
    tell($, 'turn', { agent: e.agentId })
    return next(e)
  })

  on('turn.step', async function* ($, e, next) {
    if (!socket || e.agentId) return yield* next(e)
    const stream = next(e)
    tell($, 'step', { model: e.model, effort: e.effort })
    let item
    try {
      item = await stream.next()
      while (!item.done) {
        const piece = item.value
        if (piece.kind === 'text') tell($, 'text', { block: piece.index, text: piece.text })
        else if (piece.kind === 'tool') tell($, 'tool', { id: piece.id, name: piece.name })
        else if (piece.kind === 'thinking') tell($, 'think', { block: piece.index, text: display(piece.text) })
        const input = yield piece
        item = await stream.next(input)
      }
      return item.value
    } finally {
      const calls = item?.done && item.value?.serverToolUses
      const serverTools = Array.isArray(calls) ? calls.slice(0, 100)
        .filter(call => typeof call?.id === 'string' && call.id.length <= 400 && typeof call.name === 'string')
        .map(call => ({ id: call.id, name: display(call.name, 400), finished: Number.isFinite(call.endedAt) })) : undefined
      tell($, 'stepEnd', { serverTools })
      if (item && !item.done) await stream.return?.()
    }
  })

  on('turn.complete', async ($, e, next) => {
    if (!e.agentId && turn === e.turnId) turn = ''
    for (const [id, check] of asked) {
      if (check.agent === e.agentId) asked.delete(id)
    }
    tell($, 'turnEnd', { agent: e.agentId, ms: e.durationMs, reason: e.reason })
    return next(e)
  })

  on('tool.check', async ($, e, next) => {
    const decided = await next(e)
    if (socket && !next.signal.aborted && decided && decided.decision === 'ask' && e.tool_use_id) {
      if (asked.size >= ASKED) asked.delete(asked.keys().next().value)
      asked.set(e.tool_use_id, { agent: e.agentId, tool: e.tool, input: JSON.stringify(e.input) })
    }
    return decided
  })

  on('classic.PermissionRequest', async ($, e, next) => {
    if (!socket || next.signal.aborted) return next(e)
    asks += 1
    const id = loaded + '-' + asks
    tell($, 'ask', {
      ask: id,
      call: takeCall(e),
      tool: e.tool_name,
      input: toolInput(e.tool_name, e.tool_input),
      suggestions: e.permission_suggestions,
      mode: e.permission_mode,
      agent: e.agent_id,
    })
    const signal = next.signal
    let cancel
    const cancelled = new Promise(resolve => {
      cancel = () => resolve()
    })
    signal.addEventListener('abort', cancel, { once: true })
    try {
      const decision = await Promise.race([ask($, id, signal), cancelled])
      if (!signal.aborted && decision) return { decision }
    } finally {
      signal.removeEventListener('abort', cancel)
    }
    tell($, 'releaseAsk', { ask: id })
    return next(e)
  })

  // Telemetry alone reports decisions and mode changes, and its other fields identify the user.
  on('telemetry.log', { to: 'collector' }, async ($, e, next) => {
    if (e.event === 'tool_decision' && e.attributes) {
      asked.delete(e.attributes.tool_use_id)
      tell($, 'decided', {
        id: e.attributes.tool_use_id,
        decision: e.attributes.decision,
        mode: e.attributes.permission_mode,
      })
    } else if (e.event === 'permission_mode_changed' && e.attributes) {
      newMode($, e.attributes.to_mode, e.attributes.from_mode)
    }
    return next(e)
  })

  // Using tool.call or tool.run here disables backgrounding and live output.
  on('classic.PostToolUse', async ($, e, next) => {
    tell($, 'done', {
      id: e.tool_use_id,
      result: e.tool_name === 'WebSearch' || (typeof e.tool_name === 'string' && e.tool_name.startsWith('mcp__')) ? undefined : brief(unpictured(e.tool_response)),
      sources: e.tool_name === 'WebSearch' ? searchSources(e.tool_response) : undefined,
    })
    const record = e.tool_response
    if (stopping && record && record.backgroundedByTurnAbort && typeof record.backgroundTaskId === 'string') {
      moved.push({ call: e.tool_use_id, task: record.backgroundTaskId })
    }
    return next(e)
  })

  on('agent.spawn', async ($, e, next) => {
    const spawned = await next(e)
    tell($, 'agent', { call: e.tool_use_id, id: spawned ? spawned.agentId : undefined, description: e.description })
    return spawned
  })

  on('classic.UserPromptSubmit', async ($, e, next) => {
    newMode($, e.permission_mode)
    return next(e)
  })

  on('classic.Stop', async ($, e, next) => {
    newMode($, e.permission_mode, undefined, {
      background: (e.background_tasks || []).filter(task => task.type === 'shell' && task.status === 'running').length,
    })
    return next(e)
  })

  on('classic.PostModelSwitch', async ($, e, next) => {
    tell($, 'model', { model: e.to_model })
    return next(e)
  })

  on('classic.PreCompact', async ($, e, next) => {
    if (!e.agent_id) tell($, 'compact', { phase: 'start' })
    return next(e)
  })

  on('classic.PostCompact', async ($, e, next) => {
    if (!e.agent_id) tell($, 'compact', { phase: 'end' })
    return next(e)
  })

  on('classic.PreModelSwitch', async ($, e, next) => {
    const decided = await next(e)
    const requested = String(e.requested_model || 'default').toLowerCase()
    if (!chosen || e.source !== 'command' || requested !== chosen) return decided
    return decided && decided.permissionDecision ? decided : { ...decided, permissionDecision: 'allow' }
  })

  on('classic.StopFailure', async ($, e, next) => {
    tell($, 'failure', { error: brief(e.error), details: brief(e.error_details) })
    return next(e)
  })

  on('classic.CwdChanged', async ($, e, next) => {
    tell($, 'cwd', { cwd: e.new_cwd })
    const result = await next(e)
    refreshCommands($)
    return result
  })
}
