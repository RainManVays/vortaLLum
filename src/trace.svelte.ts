import type { Profiles } from './contract'

// The journal checks the same absolute deadline before every write.
export function traceActive(read: () => Profiles['logging']) {
  let now = $state(Date.now())
  $effect(() => {
    if (!read()?.trace_until) return
    now = Date.now()
    const timer = setInterval(() => (now = Date.now()), 1000)
    return () => clearInterval(timer)
  })
  return {
    get active() {
      const config = read()
      return config?.level === 'trace' && (config.trace_until == null || config.trace_until > now)
    },
  }
}
