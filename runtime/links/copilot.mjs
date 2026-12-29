// The chat of Copilot: joins its session as an extension, tells Kodosi what happens in it, and does what Kodosi says.
import { joinSession } from '@microsoft/copilot-sdk/extension'

import { runCommands } from './chat.mjs'
import { follow, run, turnEnded } from './copilot/commands.mjs'
import { shaped } from './copilot/events.mjs'
import { facts, readCredits, readQuota, readTasks } from './copilot/facts.mjs'
import { restore } from './copilot/history.mjs'
import { copilot, delivery, isOpen, post, tell, terminal } from './copilot/link.mjs'
import { assets, fill, fit, forget, remember } from './copilot/pictures.mjs'
import { decide, form, plan } from './copilot/questions.mjs'

const READ_AGAIN = {
  'session.todos_changed': [readTasks],
  'session.session_limits_changed': [readCredits],
  'session.idle': [readCredits],
}

function heard(event) {
  if (event.type === 'session.snapshot_rewind') return rewound()
  if (event.type === 'session.binary_asset') return remember(event.data)
  if (!event.agentId && (event.type === 'assistant.idle' || event.type === 'session.idle')) turnEnded()
  if (!copilot.early) {
    // Current CLIs send the merged readings with the result. Earlier ones refresh their snapshot at idle.
    if (event.type === 'assistant.usage' || event.type === 'model.call_failure') {
      if (event.data.quota) readQuota(event.data.quota)
    } else if (event.type === 'session.idle' && copilot.session.rpc.quota) readQuota()
    for (const read of READ_AGAIN[event.type] ?? []) read()
  }
  const shown = shaped(event, assets)
  follow(event)
  if (!shown) return
  if (shown.data.attachments) fit(shown.data.attachments)
  if (copilot.early) {
    copilot.early.push(shown)
  } else {
    fill(shown)
    tell('event', shown)
  }
}

// Copilot went back to an earlier point of the conversation.
function rewound() {
  const isRead = !copilot.early
  copilot.early = []
  turnEnded()
  forget()
  // A conversation that is still being read begins anew by itself.
  if (!isRead) return
  tell('rewind')
  copilot.shown = restore()
}

if (isOpen() && terminal) {
  delivery.write(body => post('/v1/events', body))
  copilot.session = await joinSession({
    events: { streaming: true },
    permissions: { onRequest: decide },
    interaction: { onElicitationRequest: form, onExitPlanModeRequest: plan },
  })
  copilot.session.on(heard)
  copilot.shown = facts().then(restore)
  await copilot.shown
  await delivery.settled()
  const pause = ms => new Promise(resolve => setTimeout(resolve, ms, true))
  // A rewind gives everything back that was not done, so what comes before its end is left.
  runCommands(isOpen, post, command => { if (!copilot.early) run(command) }, pause)
}
