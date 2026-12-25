// What the chat takes from each event of Copilot. All else stays in Copilot.
import { brief, display, mcpInput } from '../chat.mjs'
import { READABLE_PICTURE, bytesOf, fit, picturesOf } from './pictures.mjs'

const MOST_SAID = 64 * 1024
// Copilot's own line before the words that a person scheduled.
const SCHEDULED = /^\[Scheduled prompt #\d+\]\n/

const READ = {
  'user.message': ['delivery'],
  'assistant.message_start': ['messageId'],
  'assistant.message_delta': ['messageId'],
  'assistant.message': ['messageId'],
  'assistant.reasoning_delta': ['reasoningId'],
  'assistant.reasoning': ['reasoningId'],
  'assistant.turn_start': ['turnId'],
  'assistant.turn_end': ['turnId'],
  'assistant.idle': ['aborted'],
  'assistant.server_tool_progress': ['kind', 'outputIndex', 'status'],
  'assistant.service_tier_wait': ['turnId'],
  'session.compaction_start': ['compactionAttemptId', 'trigger'],
  'session.compaction_complete': ['compactionAttemptId', 'trigger', 'success', 'error'],
  'session.idle': ['aborted'],
  'session.error': ['errorType', 'message'],
  abort: [],
  'tool.execution_start': ['toolCallId', 'toolName', 'toolTitle', 'mcpServerName', 'mcpToolName', 'mcpServerDisplayName'],
  'tool.shell_output': ['toolCallId', 'text'],
  'tool.execution_progress': ['toolCallId', 'progressMessage'],
  'tool.execution_complete': ['toolCallId', 'success'],
  'system.notification': ['kind'],
  'permission.completed': ['toolCallId'],
  'elicitation.requested': ['requestId', 'toolCallId'],
  'elicitation.completed': ['requestId', 'action', 'content'],
  'exit_plan_mode.completed': ['requestId', 'approved'],
  'subagent.started': ['toolCallId', 'agentName', 'agentDisplayName', 'executionMode'],
  'subagent.completed': ['toolCallId', 'cancelled'],
  'subagent.failed': ['toolCallId'],
  'session.usage_info': ['tokenLimit', 'currentTokens'],
  'session.context_cleared': [],
  'session.resume': [],
  'session.context_changed': ['cwd'],
  'session.model_change': ['newModel', 'reasoningEffort', 'contextTier'],
  'session.mode_changed': ['newMode'],
  'session.permissions_changed': ['mode'],
}

// Words that have to arrive whole, and what is taken from inside of a field.
const TAKEN = {
  'user.message': said,
  'assistant.message_delta': ({ deltaContent }) => ({ deltaContent: display(deltaContent) }),
  'assistant.message': ({ content, citations }) => ({ content: display(content), sources: sourcesOf(citations?.sources) }),
  'assistant.reasoning_delta': ({ deltaContent }) => ({ deltaContent: display(deltaContent) }),
  'assistant.reasoning': ({ content }) => ({ content: display(content) }),
  'assistant.service_tier_wait': ({ discardedMessageIds, discardedReasoningIds }) => ({
    discardedMessageIds: discardedMessageIds?.slice(-400), discardedReasoningIds: discardedReasoningIds?.slice(-400),
  }),
  'permission.completed': ({ result }) => ({ result: { kind: result.kind, feedback: display(result.feedback, MOST_SAID) } }),
  'tool.execution_start': called,
  'tool.execution_complete': completed,
}

export function shaped(event, assets) {
  const { type, id, agentId, timestamp, data: raw } = event
  const fields = READ[type]
  if (!fields || staysIn(event)) return null
  const data = {}
  for (const field of fields) data[field] = brief(raw[field])
  Object.assign(data, TAKEN[type]?.(raw, assets))
  return { type, data, id, agent: agentId, at: Date.parse(timestamp) || undefined }
}

// An event of the record. The record keeps a thought only with the message that came of it.
export function recorded(event, assets) {
  const { type, data, ...rest } = event
  if (type.endsWith('_delta')) return []
  const thought = { reasoningId: 'before ' + data.messageId, content: data.reasoningText }
  const before = type === 'assistant.message' && thought.content && { ...rest, type: 'assistant.reasoning', data: thought }
  return [before, event].map(each => each && shaped(each, assets)).filter(Boolean)
}

// The messages that Copilot slips in, the thoughts of a helper, and a draft that Copilot may still drop.
function staysIn({ type, agentId, data }) {
  if (type === 'user.message') return !isPersons(data)
  const isThought = type === 'assistant.reasoning' || type === 'assistant.reasoning_delta'
  if (isThought && agentId) return true
  const isDraft = data.fusion && !data.fusion.commitId
  return isDraft && (isThought || type === 'assistant.message_start' || type === 'assistant.message_delta')
}

// Copilot names the source of a message of its own.
function isPersons({ source = 'user', isAutopilotContinuation }) {
  return !isAutopilotContinuation && (source === 'user' || source.startsWith('schedule-'))
}

function said({ content, attachments }, assets) {
  return {
    content: display(content.replace(SCHEDULED, ''), MOST_SAID),
    attachments: attachments?.slice(0, 16).map(attached => {
      const { type, path, mimeType } = attached
      const isPicture = type === 'file' || (type === 'blob' && mimeType.startsWith('image/'))
      return { type, path, picture: isPicture ? bytesOf(attached, assets) : undefined }
    }),
  }
}

function called({ mcpServerName, mcpToolName, mcpServerDisplayName, arguments: input }) {
  const isMcp = mcpServerName || mcpToolName || mcpServerDisplayName
  return { arguments: isMcp ? mcpInput(input) : brief(input) }
}

function completed({ success, error, shellExecution, fileEdits, result: found }, assets) {
  const isSecret = found?.sensitivityLabel?.isEncrypted
  const result = isSecret ? undefined : found
  const pictures = picturesOf(result, assets)
  fit(pictures)
  return {
    result: result && { content: brief(result.content), detailedContent: brief(result.detailedContent) },
    error: error && { message: brief(error.message) },
    shellExecution: shellExecution && { exitCode: shellExecution.exitCode },
    shell: display(result?.structuredContent?.shellId, 400),
    sources: sourcesOf(pagesOf(result?.content)),
    pictureFiles: success && !isSecret ? drawn(fileEdits) : undefined,
    pictures,
  }
}

// The names of the pictures that a step wrote.
function drawn(edits = []) {
  const files = edits.filter(({ kind, path }) =>
    (kind === 'create' || kind === 'edit') && (READABLE_PICTURE.test(path) || /\.(svg|bmp)$/i.test(path)))
  return files.length ? files.slice(0, 8).map(({ path }) => display(path.split(/[\\/]/).pop(), 400)) : undefined
}

function sourcesOf(pages) {
  return pages?.filter(({ url }) => url && url.length <= 2048).slice(0, 16).map(({ url, title }) => ({ url, title: display(title, 400) }))
}

// The pages that Copilot's own search of the web found.
function pagesOf(content) {
  if (!content?.startsWith('{"search_result_groups":')) return undefined
  try {
    return JSON.parse(content).search_result_groups.flatMap(group => group.items ?? [])
  } catch {
    return undefined
  }
}
