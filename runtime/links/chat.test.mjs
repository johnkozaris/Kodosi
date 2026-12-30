import assert from 'node:assert/strict'
import { AsyncLocalStorage } from 'node:async_hooks'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'
import { MOST_BATCH, batches, brief, commandList, display, eventQueue } from './chat.mjs'
import { earlier } from './claude/history.mjs'
import { effortIn } from './claude/rows.mjs'
import { run } from './copilot/commands.mjs'
import { offered } from './copilot/facts.mjs'
import { pictureJournal, restoredHistory } from './copilot/history.mjs'
import { copilot } from './copilot/link.mjs'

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

test('Copilot reopens only a matching picture from the current conversation', async t => {
  const root = await mkdtemp(path.join(tmpdir(), 'copilot-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  const folder = path.join(root, 'real', 'chosen')
  await mkdir(folder, { recursive: true })
  const restore = async (session, rows) =>
    restoredHistory(rows, [], await pictureJournal(session, 'new', rows, []))
  const session = { workspacePath: folder, sessionId: path.basename(folder) }
  const bytes = await readFile(new URL('../src/files/fixtures/screenshot.png', import.meta.url))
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
  // Kodosi gives the words for the person while a view covers Claude's own box.
  const given = words => ({ ...person(words), origin: { kind: 'plugin', name: 'kodosi', asUser: true } })
  const says = (id, ...content) => ({ type: 'assistant', message: { id, content } })
  const words = text => ({ type: 'text', text })
  const call = id => ({ type: 'tool_use', id, name: 'Bash', input: { command: id } })
  const gave = (id, content, more) => ({ type: 'user', message: { content: [{ type: 'tool_result', tool_use_id: id, content }] }, ...more })
  const queued = (kind, prompt) => ({ type: 'attachment', attachment: { type: 'queued_command', commandMode: 'prompt', origin: { kind }, prompt } })
  const long = 'ü'.repeat(3 * 1024 * 1024)
  // However many steps there are, the words before them come back.
  const steps = Array.from({ length: 5000 }, (_, n) => [`step ${n}`, n ? `step ${n - 1}` : 'long', says(`step ${n}`, call(`step ${n}`))])
  const record = [
    ['long', null, person(long)],
    ...steps,
    ['calls', 'step 4999', says('one', call('first'))],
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
    ['next', 'summary', given('Go on')],
    ['asks', 'next', says('four', call('third'))],
    ['no', 'asks', gave('third', 'Not this one', { toolDenialKind: 'user-rejected' })],
    ['cut', 'no', { ...says('five', words('Then I')), isAbortedMidStream: true }],
    ['too', 'cut', queued('human', 'This too')],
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
  assert.deepEqual(heard.splice(1, steps.length), steps.map(([uuid]) => [uuid, 'response', uuid]))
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
    ['cut', 'response', 'Then I'],
    ['too', 'prompt', 'This too'], ['too', 'turnEnd', 'aborted'],
  ])
})

test('the words of Claude tell each way to set an effort', () => {
  const said = [
    'Set effort level to low (saved as your default for new sessions): Quick',
    'Effort level set to auto',
    'Set model to `Sonnet 5.6` and saved as your default for new sessions with `high` effort',
    'Set model to `Opus 5.6` and saved as your default for new sessions · `max` effort for this session only',
    'Set model to `Haiku 5.5` and saved as your default for new sessions',
  ]
  const efforts = said.map(words => effortIn(`<local-command-stdout>${words}</local-command-stdout>`))
  assert.deepEqual(efforts, ['low', 'auto', 'high', 'max', undefined])
})

test('a message that waits for the Enter goes into no later conversation of Claude, which keeps its own draft', async () => {
  const hooks = new Map()
  const { register } = await import('./claude.js')
  register((name, ...rest) => hooks.set(name, rest.at(-1)))
  const hook = (name, event) => hooks.get(name)($, event, e => e)
  const sent = []
  let box = 'A draft of the first'
  let conversation = 'first'
  let change, over
  const changed = new Promise(resolve => { change = resolve })
  const all = new Promise(resolve => { over = resolve })
  const says = (n, text) => ({ ok: true, text: JSON.stringify({ commands: [{ do: 'prompt', n, text }] }) })
  const commands = [says(1, 'For the first'), changed.then(() => says(2, 'For the second'))]
  // Somebody types, so nothing gets the first Enter. When they rest, another conversation is there.
  const enters = [async () => {
    await hook('session.end', { reason: 'resume' })
    await hook('session.load', { id: 'second' })
    conversation = 'second'
    box = 'A draft of the second'
    change()
    return { ok: false }
  }]
  const press = async () => {
    const text = box
    box = ''
    await hook('prompt.change', { origin: { kind: 'clear' } })
    await hook('prompt.submit', { origin: { kind: 'composer' }, text })
    sent.push([conversation, text])
    if (text === 'For the second') over()
    return { ok: true }
  }
  const $ = {
    env: { get: () => 'kodosi' },
    prompt: {
      read: () => ({ text: box }),
      fill: ({ text }) => { box = text; return { isFilled: true } },
      submit: ({ text }) => { sent.push([conversation, text]) },
    },
    clock: { sleep: ms => ms === 3100 || new Promise(() => {}) },
    http: {
      fetch: url => {
        if (url.endsWith('/v1/enter')) return (enters.shift() ?? press)()
        if (url.endsWith('/v1/next')) return commands.shift() ?? new Promise(() => {})
        return { ok: true }
      },
    },
  }
  await hook('session.start', { isInteractive: true })
  await all
  await new Promise(setImmediate)
  assert.deepEqual(sent, [['second', 'For the second']])
  assert.equal(box, 'A draft of the second')
})

test('Copilot compacts a conversation for another model only after a person agrees', async () => {
  const wants = { modelId: 'small', reasoningEffort: null, requireAvailable: true }
  const no = { ...wants, compactionDecision: 'cancel' }
  offered.set('model', { name: 'model', kind: 'builtin' })
  for (const how of ['change', 'command']) for (const [answer, asked] of [
    [{ action: 'accept', content: { decision: 'compact' } }, [wants, { ...wants, compactionDecision: 'compact' }]],
    [{ action: 'accept', content: { decision: 'long_context' } }, [wants, no, { ...wants, contextTier: 'long_context' }]],
    [{ action: 'accept', content: { decision: 'cancel' } }, [wants, no]],
    [{ action: 'cancel' }, [wants, no]],
  ]) {
    const calls = []
    const confirmation = { targetModelDisplayName: 'Small', currentTokens: 500, targetLimit: 100, longContextLimit: 900 }
    await new Promise(resolve => {
      const switchTo = async wanted => {
        calls.push(JSON.parse(JSON.stringify(wanted)))
        if (calls.length === asked.length) setImmediate(resolve)
        if (wanted.compactionDecision === 'cancel') return { status: 'cancelled' }
        return calls.length === 1 ? { status: 'confirmation_required', confirmation } : { status: 'applied' }
      }
      copilot.session = {
        rpc: {
          model: { switchTo, getSelectionPolicy: async () => ({ models: [] }) },
          commands: { invoke: async () => ({ kind: 'completed' }) },
        },
        ui: { elicitation: async () => answer },
      }
      run({ do: how, n: 1, text: '/model small' })
    })
    assert.deepEqual(calls, asked)
  }
})
