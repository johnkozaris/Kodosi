import { createHash } from 'node:crypto'
import fs, { constants } from 'node:fs'
import { open, realpath } from 'node:fs/promises'
import path from 'node:path'

import { MOST_EVENT_PICTURES, MOST_HISTORY_PICTURES, MOST_PICTURE } from './chat.mjs'

export const READABLE_PICTURE = /\.(png|jpe?g|gif|webp)$/i
const KEPT_PICTURE = /(^|[\\/])picture-[0-9a-f]{16}\.(png|jpg|gif|webp)$/

export function copilotHistory(events, limit) {
  if (events.length <= limit) return events
  // Keep the event tail intact for calls in flight. Earlier dialogue has
  // its own allowance so a long run of tools cannot erase the prompts.
  const start = events.length - limit
  const earlier = []
  let messages = 0
  const discarded = new Set()
  for (let i = events.length - 1; i >= 0 && messages < limit; i--) {
    const event = events[i]
    if (event.agentId) continue
    if (event.type === 'assistant.service_tier_wait') {
      const ids = event.data?.discardedMessageIds
      if (Array.isArray(ids)) {
        for (const id of ids) {
          if (discarded.size >= limit) break
          discarded.add(id)
        }
      }
    }
    if (event.type === 'user.message' || event.type === 'session.error' || event.type === 'abort'
        || event.type === 'assistant.idle' || event.type === 'session.idle'
        || (event.type === 'assistant.message' && discarded.size < limit && typeof event.data?.content === 'string'
            && event.data.content.trim() && !discarded.has(event.data.messageId))) {
      messages++
      if (i < start) earlier.push(event)
    }
  }
  return earlier.reverse().concat(events.slice(start))
}

function pictureFile(path, left) {
  if (typeof path !== 'string' || !READABLE_PICTURE.test(path)) return undefined
  try {
    const stat = fs.statSync(path)
    if (!stat.isFile() || Math.ceil(stat.size / 3) * 4 > Math.min(left, MOST_PICTURE)) return undefined
    return fs.readFileSync(path).toString('base64')
  } catch (error) {
    return undefined
  }
}

export function within(items, available = MOST_EVENT_PICTURES, journal) {
  const budget = Math.min(available, MOST_EVENT_PICTURES)
  let left = budget
  for (const item of items) {
    // Defer file reads until we know how much room later messages left.
    if (item.type === 'file' && left && !item.picture) {
      if (!KEPT_PICTURE.test(item.path)) item.picture = pictureFile(item.path, left)
      else {
        const asset = journal?.get(item.path)
        if (asset && asset.data.length <= left) {
          asset.digest ??= createHash('sha256').update(asset.data, 'base64').digest('hex').slice(0, 16)
          if (path.basename(item.path).startsWith('picture-' + asset.digest + '.')) item.picture = asset.data
        }
      }
    }
    if (item.refs) {
      // Only one version can fill the slot. Reserve the largest that still fits.
      item.refs = item.refs.filter(ref => ref.size <= left)
      if (item.refs.length) left -= Math.max(...item.refs.map(ref => ref.size))
      else delete item.refs
    } else if (item.picture?.length > left) delete item.picture
    else left -= item.picture?.length ?? 0
  }
  return available - budget + left
}

function missing(file, terminal) {
  return file.type === 'file' && !file.picture && KEPT_PICTURE.test(file.path) &&
    path.basename(path.dirname(file.path)) !== terminal
}

// A full allowance of newer pictures makes reading the journal unnecessary.
// The final pass runs synchronously, after all live arrivals are known.
export async function pictureJournal(session, terminal, events, arriving) {
  const live = new Set(arriving.map(event => event.id).filter(Boolean))
  let left = MOST_HISTORY_PICTURES
  for (let at = events.length - 1; at >= 0; at--) {
    const { id, data: { attachments, pictures } } = events[at]
    if ((left || live.has(id)) && attachments?.some(slot => missing(slot, terminal))) {
      return readJournal(session, terminal, events.slice(0, at + 1)).catch(() => null)
    }
    if (live.has(id) || !left) continue
    let used = 0
    for (const item of attachments ?? pictures ?? []) {
      const size = item.picture?.length ?? 0
      if (used + size <= Math.min(left, MOST_EVENT_PICTURES)) used += size
    }
    left -= used
  }
  return null
}

export function restoredHistory(events, arriving, journal) {
  const live = new Map(arriving.filter(event => event.id).map(event => [event.id, event]))
  let left = MOST_HISTORY_PICTURES
  for (let at = events.length - 1; at >= 0; at--) {
    const { id, data: { attachments, pictures } } = events[at]
    const incoming = live.get(id)
    const assets = journal?.get(id)
    if (incoming) {
      // The live event wins but can lack the bytes of a restored attachment.
      if (attachments && incoming.data.attachments) {
        for (const file of incoming.data.attachments) {
          if (file.type === 'file') file.picture ??= attachments.find(slot => slot.path === file.path)?.picture
        }
        within(incoming.data.attachments, MOST_EVENT_PICTURES, assets)
      }
    } else if (attachments || pictures) {
      left = within(attachments ?? pictures, left, assets)
    }
  }
  return events.filter(event => !live.has(event.id))
}

// Match only the SDK attachment, event and session that requested this file.
// Normalise the parent (e.g. /tmp on macOS), never a symlink at the session or journal.
async function readJournal({ sessionId, workspacePath }, terminal, events) {
  if (!workspacePath || !sessionId || path.basename(workspacePath) !== sessionId) return null
  const parent = await realpath(path.dirname(workspacePath))
  const journal = path.join(parent, sessionId, 'events.jsonl')
  if (await realpath(journal) !== journal) return null
  const matches = new Map()
  const wanted = new Map()
  for (const { id, type, data } of events) {
    if (type !== 'user.message' || !id) continue
    const files = data.attachments?.filter(slot => missing(slot, terminal))
    if (files?.length) wanted.set(id, files)
  }
  const file = await open(journal, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK)
  try {
    const stat = await file.stat()
    if (!stat.isFile() || !stat.size) return null
    const start = Math.max(0, stat.size - MOST_HISTORY_PICTURES)
    const assets = new Map()
    const awaiting = new Set()
    let partial = start > 0
    for await (const line of file.readLines({ start, end: stat.size - 1 })) {
      if (partial) { partial = false; continue }
      if (!line.includes('session.binary_asset') && !line.includes('user.message')) continue
      let record
      try { record = JSON.parse(line) } catch { continue }
      const data = record?.data
      if (record?.type === 'session.binary_asset' && typeof data?.assetId === 'string' &&
          typeof data.data === 'string' && data.data.length <= MOST_PICTURE) {
        assets.set(data.assetId, { data: data.data })
        awaiting.delete(data.assetId)
      }
      const slots = wanted.get(record?.id)
      if (slots && record.type === 'user.message' && Array.isArray(data?.attachments)) {
        const files = new Map()
        for (const slot of slots) {
          const saved = data.attachments.find(a => a?.path === slot.path && a.type === 'file')
          if (typeof saved?.assetId !== 'string') continue
          files.set(slot.path, saved.assetId)
          if (!assets.has(saved.assetId)) awaiting.add(saved.assetId)
        }
        matches.set(record.id, files)
        wanted.delete(record.id)
      }
      if (!wanted.size && !awaiting.size) break
    }
    // A user message and its asset can appear in either order in the journal.
    for (const files of matches.values()) {
      for (const [path, id] of files) files.set(path, assets.get(id))
    }
    return matches
  } finally {
    await file.close()
  }
}
