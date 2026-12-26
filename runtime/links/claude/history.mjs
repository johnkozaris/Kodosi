// The conversation up to now, from the record that Claude keeps of it. An earlier row says the same events as when it was new.
import { MOST_EVENT_PICTURES, MOST_HISTORY_PICTURES, brief } from '../chat.mjs'
import { blocks, isContext, isPersons, resultOf, wordsIn } from './rows.mjs'

const LISTED = 20
const PART = 4 * 1024 * 1024
const MOST_READ = 64 * PART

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

const tagged = (text, name) => new RegExp(`<${name}>([\\s\\S]*)</${name}>`).exec(text)?.[1]

const isResult = row => row.type === 'user' && row.message?.content?.[0]?.type === 'tool_result'

// What a row of the record is to the chat. Nothing, when Claude wrote it for itself.
function doorOf(row, words) {
  const { origin } = row.attachment ?? row
  if (row.isMeta || row.isCompactSummary) return isContext(words) ? 'context' : undefined
  if (row.type === 'assistant') return 'answer'
  if (isResult(row)) return 'result'
  if (origin?.kind === 'task-notification') return 'report'
  if (/^\s*<command-/.test(words)) return 'command'
  if (words.startsWith('<local-command-')) return 'output'
  if (row.type === 'system') return row.subtype
  if (row.attachment && row.attachment.commandMode !== 'prompt') return undefined
  if (origin) return isPersons(origin) ? 'prompt' : undefined
  if (words.startsWith('[Request interrupted by user')) return 'interruption'
  return words.startsWith('<bash-') ? undefined : 'prompt'
}

// What the chat can use of a row. The whole row can be a hundred times as much.
function shaped(row, room) {
  const written = row.message?.content ?? row.content ?? row.attachment?.prompt
  const words = wordsIn(written)
  const door = doorOf(row, words)
  if (!door) return undefined
  const left = { pictures: Math.min(room.pictures, MOST_EVENT_PICTURES) }
  const before = left.pictures
  const content = blocks(written, door === 'answer', left)
  room.pictures -= before - left.pictures
  const { agentId, isAsync, status, totalToolUseCount, results, backgroundedByTurnAbort } = row.toolUseResult ?? {}
  return {
    uuid: row.uuid, t: Date.parse(row.timestamp), door, words, content,
    // A message that Claude read while it worked, and an older one that does not say who wrote it.
    during: Boolean(row.attachment), unsigned: !(row.attachment ?? row).origin,
    aborted: row.isAbortedMidStream || row.toolCallEnded === 'stopped_during_run' || backgroundedByTurnAbort,
    failed: row.isApiErrorMessage, denied: Boolean(row.toolDenialKind), ms: row.durationMs,
    asked: row.compactMetadata?.trigger === 'manual',
    helper: agentId && { id: agentId, isAsync, status, steps: totalToolUseCount, said: wordsIn(row.toolUseResult.content) },
    result: row.toolUseResult && { results, ...resultOf('', row.toolUseResult).result },
  }
}

// The rows that lead to the last one of `known`, in their order, also from before Claude made its context smaller. What
// a person left behind by going back is not among them. The tools of one answer, and what Claude notes, can stand beside
// the line that the rows make.
async function line($, path, known) {
  const found = []
  const beside = new Map()
  const room = { pictures: MOST_HISTORY_PICTURES }
  let next
  let place = 0
  const take = row => {
    const seen = shaped(row, room)
    if (seen) found.push([row.place, seen])
    for (const other of row.beside) {
      if (!other.message || other.isMeta || isResult(other) || (other.message.id && other.message.id === row.message?.id)) take(other)
    }
  }
  for await (const written of linesFromEnd($, path)) {
    const row = parsed(written)
    if (!row?.uuid || row.isSidechain) continue
    row.place = place++
    row.beside = beside.get(row.uuid) ?? []
    beside.delete(row.uuid)
    if (next ? row.uuid !== next : !known.has(row.uuid)) {
      if (!beside.get(row.parentUuid)?.push(row)) beside.set(row.parentUuid, [row])
      continue
    }
    take(row)
    next = row.parentUuid ?? row.logicalParentUuid
    if (!next) break
  }
  return found.sort(([a], [b]) => b - a).map(([, row]) => row)
}

// What the chat heard of these rows when they were new, together with the row that said it. A turn still `runs`, or it
// ended with its last row.
function told(rows, runs) {
  const groups = []
  const tools = new Map()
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
    prompt({ uuid, words, content, during, unsigned }) {
      // What a person writes while Claude works belongs to the same turn.
      if (!during) ends()
      goes('aborted')
      hears('row', { door: 'prompt', id: uuid, said: words, content: content.filter(block => block.type === 'image'), unsigned })
    },
    command({ words, unsigned }) {
      const said = `${tagged(words, 'command-name')} ${tagged(words, 'command-args') ?? ''}`.trim()
      if (said === '/clear') return
      // One that Claude answers starts a turn, and one that only the program answers does not.
      if (!unsigned) ends()
      hears('row', { door: 'prompt', said })
      if (compacted) hears('compact', { phase: 'end' })
    },
    output({ content }) {
      if (!compacted) hears('row', { door: 'command', content })
      compacted = false
    },
    context: ({ content }) => hears('row', { door: 'context', content }),
    answer({ content, aborted, failed }) {
      for (const { type, id, name, input } of content) if (type === 'tool_use') tools.set(id, { name, task: input?.description })
      const said = !aborted && content.some(block => block.type === 'text')
      goes(failed ? 'error' : said ? 'answer' : 'aborted')
      hears('row', { door: 'response', content })
    },
    result({ content, aborted, denied, helper, result }) {
      const [{ tool_use_id: id, is_error: failed }] = content
      const { name, task } = tools.get(id) ?? {}
      if (aborted) {
        goes('aborted')
        hears('halted', { id, ok: true })
        return
      }
      goes(denied ? 'answer' : 'aborted')
      if (helper && name === 'Agent') {
        hears('agent', { call: id, id: helper.id, description: task })
        if (helper.isAsync) helpers.set(helper.id, events)
        else reports(helper.id, helper.status, helper.steps, helper.said)
      }
      if (denied) hears('decided', { id, decision: 'reject' })
      else if (!failed) hears('done', { id, ...resultOf(name, result) })
      hears('row', { door: 'tool-result', content })
    },
    report({ words }) {
      const agent = tagged(words, 'task-id')
      if (helpers.has(agent)) reports(agent, tagged(words, 'status'), Number(tagged(words, 'tool_uses')), tagged(words, 'result'))
    },
    interruption({ words }) {
      if (turn && !words.includes('for tool use')) Object.assign(turn, { last: t, how: 'aborted' })
    },
    turn_duration({ ms }) {
      turn = undefined
      hears('turnEnd', { ms, reason: 'answer' })
    },
    // When a person asked for it, their command comes after it.
    compact_boundary({ asked }) {
      compacted = asked
      if (!asked) hears('compact', { phase: 'end' })
    },
    away_summary: ({ content }) => hears('recap', { content }),
  }

  for (const row of rows) {
    events = []
    t = row.t
    doors[row.door]?.(row)
    if (events.length) groups.push({ uuid: row.uuid, events })
  }
  if (!runs) {
    ends()
    for (const [agent, events] of helpers) events?.push({ k: 'turnEnd', agent, reason: 'aborted' })
  }
  return groups
}

// The conversation up to now, from the record that Claude keeps of it.
export async function earlier($) {
  const [{ transcriptPath, state }, listed] = await Promise.all([$.session.info(), $.session.messages({ last: LISTED })])
  if (!listed.length) return []
  return told(await line($, transcriptPath, new Set(listed.map(row => row.uuid))), state?.status === 'busy')
}
