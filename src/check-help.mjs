/** Build gate for the offline UI help. Dynamic Row/Help keys also use the Field type in svelte-check. */
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'

const load = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')
const dictionary = (lang) => JSON.parse(load('../seed/help.' + lang + '.json')).entries
const en = dictionary('en'),
  ru = dictionary('ru')
const extra = JSON.parse(load('./help-extra.json'))
assert.deepEqual(Object.keys(en).sort(), Object.keys(ru).sort(), 'RU / EN help keys disagree')
const impacts = new Set(['live', 'next', 'reload', 'restart', 'preview', 'rescan', 'engine'])
const text = (value, key) => assert(typeof value === 'string' && value.trim(), 'Missing help text for ' + key)
for (const [key, entry] of Object.entries(en)) {
  assert(impacts.has(entry.impact), key)
  for (const field of ['impact', 'bigmoe_key']) assert.equal(entry[field], ru[key][field], key)
  for (const field of ['label', 'summary', 'effect']) {
    text(entry[field], key)
    text(ru[key][field], key)
  }
  assert.notEqual(entry.summary, ru[key].summary, key)
}
for (const [key, entry] of Object.entries(extra)) {
  assert(!Object.hasOwn(en, key), 'Duplicate help entry ' + key)
  assert(impacts.has(entry.impact), key)
  for (const field of ['label', 'summary', 'effect']) {
    const pair = entry[field]
    assert(Array.isArray(pair) && pair.length === 2, key)
    pair.forEach((value) => text(value, key))
    if (field !== 'label') assert.notEqual(pair[0], pair[1], key)
  }
}
const fields = new Set([...Object.keys(en), ...Object.keys(extra)])
const requireField = (key, source) =>
  assert(fields.has(key), 'Missing RU/EN help for ' + key + ' in ' + source)
const settings = load('./contract.ts').match(/export interface Settings\s*\{([^}]+)\}/)[1]
const mapping = {
  system: 'system_prompt',
  thinking: 'reasoning',
  models_root: 'root',
  moe_stream: 'bigmoe.expert_streaming',
  ram_expert_mib: 'bigmoe.ram_expert_mib',
  gpu_expert_mib: 'bigmoe.gpu_expert_mib',
  workspace: 'agent.workspace',
  policy: 'agent.policy',
  tools: 'agent.tool',
  agent: 'agent.enabled',
}
for (const [, name] of settings.matchAll(/^\s*(\w+)\??:/gm)) requireField(mapping[name] ?? name, 'Settings')
for (const filename of readdirSync(new URL('.', import.meta.url)).filter((file) =>
  file.endsWith('.svelte'),
)) {
  const source = load('./' + filename)
  for (const [, name] of source.matchAll(/\bfield\s*=\s*["']([^"']+)["']/g)) requireField(name, filename)
  for (const [, name] of source.matchAll(/\binfo\(t,\s*["']([^"']+)["']/g)) requireField(name, filename)
}
console.log('Verified RU and EN help for ' + fields.size + ' fields')
