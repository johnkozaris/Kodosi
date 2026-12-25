import assert from 'node:assert/strict'
import { AsyncLocalStorage } from 'node:async_hooks'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'
import { MOST_BATCH, batches, brief, commandList, display, eventQueue } from './chat.mjs'
import { earlier } from './claude-rows.mjs'
import { copilotHistory, pictureJournal, restoredHistory } from './copilot-history.mjs'

test('duplicate provider commands cannot displace a later plugin command or change its first definition', () => {
  const first = { name: 'plan', description: 'Plan' }
  const plugin = { name: 'docs:review' }
  const repeated = Array.from({ length: 300 }, () => ({ name: 'plan' }))
  assert.deepEqual(commandList([first, ...repeated, plugin]), [first, plugin])
})

test('a long reply keeps its middle and a tool preview cannot split an emoji at either cut', () => {
  const text = 'a'.repeat(3999) + '🙂' + 'a middle passage'.repeat(100) + '🌱' + 'z'.repeat(3599)
  assert.equal(display(text), text)
  assert.equal(brief(text), 'a'.repeat(3999) + '\n…\n' + 'z'.repeat(3599))
  assert.equal(display('ab🙂cd', 3), 'ab')
})

test('batching keeps events in order around large rows and marks the end of empty history', () => {
  const events = Array.from({ length: 5000 }, (_, block) => ({ k: 'text', block, text: 'a' }))
  events.push({ k: 'history', text: 'b'.repeat(MOST_BATCH) }, { k: 'turnEnd' })
  const delivered = []
  for (const { items: batch, more } of batches(events)) {
    assert.equal(more, batch.at(-1).k !== 'turnEnd')
    assert.ok(batch.length > 0 && batch.length <= 4096)
    if (batch.some(event => event.k === 'history')) assert.equal(batch.length, 1)
    delivered.push(...batch)
  }
  assert.deepEqual(delivered, events)
  assert.deepEqual([...batches([])], [{ items: [], more: false }])
})

test('a stop that ends the requests of its turn does not close the link', async () => {
  const turns = new AsyncLocalStorage()
  const turn = { ended: false }
  const delivered = []
  const delivery = eventQueue(() => assert.fail('the link closed'))
  delivery.write(async ({ events }) => {
    if (turns.getStore()?.ended) throw new Error('turn-abort')
    delivered.push(...events)
    return { ok: true }
  })
  turns.run(turn, () => delivery.push({ k: 'text' }))
  turn.ended = true
  turns.run(turn, () => delivery.push({ k: 'stepEnd' }))
  delivery.push({ k: 'turnEnd' })
  await delivery.settled()
  assert.deepEqual(delivered.map(event => event.k), ['text', 'stepEnd', 'turnEnd'])
})

test('a tool-heavy Copilot replay keeps public messages in order and an intact recent tail', () => {
  const user = { type: 'user.message', data: { content: 'Review' } }
  const reply = { type: 'assistant.message', data: { content: 'Checking.' } }
  const work = Array.from({ length: 2000 }, (_, id) => ({ type: 'tool.execution_start', id }))
  const events = [user, ...work.slice(0, 100), reply, ...work.slice(100)]
  assert.deepEqual(copilotHistory(events, 1000), [user, reply, ...work.slice(-1000)])
  const turns = Array.from({ length: 200 }, (_, id) => [{ ...user, id }, { ...reply, id }, { type: 'session.idle' }]).flat()
  const restored = copilotHistory(turns.concat(work), 1000)
  assert.deepEqual(restored, [...turns, ...work.slice(-1000)])
  const questions = Array.from({ length: 1200 }, (_, id) => ({ ...user, id }))
  assert.deepEqual(copilotHistory(questions, 1000), questions.slice(-1000))
})

test('replaying earlier conversation does not surface discarded replies or helper messages', () => {
  const user = { type: 'user.message', data: { content: 'Review' } }
  const reply = { type: 'assistant.message', data: { content: 'Hidden', messageId: 'a' } }
  const discarded = { type: 'assistant.service_tier_wait', data: { discardedMessageIds: ['a'] } }
  const helper = { ...reply, agentId: 'helper', data: { content: 'Other' } }
  const recent = Array.from({ length: 12 }, (_, id) => ({ type: 'tool.execution_start', id }))
  assert.deepEqual(copilotHistory([user, reply, discarded, helper, ...recent], 10), [user, ...recent.slice(-10)])
  const withdrawn = { ...discarded, data: { discardedMessageIds: Array.from({ length: 10 }, (_, n) => String(n)) } }
  assert.deepEqual(copilotHistory([user, withdrawn, ...recent], 10), [user, ...recent.slice(-10)])
})

test('Copilot reopens only a matching picture from the current conversation', async t => {
  const root = await mkdtemp(path.join(tmpdir(), 'copilot-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  const folder = path.join(root, 'real', 'chosen')
  await mkdir(folder, { recursive: true })
  const restore = async (session, rows) =>
    restoredHistory(rows, [], await pictureJournal(session, 'new', rows, []))
  const session = { workspacePath: folder, sessionId: path.basename(folder) }
  const bytes = await readFile(new URL('../src/terminal/fixtures/screenshot.png', import.meta.url))
  const digest = createHash('sha256').update(bytes).digest('hex')
  const picture = 'picture-' + digest.slice(0, 16) + '.png'
  const asset = { type: 'session.binary_asset', data: { assetId: digest, data: bytes.toString('base64') } }
  const message = (id, name, assetId) => ({
    id, type: 'user.message', data: { attachments: [{ type: 'file', path: path.join('old', name), assetId }] }
  })
  const other = 'picture-0000000000000000.png'
  const journal = [asset, message('one', picture, digest), message('two', other, digest)]
  await writeFile(path.join(folder, 'events.jsonl'), journal.map(e => JSON.stringify(e)).join('\n'))
  const rows = [message('one', picture), message('two', other), message('unrelated', picture)]
  const shown = () => rows.map(e => e.data.attachments[0].picture)
  await restore({ ...session, sessionId: 'other' }, rows)
  assert.deepEqual(shown(), [undefined, undefined, undefined])
  await restore(session, rows)
  assert.deepEqual(shown(), [asset.data.data, undefined, undefined])
  // A journal can record the attachment before its bytes.
  await writeFile(path.join(folder, 'events.jsonl'), [journal[1], asset].map(e => JSON.stringify(e)).join('\n'))
  const alias = path.join(root, 'parent')
  await symlink(path.dirname(folder), alias, 'junction')
  const again = message('one', picture)
  const linked = { ...session, workspacePath: path.join(alias, session.sessionId) }
  const lookup = pictureJournal(linked, 'new', [again], [])
  const arriving = message('one', picture)
  assert.deepEqual(restoredHistory([again], [arriving], await lookup), [])
  assert.equal(arriving.data.attachments[0].picture, asset.data.data)
})

test('an earlier conversation of Claude keeps every word of a person, and what came before it was made smaller', async () => {
  const person = words => ({ type: 'user', origin: { kind: 'human' }, message: { content: words } })
  const says = (id, ...content) => ({ type: 'assistant', message: { id, content } })
  const words = text => ({ type: 'text', text })
  const call = id => ({ type: 'tool_use', id, name: 'Bash', input: { command: id } })
  const gave = (id, content, more) => ({ type: 'user', message: { content: [{ type: 'tool_result', tool_use_id: id, content }] }, ...more })
  const queued = (kind, prompt) => ({ type: 'attachment', attachment: { type: 'queued_command', commandMode: 'prompt', origin: { kind }, prompt } })
  const long = 'ü'.repeat(3 * 1024 * 1024)
  const record = [
    ['long', null, person(long)],
    ['calls', 'long', says('one', call('first'))],
    ['calls-2', 'calls', says('one', call('second'))],
    ['beside', 'calls', gave('first', 'a')],
    ['result', 'calls-2', gave('second', 'b')],
    ['during', 'result', queued('human', 'While you work')],
    ['agent', 'during', queued('peer', 'Not from a person')],
    ['done', 'agent', says('two', words('Done.'))],
    ['time', 'done', { type: 'system', subtype: 'turn_duration', durationMs: 9 }],
    ['left', 'time', person('Left behind')],
    ['left-2', 'left', says('three', words('Left too.'))],
    ['smaller', null, { type: 'system', subtype: 'compact_boundary', logicalParentUuid: 'time' }],
    ['summary', 'smaller', { type: 'user', isCompactSummary: true, message: { content: 'This session is being continued' } }],
    ['next', 'summary', person('Go on')],
    ['asks', 'next', says('four', call('third'))],
    ['no', 'asks', gave('third', 'Not this one', { toolDenialKind: 'user-rejected' })],
    ['cut', 'no', { ...says('five', words('Then I')), isAbortedMidStream: true }],
  ].map(([uuid, parentUuid, row], at) => ({ uuid, parentUuid, timestamp: new Date(at).toISOString(), ...row }))
  const file = Buffer.from(record.map(row => JSON.stringify(row) + '\n').join(''))
  const $ = {
    session: { info: async () => ({ transcriptPath: 'record' }), messages: async () => [{ uuid: 'cut' }, { uuid: 'not written yet' }] },
    fs: {
      stat: async () => ({ size: file.length }),
      read: async (_, { offset, length }) => ({ base64: file.subarray(offset, offset + length).toString('base64') }),
    },
  }
  const heard = (await earlier($)).flatMap(({ uuid, events }) => events.map(event =>
    [uuid, event.door ?? event.k, event.said ?? event.reason ?? event.id ?? event.content?.map(block => block.text ?? block.id ?? block.tool_use_id).join()]))
  assert.deepEqual(heard, [
    ['long', 'prompt', long],
    ['calls', 'response', 'first'],
    ['calls-2', 'response', 'second'],
    ['beside', 'done', 'first'], ['beside', 'tool-result', 'first'],
    ['result', 'done', 'second'], ['result', 'tool-result', 'second'],
    ['during', 'prompt', 'While you work'],
    ['done', 'response', 'Done.'],
    ['time', 'turnEnd', 'answer'],
    ['smaller', 'compact', undefined],
    ['next', 'prompt', 'Go on'],
    ['asks', 'response', 'third'],
    ['no', 'decided', 'third'], ['no', 'tool-result', 'third'],
    ['cut', 'response', 'Then I'], ['cut', 'turnEnd', 'aborted'],
  ])
})
