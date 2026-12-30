// What the chat shows beside the conversation: the model and its mode, commands, settings, use.
import { commandList, display, optional } from '../chat.mjs'
import { isOpen, reason, tell } from './link.mjs'
import { checks } from './questions.mjs'

const COMMAND_WORDS = 160
// These can add commands and take some away.
const CHANGE_COMMANDS = new Set(['reload-plugins', 'plugin', 'skills', 'mcp'])

let mode = ''
let bypass = false
let lists = 0
// What Claude's own list says of each command. `$.command.list` leaves out what a command takes and that it is hidden.
const described = new Map()

export async function facts($) {
  lists += 1
  const [session, model, cwd, usage, modes, commands, settings] = await Promise.all([
    optional(() => $.session.id()),
    optional(() => $.session.model()),
    optional(() => $.session.cwd()),
    optional(() => $.session.usage()),
    modesOff($),
    commandsOf($),
    optional(() => $.config.list()),
  ])
  return { agent: 'claude', session, model, cwd, usage, ...modes, commands, settings: Boolean(settings), mode: mode || undefined, bypass }
}

async function modesOff($) {
  const [permissions, auto] = await Promise.all([
    optional(() => $.settings.read({ key: 'permissions' })),
    optional(() => $.settings.read({ key: 'disableAutoMode' })),
  ])
  return {
    autoOff: auto === 'disable' || permissions?.disableAutoMode === 'disable',
    bypassOff: permissions?.disableBypassPermissionsMode === 'disable',
  }
}

function commandsOf($) {
  return optional(async () => {
    const own = (await $.command.list()).filter(({ name }) => !name.startsWith('_') && !described.get(name)?.isHidden)
    return commandList(own).map(({ name, description, plugin, source }) => ({
      name,
      description: display(description ?? '', COMMAND_WORDS),
      origin: display(plugin || source, COMMAND_WORDS),
      hint: display(described.get(name)?.argumentHint, COMMAND_WORDS),
    }))
  })
}

export function isKnown(command) {
  return described.has(command)
}

async function refreshCommands($) {
  if (!isOpen()) return
  const own = ++lists
  const commands = await commandsOf($)
  if (commands && own === lists) tell('commands', { commands })
}

export function ran($, command) {
  if (CHANGE_COMMANDS.has(command)) refreshCommands($)
}

export async function settings($) {
  tell('settings', { rows: await optional(() => $.config.list()) ?? [] })
}

export async function set($, { key, value }) {
  let became
  try {
    became = await $.config.set({ key, value })
  } catch (error) {
    became = { deny: reason(error) }
  }
  tell('set', { key, value: became.value, deny: became.deny })
  if (became.deny === undefined) settings($)
}

function modeIs(to, from, fields) {
  if (!to) return
  mode = to
  if (to === 'bypassPermissions' || from === 'bypassPermissions') bypass = true
  tell('mode', { mode: to, from, ...fields })
}

export function hearFacts(on) {
  on('command.describe', async ($, e, next) => {
    const shown = await next(e)
    described.set(e.command, shown)
    return shown
  })

  on('session.measure', async ($, e, next) => {
    tell('measure', { context: e.context, limits: e.rateLimits, cost: e.cost })
    return next(e)
  })

  on('classic.PostModelSwitch', async ($, e, next) => {
    // For a plan and after a refusal Claude switches by itself. What somebody chose stays its setting.
    const typed = e.source === 'auto' ? undefined : e.requested_model ?? e.to_model
    tell('model', { model: e.to_model, typed })
    return next(e)
  })

  on('classic.CwdChanged', async ($, e, next) => {
    tell('cwd', { cwd: e.new_cwd })
    const result = await next(e)
    refreshCommands($)
    return result
  })

  on('classic.UserPromptSubmit', async ($, e, next) => {
    modeIs(e.permission_mode)
    return next(e)
  })

  on('classic.Stop', async ($, e, next) => {
    modeIs(e.permission_mode, undefined, {
      background: (e.background_tasks ?? []).filter(task => task.type === 'shell' && task.status === 'running').length,
    })
    return next(e)
  })

  // Telemetry alone reports decisions and mode changes, and its other fields identify the user.
  on('telemetry.log', { to: 'collector' }, async ($, e, next) => {
    const { attributes } = e
    if (e.event === 'tool_decision' && attributes) {
      checks.delete(attributes.tool_use_id)
      tell('decided', { id: attributes.tool_use_id, decision: attributes.decision, mode: attributes.permission_mode })
    } else if (e.event === 'permission_mode_changed' && attributes) {
      modeIs(attributes.to_mode, attributes.from_mode)
    }
    return next(e)
  })
}
