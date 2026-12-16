import type { AppEvent, Message, Usage } from './contract'

export interface Request {
  call_id: string
  name: string
  arguments: unknown
  decision?: string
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
  model: string
  question?: { call_id: string; question: string; options: string[]; text: string; sending: boolean }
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
export function event(run: Run, e: AppEvent) {
  if (e.v !== 1 || e.session_id !== run.chat || e.run_id !== run.id || e.seq <= run.seq) return false
  run.seq = e.seq
  const p = e.payload
  const call = run.calls.find((c) => c.call_id === p.call_id)
  switch (e.kind) {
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
export function savedCall(messages: Stored[], msg: Stored) {
  const match = messages.find(
    (m) => m.run_id === msg.run_id && m.tool_calls?.some((c) => c.id === msg.tool_call_id),
  )
  const fn = match?.tool_calls?.find((c) => c.id === msg.tool_call_id)?.function
  let args = fn?.arguments
  try {
    if (typeof args === 'string') args = JSON.parse(args)
  } catch {
    /* display malformed arguments verbatim */
  }
  return {
    name: fn?.name ?? 'tool',
    args,
    status:
      msg.tool_status ??
      (!msg.status || ['pending', 'executing'].includes(msg.status) ? 'imported' : msg.status),
    diff: msg.tool_diff ?? msg.diff,
    runner: msg.runner,
    code: msg.code,
    decision: msg.tool_decision,
    result: msg.content,
  }
}
