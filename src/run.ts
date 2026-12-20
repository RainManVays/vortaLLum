import type { AppEvent, Message, Usage } from './contract'

export interface Request {
  call_id: string
  name: string
  arguments: unknown
  decision?: string
  risk?: string
  host?: boolean
  via?: string
  runner?: string
  code?: string
  workspace?: string
  timeout_seconds?: number
  diff?: string
  status: string
  text?: string
}
export interface Run {
  id: string
  chat: string
  tool_diagnostics?: Message['tool_diagnostics']
  usage?: Usage
  seq: number
  generation?: number
  changedSettings?: boolean
  model: string
  question?: { call_id: string; question: string; options: string[]; text: string; sending: boolean }
  round?: { round: number; limit: number }
  phase: string
  text: string
  reasoning: string
  calls: Request[]
}
export interface Stored extends Message {
  run_status?: string
  run_id?: string
  partial?: boolean
  status?: string
  diff?: string
}
export function currentEvent(run: Run, e: AppEvent) {
  return (
    e.v === 1 &&
    e.session_id === run.chat &&
    e.run_id === run.id &&
    e.seq > run.seq &&
    (run.generation == null || e.generation === run.generation)
  )
}
export function event(run: Run, e: AppEvent) {
  if (!currentEvent(run, e)) return false
  run.generation ??= e.generation
  run.seq = e.seq
  const p = e.payload
  const call = run.calls.find((c) => c.call_id === p.call_id)
  switch (e.kind) {
    case 'agent.round':
      run.round = p
      break
    case 'tools.selected':
      run.tool_diagnostics = p
      break
    case 'usage.updated':
      run.usage = p
      if (p.calls?.at(-1)?.processed != null && p.calls.at(-1).ttft_ms == null) run.phase = 'prefill'
      break
    case 'model.state':
      run.phase = p.state
      break
    case 'message.delta':
      run.phase = 'generating'
      run.text = (p.reset ? '' : run.text) + (p.text ?? '')
      break
    case 'reasoning.delta':
      run.phase = 'thinking'
      run.reasoning = (p.reset ? '' : run.reasoning) + (p.text ?? '')
      break
    case 'question.requested':
      if (!call)
        run.calls.push({
          ...p,
          name: 'ask_user_question',
          arguments: p.arguments ?? { question: p.question },
          status: 'question',
        })
      run.question = { ...p, text: '', sending: false }
      run.phase = 'question'
      break
    case 'question.answered':
      if (run.question?.call_id === p.call_id) run.question = undefined
      run.phase = 'generating'
      break
    case 'tool.requested':
      if (!call) run.calls.push({ ...p, status: p.auto ? 'executing' : 'pending' })
      run.phase = p.auto ? 'executing' : 'approval'
      break
    case 'tool.decided':
      if (call) {
        call.status = p.decision === 'deny' ? 'denied' : 'executing'
        call.decision = p.decision
      }
      run.phase = 'executing'
      break
    case 'tool.result':
      if (call) Object.assign(call, { text: p.text, status: p.status, decision: p.decision ?? call.decision })
      run.phase = 'generating'
      break
  }
  return true
}
// Tool call ids can repeat in different turns. Index once, then decode arguments
// only for the rows currently being shown.
export function indexCalls(messages: Stored[]) {
  type Call = { name: string; arguments: unknown }
  const functions = new Map<string, Map<string, Call>>()
  const byRun = new Map<string, { name: string; status: string }[]>()
  function lookup(msg: Stored) {
    return functions.get(msg.run_id ?? '')?.get(msg.tool_call_id ?? '')
  }
  function status(msg: Stored) {
    return (
      msg.tool_status ??
      (!msg.status || ['pending', 'executing'].includes(msg.status) ? 'imported' : msg.status)
    )
  }
  for (const msg of messages) {
    if (!msg.tool_calls?.length) continue
    const id = msg.run_id ?? ''
    const calls = functions.get(id) ?? new Map()
    for (const call of msg.tool_calls) calls.set(call.id, call.function)
    functions.set(id, calls)
  }
  for (const msg of messages) {
    if (!msg.run_id || msg.role !== 'tool') continue
    const calls = byRun.get(msg.run_id) ?? []
    calls.push({ name: lookup(msg)?.name ?? 'tool', status: status(msg) })
    byRun.set(msg.run_id, calls)
  }
  function details(msg: Stored) {
    const fn = lookup(msg)
    let args = fn?.arguments
    try {
      if (typeof args === 'string') args = JSON.parse(args)
    } catch {
      /* display malformed arguments verbatim */
    }
    return {
      name: fn?.name ?? 'tool',
      args,
      status: status(msg),
      diff: msg.tool_diff ?? msg.diff,
      runner: msg.runner,
      code: msg.code,
      decision: msg.tool_decision,
      host: msg.host, risk: msg.risk, via: msg.via,
      result: msg.content,
    }
  }
  return { byRun, details }
}

// Batch adjacent deltas for a single stream. Decisions, transitions, resets and
// completion must observe every preceding delta, even within the same frame.
export function batchedEvents(consume: (event: AppEvent) => void) {
  let pending: AppEvent | undefined
  let timer: ReturnType<typeof setTimeout>
  function flush() {
    clearTimeout(timer)
    const event = pending
    pending = undefined
    if (event) consume(event)
  }
  return {
    push(e: AppEvent) {
      if (
        pending &&
        e.run_id === pending.run_id &&
        e.session_id === pending.session_id &&
        e.v === pending.v &&
        e.generation === pending.generation
      ) {
        if (e.seq <= pending.seq) return
        if (e.kind === pending.kind && !e.payload.reset) {
          pending.seq = e.seq
          pending.payload.text += e.payload.text ?? ''
          return
        }
      }
      flush()
      if (e.kind !== 'message.delta' && e.kind !== 'reasoning.delta') return consume(e)
      pending = { ...e, payload: { ...e.payload, text: e.payload.text ?? '' } }
      timer = setTimeout(flush, 25)
    },
    dispose() {
      clearTimeout(timer)
      pending = undefined
    },
  }
}
