// What the chat takes from the rows of a conversation of Claude. An earlier row, which Claude has on record, says the
// same events as when it was new.
import {
  brief, display, mcpInput,
  MOST_EVENT_PICTURES, MOST_HISTORY_PICTURES, MOST_PICTURE,
} from './chat.mjs'

const MOST_ROWS = 4000
const LISTED = 20
const PART = 4 * 1024 * 1024
const MOST_READ = 32 * PART
const TITLE = 160

export function toolInput(name, input) {
  if (typeof name !== 'string' || !name.startsWith('mcp__')) return brief(input)
  return mcpInput(input)
}

function source(hit) {
  if (!hit || typeof hit.url !== 'string' || hit.url.length > 2048) return []
  return [{ title: display(hit.title, TITLE), url: hit.url }]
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

export function blocks(content, visible = false, left = { pictures: MOST_EVENT_PICTURES }, words = display) {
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

// What a tool says of its result beside its words: the answers of a person, a command that goes on, the pages that it
// found and what a cell was before.
export function resultOf(name, result) {
  if (name === 'WebSearch') return { sources: searchSources(result) }
  if (typeof name === 'string' && name.startsWith('mcp__')) return {}
  const { backgroundTaskId, answers, old_source, new_source } = result ?? {}
  return { result: brief({ backgroundTaskId, answers, old_source, new_source }) }
}

// Claude says only in words which effort a command has set.
export function effortIn(content) {
  return /^<local-command-stdout>Set effort level to (\w+)/.exec(wordsIn(content))?.[1]
}

function joined(first, second) {
  const both = new Uint8Array(first.length + second.length)
  both.set(first)
  both.set(second, first.length)
  return both
}

// The lines of a file, the last one first.
async function* linesFromEnd($, path) {
  const { size } = await $.fs.stat(path)
  let rest = new Uint8Array()
  for (let start = size; start > 0 && size - start < MOST_READ;) {
    const end = start
    start = Math.max(0, end - PART)
    const { base64 } = await $.fs.read(path, { as: 'bytes', offset: start, length: end - start })
    const bytes = joined(Uint8Array.fromBase64(base64), rest)
    // A part begins within a line, unless it is the first one.
    const cut = start ? bytes.indexOf(10) : 0
    rest = cut < 0 ? bytes : bytes.subarray(0, cut)
    if (cut >= 0) yield* new TextDecoder().decode(bytes.subarray(cut)).split('\n').reverse()
  }
}

function parsed(line) {
  try {
    return JSON.parse(line)
  } catch {
    return undefined
  }
}

const isResult = row => row.type === 'user' && row.message?.content?.[0]?.type === 'tool_result'

// The rows that lead to the last one of `known`, in their order, also from before Claude made its context smaller. What
// a person left behind by going back is not among them. The tools of one answer, and what Claude notes, can stand beside
// the line that the rows make.
export async function line($, path, known) {
  const found = []
  const beside = new Map()
  let next
  let place = 0
  const take = row => {
    found.push(row)
    for (const other of beside.get(row.uuid) ?? []) {
      if (!other.message || isResult(other) || (other.message.id && other.message.id === row.message?.id)) take(other)
    }
  }
  for await (const written of linesFromEnd($, path)) {
    const row = parsed(written)
    if (!row?.uuid || row.isSidechain) continue
    row.place = place++
    if (next ? row.uuid !== next : !known.has(row.uuid)) {
      beside.set(row.parentUuid, [...beside.get(row.parentUuid) ?? [], row])
      continue
    }
    take(row)
    next = row.parentUuid ?? row.logicalParentUuid
    if (!next || found.length >= MOST_ROWS) break
  }
  return found.sort((a, b) => b.place - a.place)
}

function wordsIn(content) {
  if (typeof content === 'string') return content
  return (Array.isArray(content) ? content : []).filter(block => block?.type === 'text').map(block => block.text).join('\n')
}

const tagged = (text, name) => new RegExp(`<${name}>([\\s\\S]*)</${name}>`).exec(text)?.[1]

// What a row of the record is to the chat. Nothing, when Claude wrote it for itself.
function doorOf(row, words) {
  const origin = (row.attachment ?? row).origin?.kind
  if (row.isMeta || row.isCompactSummary) return undefined
  if (row.type === 'assistant') return 'answer'
  if (isResult(row)) return 'result'
  if (origin === 'task-notification') return 'report'
  if (/^\s*<command-/.test(words)) return 'command'
  if (words.startsWith('<local-command-')) return 'output'
  if (row.type === 'system') return row.subtype
  if (row.attachment && row.attachment.commandMode !== 'prompt') return undefined
  if (origin) return origin === 'human' ? 'prompt' : undefined
  if (words.startsWith('[Request interrupted by user')) return 'interruption'
  return words.startsWith('<bash-') ? undefined : 'prompt'
}

// What the chat heard of these rows when they were new, together with the row that said it. A turn still `runs`, or it
// ended with its last row.
export function told(rows, runs) {
  const groups = []
  const calls = new Map()
  // The helpers that began, each with the events of its beginning until it reports.
  const helpers = new Map()
  let turn
  let compacted = false
  let events
  let t

  const hears = (k, fields) => events.push({ k, t, ...fields })
  const goes = how => { turn = { began: turn?.began ?? t, last: t, how, events } }
  const ends = () => {
    turn?.events.push({ k: 'turnEnd', t: turn.last, ms: turn.last - turn.began, reason: turn.how })
    turn = undefined
  }
  const reports = (agent, status, steps, said) => {
    helpers.set(agent, undefined)
    hears('turnEnd', { agent, reason: { completed: 'answer', failed: 'error' }[status] ?? 'aborted', steps, said: brief(said) })
  }

  const doors = {
    prompt(row, words) {
      // What a person writes while Claude works belongs to the same turn.
      if (!row.attachment) {
        ends()
        goes('aborted')
      }
      const pictures = blocks(row.message?.content ?? row.attachment?.prompt).filter(block => block.type === 'image')
      hears('row', { door: 'prompt', said: words, content: pictures, unsigned: !(row.attachment ?? row).origin })
    },
    command(row, words) {
      const said = `${tagged(words, 'command-name')} ${tagged(words, 'command-args') ?? ''}`.trim()
      if (said === '/clear') return
      // One that Claude answers starts a turn, and one that only the program answers does not.
      if (row.origin) ends()
      hears('row', { door: 'prompt', said })
      if (compacted) hears('compact', { phase: 'end' })
    },
    output(row, words) {
      if (!compacted) hears('row', { door: 'command', content: blocks(words) })
      compacted = false
    },
    answer(row) {
      const { content } = row.message
      for (const { type, id, name, input } of content) if (type === 'tool_use') calls.set(id, { name, input })
      const said = !row.isAbortedMidStream && content.some(block => block.type === 'text')
      goes(row.isApiErrorMessage ? 'error' : said ? 'answer' : 'aborted')
      hears('row', { door: 'response', content: blocks(content, true) })
    },
    result(row) {
      const { content } = row.message
      const { tool_use_id: id, is_error: failed } = content[0]
      const { name, input } = calls.get(id) ?? {}
      const result = row.toolUseResult
      if (row.toolCallEnded === 'stopped_during_run' || result?.backgroundedByTurnAbort) {
        goes('aborted')
        hears('halted', { id, ok: true })
        return
      }
      goes(row.toolDenialKind ? 'answer' : 'aborted')
      if (name === 'Agent' && result?.agentId) {
        hears('agent', { call: id, id: result.agentId, description: input.description })
        if (result.isAsync) helpers.set(result.agentId, events)
        else reports(result.agentId, result.status, result.totalToolUseCount, wordsIn(result.content))
      }
      if (row.toolDenialKind) hears('decided', { id, decision: 'reject' })
      else if (!failed) hears('done', { id, ...resultOf(name, result) })
      hears('row', { door: 'tool-result', content: blocks(content) })
    },
    report(row, words) {
      const agent = tagged(words, 'task-id')
      if (helpers.has(agent)) reports(agent, tagged(words, 'status'), Number(tagged(words, 'tool_uses')), tagged(words, 'result'))
    },
    interruption(row, words) {
      if (turn && !words.includes('for tool use')) Object.assign(turn, { last: t, how: 'aborted' })
    },
    turn_duration(row) {
      turn = undefined
      hears('turnEnd', { ms: row.durationMs, reason: 'answer' })
    },
    // When a person asked for it, their command comes after it.
    compact_boundary(row) {
      compacted = row.compactMetadata?.trigger === 'manual'
      if (!compacted) hears('compact', { phase: 'end' })
    },
    away_summary: row => hears('recap', { content: blocks(row.content) }),
  }

  for (const row of rows) {
    const words = wordsIn(row.message?.content ?? row.content ?? row.attachment?.prompt)
    events = []
    t = Date.parse(row.timestamp)
    doors[doorOf(row, words)]?.(row, words)
    if (events.length) groups.push({ uuid: row.uuid, events })
  }
  if (!runs) {
    ends()
    for (const [agent, events] of helpers) events?.push({ k: 'turnEnd', agent, reason: 'aborted' })
  }

  // The newest pictures come first where there is no room for all of them.
  let room = MOST_HISTORY_PICTURES
  for (const image of [...images(groups)].reverse()) {
    if (image.picture.length > room) delete image.picture
    else room -= image.picture.length
  }
  return groups
}

function* images(groups) {
  for (const { content } of groups.flatMap(group => group.events)) {
    for (const block of (content ?? []).flatMap(block => [block, ...block.content ?? []])) {
      if (block.picture) yield block
    }
  }
}

// The conversation up to now, from the record that Claude keeps of it.
export async function earlier($) {
  const [{ transcriptPath, state }, listed] = await Promise.all([$.session.info(), $.session.messages({ last: LISTED })])
  if (!listed.length) return []
  return told(await line($, transcriptPath, new Set(listed.map(row => row.uuid))), state?.status === 'busy')
}
