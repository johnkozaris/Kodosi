// What the chat takes from a row of a conversation of Claude.
import { MOST_EVENT_PICTURES, MOST_PICTURE, brief, display, mcpInput } from '../chat.mjs'
import { tell } from './link.mjs'
import { wordsOf } from './messages.mjs'

const TITLE = 160
const CONTEXT = '## Context Usage'

function toolInput(name, input) {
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

const SET_EFFORT = /^<local-command-stdout>(?:(?:Set effort level to|Effort level set to) (\w+)|Set model to .* `(\w+)` effort\b)/

// Claude says only in words which effort a command has set. The list of `/model` can set one too.
export function effortIn(content) {
  const [, effort, withModel] = SET_EFFORT.exec(wordsIn(content)) ?? []
  return effort ?? withModel
}

// Whether it is what `/context` shows, as Claude writes it once more for itself: with tables in place of signs.
export function isContext(content) {
  return wordsIn(content).startsWith(CONTEXT)
}

export function wordsIn(content) {
  if (typeof content === 'string') return content
  return (Array.isArray(content) ? content : []).filter(block => block?.type === 'text').map(block => block.text).join('\n')
}

// Whether a person wrote it, in Claude's own box or through Kodosi, which gives the words for them while a view covers
// that box. Claude calls the box `composer` in an event and `human` on its record.
export function isPersons(origin) {
  return origin?.kind === 'composer' || origin?.kind === 'human' || origin?.asUser === true
}

export function hearRows(on) {
  on('session.append', async ($, e, next) => {
    const appended = await next(e)
    if (appended.message) added(e, appended)
    return appended
  })
}

function added({ door: came, origin, agentId: agent }, { uuid, message }) {
  const { type, name, content } = message
  // What a command says that ends without its work, like a compaction of too few messages, comes by another door.
  const door = name === 'queued_command' ? 'prompt' : name === 'local_command' ? 'command' : came
  if (door === 'prompt') {
    if (!isPersons(origin)) return
    const words = wordsOf(content)
    tell('row', { door, n: words?.n, said: words?.text, uuid, agent, content: blocks(content) })
  } else if (door === 'command' || door === 'response' || door === 'tool-result') {
    tell('row', { door, uuid, agent, content: blocks(content, door === 'response' && !agent) })
    const effort = door === 'command' && effortIn(content)
    if (effort) tell('effort', { effort })
  } else if (type === 'system' && name === 'away_summary' && !agent) {
    tell('recap', { uuid, content: blocks(content) })
  } else if (door === 'note' && isContext(content)) {
    tell('row', { door: 'context', uuid, agent, content: blocks(content) })
  } else if (door === 'notice' || door === 'compaction') {
    // The chat heard of it already, and has to know the row when it comes with the record.
    tell('row', { door, uuid })
  }
}
