import assert from 'node:assert/strict'
import test from 'node:test'
import { MOST_BATCH, brief, commandList, copilotHistory, display, nextBatch } from './chat.mjs'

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

test('a stalled link drains both small events and large history rows in order', () => {
  const events = Array.from({ length: 5000 }, (_, block) => ({ k: 'text', block, text: 'a' }))
  events.push({ k: 'history', text: 'b'.repeat(MOST_BATCH) }, { k: 'turnEnd' })
  const pending = events.slice()
  const delivered = []
  while (pending.length) {
    const batch = nextBatch(pending)
    assert.ok(batch.length > 0 && batch.length <= 4096)
    if (batch.some(event => event.k === 'history')) assert.equal(batch.length, 1)
    delivered.push(...batch)
  }
  assert.deepEqual(delivered, events)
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
