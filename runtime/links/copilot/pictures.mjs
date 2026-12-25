// The pictures of a message or a step: how much room they have, and those whose bytes come after them.
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

import { MOST_EVENT_PICTURES, MOST_PICTURE } from '../chat.mjs'
import { tell } from './link.mjs'

const MOST_ASSETS = 2048
const MOST_ASSET_BYTES = 32 * 1024 * 1024
const MOST_WAITING = 400
export const READABLE_PICTURE = /\.(png|jpe?g|gif|webp)$/i
// The name of a picture that Kodosi keeps for a chat.
const KEPT_PICTURE = /(^|[\\/])picture-[0-9a-f]{16}\.(png|jpg|gif|webp)$/

// Copilot sends the bytes of a picture once, before or after the step that shows it.
export const assets = new Map()
let kept = 0
const waiting = []

export function bytesOf({ data, assetId }, from) {
  const picture = data || from.get(assetId)
  return picture?.length <= MOST_PICTURE ? picture : undefined
}

// The pictures that the model got from a step, or else those that it made for the person alone.
export function picturesOf(result, from) {
  const images = list => (list ?? []).filter(({ type }) => type === 'image')
  const contents = images(result?.contents)
  const forModel = images(result?.binaryResultsForLlm)
  const shown = forModel.length === 0
  const inBoth = !shown && contents.length === forModel.length
  return (shown ? contents : forModel).slice(0, 8).map((image, index) => {
    const refs = []
    for (const source of inBoth ? [image, contents[index]] : [image]) {
      const picture = bytesOf(source, from)
      if (picture) return { picture, shown }
      const { assetId, byteLength } = source
      const size = Math.ceil(byteLength / 3) * 4
      if (assetId && size <= MOST_PICTURE) refs.push({ assetId, size })
    }
    return refs.length ? { refs, shown } : { shown }
  })
}

function pictureFile(path, left) {
  if (!READABLE_PICTURE.test(path)) return undefined
  try {
    const stat = fs.statSync(path)
    if (!stat.isFile() || Math.ceil(stat.size / 3) * 4 > Math.min(left, MOST_PICTURE)) return undefined
    return fs.readFileSync(path).toString('base64')
  } catch {
    return undefined
  }
}

// A kept picture that Kodosi wrote for another session is in the journal of Copilot, and its name says what it holds.
function fromJournal({ path: file }, left, journal) {
  const asset = journal?.get(file)
  if (!asset || asset.data.length > left) return undefined
  asset.digest ??= createHash('sha256').update(asset.data, 'base64').digest('hex').slice(0, 16)
  return path.basename(file).startsWith('picture-' + asset.digest + '.') ? asset.data : undefined
}

// Whether a file is a kept picture of another session that nobody has read yet.
export function isElsewhere(file, terminal) {
  return file.type === 'file' && !file.picture && KEPT_PICTURE.test(file.path) &&
    path.basename(path.dirname(file.path)) !== terminal
}

// Leaves the pictures that fit into the room of one event, and says how much of `available` is left after them.
export function fit(items, available = MOST_EVENT_PICTURES, journal) {
  const budget = Math.min(available, MOST_EVENT_PICTURES)
  let left = budget
  for (const item of items) {
    // A file is read only now, when the room that the messages after it left is known.
    if (item.type === 'file' && left && !item.picture) {
      item.picture = KEPT_PICTURE.test(item.path) ? fromJournal(item, left, journal) : pictureFile(item.path, left)
    }
    if (item.refs) {
      // Only one of them can fill the place, so the largest that still fits holds the room.
      item.refs = item.refs.filter(ref => ref.size <= left)
      if (item.refs.length) left -= Math.max(...item.refs.map(ref => ref.size))
      else delete item.refs
    } else if (item.picture?.length > left) delete item.picture
    else left -= item.picture?.length ?? 0
  }
  return available - budget + left
}

// Gives the pictures of a step the bytes that are here already, and lets the others wait for theirs.
export function fill({ agent, data: { pictures, toolCallId } }, from = assets, before) {
  if (!pictures) return
  for (const [index, item] of pictures.entries()) {
    if (!item.refs) continue
    const here = item.refs.map(({ assetId, size }) => ({ size, bytes: assets.get(assetId) ?? from.get(assetId) }))
    item.picture = here.find(({ size, bytes }) => bytes?.length <= size)?.bytes ?? before?.[index]?.picture
    if (item.picture) delete item.refs
  }
  if (before) fit(pictures)
  for (const [index, item] of pictures.entries()) {
    if (item.refs && !agent) {
      if (waiting.length >= MOST_WAITING) waiting.shift()
      waiting.push({ refs: item.refs, call: toolCallId, index })
    }
    delete item.refs
  }
}

// Keeps the bytes of a picture, and sends them after the steps that wait for them.
export function remember({ assetId, data: picture }) {
  if (picture.length > MOST_PICTURE) return
  kept += picture.length - (assets.get(assetId)?.length ?? 0)
  assets.set(assetId, picture)
  for (const [id, { length }] of assets) {
    if (kept <= MOST_ASSET_BYTES && assets.size <= MOST_ASSETS) break
    assets.delete(id)
    kept -= length
  }
  const slots = waiting.filter(({ refs }) => refs.some(ref => ref.assetId === assetId && picture.length <= ref.size))
  if (!slots.length) return
  for (const slot of slots) waiting.splice(waiting.indexOf(slot), 1)
  tell('picture', { picture, slots: slots.map(({ call, index }) => ({ call, index })) })
}

export function forget() {
  assets.clear()
  waiting.length = 0
  kept = 0
}
