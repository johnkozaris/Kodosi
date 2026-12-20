import { createHash } from 'node:crypto'
import { constants } from 'node:fs'
import { open, realpath } from 'node:fs/promises'
import path from 'node:path'

export const MOST_PICTURE = 4 * 1024 * 1024
export const MOST_HISTORY_PICTURES = 32 * 1024 * 1024
export const KEPT_PICTURE = /(^|[\\/])picture-[0-9a-f]{16}\.(png|jpg|gif|webp)$/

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

// Copilot projects a file attachment to a path in the SDK. After closing
// the old terminal, recover only pictures of messages still in this session.
export async function restorePictures({ sessionId, workspacePath }, terminal, events) {
  const wanted = new Map()
  for (const { id, type, data } of events) {
    if (type !== 'user.message' || !id) continue
    const files = data.attachments?.filter(a => a.type === 'file' && !a.picture &&
      KEPT_PICTURE.test(a.path) && path.basename(path.dirname(a.path)) !== terminal)
    if (files?.length) wanted.set(id, files)
  }
  if (!wanted.size || !workspacePath || path.basename(workspacePath) !== sessionId) return
  const journal = path.join(workspacePath, 'events.jsonl')
  if (await realpath(journal) !== journal) return
  const file = await open(journal, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK)
  try {
    const stat = await file.stat()
    if (!stat.isFile() || !stat.size) return
    const start = Math.max(0, stat.size - MOST_HISTORY_PICTURES)
    const assets = new Map()
    let partial = start > 0
    for await (const line of file.readLines({ start, end: stat.size - 1 })) {
      if (partial) { partial = false; continue }
      if (!line.includes('session.binary_asset') && !line.includes('user.message')) continue
      let record
      try { record = JSON.parse(line) } catch { continue }
      const data = record?.data
      if (record?.type === 'session.binary_asset' && typeof data?.assetId === 'string' &&
          typeof data.data === 'string' && data.data.length <= MOST_PICTURE) {
        assets.set(data.assetId, data.data)
      }
      const slots = wanted.get(record?.id)
      if (!slots || record.type !== 'user.message' || !Array.isArray(data?.attachments)) continue
      for (const slot of slots) {
        const saved = data.attachments.find(a => a?.path === slot.path && a.type === 'file')
        const bytes = assets.get(saved?.assetId)
        if (!bytes) continue
        const digest = createHash('sha256').update(bytes, 'base64').digest('hex').slice(0, 16)
        if (path.basename(slot.path).startsWith('picture-' + digest + '.')) slot.picture = bytes
      }
      wanted.delete(record.id)
      if (!wanted.size) break
    }
  } finally {
    await file.close()
  }
}
