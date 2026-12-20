// IPC v1. invoke('api', {op, args}) where args defaults to {}. Errors reject as strings.
export type ToolDecision = 'deny' | 'once' | 'always' | 'full_chat'
export interface Settings {
  preset: string
  engine: 'native' | 'bigmoe' | 'demo'
  mode: 'cpu' | 'hybrid' | 'auto'
  vram_target_mib: number
  reserve_mib: number
  ram_limit_mib: number | null
  threads: number
  threads_auto: boolean
  gpu_id: string | null
  context: number
  max_tokens: number
  round_limit: number
  gpu_layers: number | null
  gpu_expert_mib: number | null
  ram_expert_mib: number | null
  temperature: number
  thinking: boolean
  system: string
  policy: 'ask_each' | 'read' | 'approve' | 'full' | 'host'
  locale: 'system' | 'ru' | 'en'
  theme: 'system' | 'dark' | 'light'
  chat_font_size: number
  ui_font_size: number
  workspace: string | null
  agent: boolean
  tools: string[]
  top_p: number | null
  top_k: number | null
  min_p: number | null
  presence_penalty: number | null
  repeat_penalty: number | null
  seed: number | null
  vision_mode: 'always' | 'off'
  projector_file: string
  models_root: string
  moe_stream: boolean
  idle_seconds: number
}
export interface Profiles {
  logging?: {
    trace_until?: number
    level: 'off' | 'error' | 'warn' | 'info' | 'debug' | 'trace'
    size_mib: number
    files: number
  }
  skills?: { roots: string[]; enabled: string[] }
  tools_catalog?: CustomTool[]
  revision: number
  common: Partial<Settings>
  overrides: Record<string, Partial<Settings>>
  prompts: { id: string; name: string; text: string }[]
}
export interface CustomTool {
  name: string
  description: string
  runner: 'run_bash' | 'run_python'
  code: string
}
export interface ToolSnapshot {
  name: string
  selected: boolean
  available: boolean
  reasons: string[]
  permission: 'allow_once' | 'read' | 'approve' | 'full' | 'host' | 'auto' | 'answer'
}
export interface ToolStatus extends ToolSnapshot {
  workspace: boolean
  network: boolean
  runner?: string
  limits: Record<string, unknown>
  schema: {
    function: {
      name: string
      description: string
      parameters: { properties: Record<string, unknown>; required: string[] }
    }
  }
}
export interface ToolDiagnostics<T = ToolStatus> {
  sent: boolean
  agent: boolean
  demo: boolean
  tools: T[]
  sandbox: boolean
}
export interface Model {
  recommended: Partial<Settings>
  context_train: number | null
  id: string
  name: string
  path: string
  bytes: number
  architecture: string
  parts: number
  context: number
  available: boolean
  problem: string | null
  experts: number | null
  vision_capable?: boolean
  projector: boolean
  projectors?: { file: string; bytes: number }[]
}
export interface Sample {
  bmoe?: {
    prefill_read_mib?: number
    read_mib?: number
    cache_hit_pct?: number
    cache_resident_mib?: number
    cache_budget_mib?: number
    cache_evictions?: number
    cache_rereads?: number
    flash_wait_s_tok?: number
  }
  budget?: { estimated?: boolean; window: number; reserve: number; input: number; remaining: number; omitted: number }
  prompt_tokens?: number
  cache_n?: number
  processed?: number
  prompt_n?: number
  completion_tokens?: number
  total_tokens?: number
  prompt_ms?: number
  predicted_ms?: number
  prompt_per_second?: number
  predicted_per_second?: number
  prompt_per_token_ms?: number
  predicted_per_token_ms?: number
  ttft_ms?: number
}
export interface Usage extends Sample {
  calls?: Sample[]
}
export interface Attachment {
  id: string
  name: string
  mime: string
  bytes: number
}
export interface Message {
  seq?: number
  created_at?: number
  attachments?: Attachment[]
  profile?: Pick<Settings, 'preset' | 'engine' | 'context'>
  usage?: Usage
  role: string
  content: string
  tool_calls?: any[]
  tool_call_id?: string
  tool_status?: string
  tool_decision?: string
  risk?: string
  host?: boolean
  via?: string
  tool_diff?: string
  runner?: string
  code?: string
  tool_diagnostics?: ToolDiagnostics<ToolSnapshot>
}
export interface SearchJump {
  query: string
  positions: number[]
  index: number
  prior?: { index: number; offset: number }
}
export interface Chat {
  pinned?: boolean
  archived?: boolean
  title_match?: boolean
  matches?: number[]
  snippet?: string
  attachments?: Attachment[]
  id: string
  title: string
  draft: string
  updated_at: number
  settings: Settings
  messages?: Message[]
}
export interface Hardware {
  cpu_name: string | null
  physical_cores: number | null
  logical_cpus: number
  ram_total_mib?: number
  ram_available_mib?: number
  gpus: {
    id: string
    name: string
    total_mib?: number
    free_mib?: number
    shared: boolean | null
    cuda: boolean
  }[]
  gpu_telemetry: boolean
}
export interface Estimate {
  weights_mib: number
  context_mib: number
  buffers_mib: number
  ram_mib: number | null
  ram_budget_mib?: number | null
  vram_mib: number | null
  deficit_mib: number | null
  budget_mib: number | null
  errors: string[]
  warnings: string[]
}
export interface Status {
  vision?: boolean
  projector?: string
  log_error?: boolean
  error?: string
  state: string
  pid?: number
  port?: number
  ram_mib?: number
  ram_limit_mib?: number
  ram_charged_mib?: number
  vram_mib?: number
  peak_vram_mib?: number
  streaming?: boolean | null
  plan?: {
    state: 'cached' | 'unavailable' | 'none' | 'unconfirmed' | 'busy'
    regime?: string
    streaming_declined?: boolean | null
    decline_reason?: string
    ram_expert_mib?: number
    gpu_expert_mib?: number
    gpu_layers?: number
  }
  engine?: string
  preset?: string
  mode?: string
  n_ctx?: number
  version?: string
}
export interface Bootstrap {
  models_error?: string
  presets?: Record<string, Pick<Model, 'recommended' | 'context_train'>>
  profiles: Profiles
  tool_names: string[]
  chats: Chat[]
  chat: Chat
  models: Model[]
  status: Status
  defaults: Settings
}
export interface AppEvent {
  v: 1
  session_id: string
  run_id: string
  generation: number
  seq: number
  kind: string
  payload: any
}
/*
bootstrap {} -> Bootstrap (chat incl messages) | {setup:Draft} on first launch
restart_setup {} -> null
setup_state {} / setup_save {settings,server} / setup_check {settings,server,step} / setup_finish {settings,server} -> Draft
pick_server {} -> string|null
hardware {} -> Hardware
estimate_memory {settings,hardware,bytes} -> Estimate
enabled_skills {} -> {alias,name,description}[]
scan_skills {roots} -> {suggested,items,missing,truncated}
open_folder {path} / open_logs {} -> null
log_path {} -> string
last_working_profile {} -> Partial<Settings>|null
list_chats {query?:string} -> Chat[]
flag_chat {id,flag:'pinned'|'archived',value:boolean} -> null
preview_delete {id} -> {title,messages,files,token}
delete_chat {id,token} -> null
read_chat {id} -> Chat incl messages
create_chat {title?:string,settings:Settings} -> Chat incl messages
edit_chat {id,patch:{title?,draft?,settings?:Settings}} -> Chat
save_profiles {id,settings:Settings,profiles:Profiles,after_run_id?:string} -> {chat:Chat,profiles:Profiles} | {deferred:true,run_id,revision}
tool_diagnostics {settings:Settings,tools_catalog:CustomTool[]} -> ToolDiagnostics
help_me {question:string,guide:string,section:string,preset:string,engine:string} -> {answer:string}
diagnostic_report {} -> string (sanitized JSON)
save_diagnostic_report {report:string} -> string|null (native save dialog)
cancel_help {} -> null
Deferred save emits settings.applied {chat,profiles} or settings.failed {error} before run.finished.
answer_question {run_id,call_id,answer:string|null} -> null
pick_folder {purpose?:'attachments'} -> string|null
pick_attachments {} -> string[]
preview_attachments {paths:string[]} -> {files,skipped,truncated}
stage_attachment {id,files} -> Attachment[]
remove_attachment {id,attachment_id} -> Attachment[]
pick_history {purpose:'import'|'markdown'|'json'} -> string|null
preview_import {path} / import_history {path,hash} -> {total,imported,duplicates,skipped,unsupported,ids,hash,existing_id?,preview?:{title,first,last,messages,files,bytes}}
preview_export {id,path,format} / export_chat {id,path,format,preview} -> {path,bytes,exists,hash,previous}
check_workspace {workspace:string} -> null
scan_models {root:string} -> Model[]
status {} -> Status (poll every 2s)
load_model {id,settings:Settings} -> {run_id:string} async
unload_model {} -> null
send_message {id,settings:Settings,text:string,attachment_ids:string[],run_id:string} -> {run_id:string} async, client UUID
cancel_run {run_id} -> null
decide_tool {run_id,call_id,allow:boolean,always?:boolean,full_chat?:boolean} -> null
tool_grants {id} -> {name,count,scopes:[{kind,path?,host?,runner?}]}[]
revoke_tool_grants {id,name} -> null

listen('vortallum', (event)=> ... event.payload as AppEvent)
fixtures/events.jsonl envelope; run.started, model.state {state}, message.delta and reasoning.delta
{text,reset?:boolean}, tool.requested {call_id,name,arguments,diff?:string,auto?:boolean,risk?:string,host?:boolean,via?:string},
agent.round {round,limit}, tools.selected {tools,agent,demo,sent,sandbox} as in Message.tool_diagnostics,
tool.decided {call_id,decision:'allow_once'|'allow_always'|'allow_all'|'saved'|'read'|'approve'|'full'|'host'|'deny'}, tool.result {call_id,status,text,decision?},
run.finished {status:'completed'|'cancelled'|'failed',error?:string} also sent after load_model.
Default native CPU Qwen2.5 1.5B. engine demo + workspace null = virtual пример.txt.
*/

// Stand IPC v1. Stand jobs carry their own text and options, never chat identifiers.
export type StandMode = 'model' | 'skills' | 'agent'
export interface StandResources {
  skills: { alias: string; name: string; description: string }[] | null
  skill_error?: string
  tools: { name: string; description: string; network: boolean; available: boolean; runner?: string }[]
}
export interface StandDecision {
  call_id: string
  name: string
  arguments: Record<string, unknown>
  code?: string
  runner?: string
  recipient?: string
  question?: string
  options?: string[]
}
export type StandProfile = Partial<Settings> & Pick<Settings, 'preset' | 'engine'> & {
  execution?: StandMode
  skill_aliases?: string[]
  tool_names?: string[]
  resource_hash?: string
  weights_id?: string
  template_id?: string
  build_id?: string
  device_id?: string
}
export interface StandJob {
  prompt: string
  files: { name: string; text: string; sha256?: string }[]
  A: StandProfile
  B: StandProfile
}
export interface StandPreview {
  job: StandJob
  plan_hash: string
  differences: string[]
  busy: boolean
}
export interface StandUsage extends Usage {
  round?: number
  actions?: { call_id: string; name: string; status: string }[]
  tool_calls?: number
  tool_ok?: number
  tool_errors?: number
  tool_denied?: number
  wait_ms?: number
  load_ms?: number
  total_ms?: number
  first_text_ms?: number
  peak_rss_mib?: number
  peak_vram_mib?: number
  peak_charged_mib?: number
  reused?: boolean
  n_ctx?: number
  version?: string
}
export type StandStatus = 'queued' | 'running' | 'cancelled' | 'failed' | 'interrupted' | 'completed'
export interface StandRun {
  decision?: StandDecision
  run_id: string
  variant: 'A' | 'B'
  generation: number
  status: StandStatus
  profile: StandProfile
  text: string
  reasoning: string
  usage: StandUsage | null
  error: string | null
}
export interface ComparisonSummary {
  comparison_id: string
  prompt: string
  created_at: number
  selected_run_id: string | null
  status: StandStatus
}
export interface Comparison extends Omit<ComparisonSummary, 'prompt' | 'status'> {
  job: StandJob
  runs: StandRun[]
}
export interface StandEvent extends Pick<StandRun, 'run_id' | 'variant' | 'generation'> {
  v: 1
  seq: number
  comparison_id: string
  kind: StandStatus | 'decision' | 'text' | 'reasoning' | 'model.state' | 'usage.updated'
  payload: { text?: string; reset?: boolean; state?: string } & Partial<Omit<StandRun, 'text'>> & Partial<StandDecision>
}
