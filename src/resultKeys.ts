// Search fields live inside the profile form. Enter opens a result locally.
// A skill has an inline description, so focus its checkbox without toggling it.
export function resultKeys(selector: string) {
  return (event: KeyboardEvent) => {
    const { key } = event
    if (event.isComposing) return
    if (event.altKey || event.ctrlKey || event.metaKey) {
      if (key === 'Enter') event.preventDefault()
      return
    }
    if (!['Enter', 'ArrowDown', 'ArrowUp'].includes(key)) return
    event.preventDefault()
    const rows = [...document.querySelectorAll<HTMLElement>('#profile-form ' + selector)]
    const index = rows.indexOf(event.currentTarget as HTMLElement)
    const next =
      key === 'ArrowUp'
        ? index < 0
          ? rows.length - 1
          : Math.max(0, index - 1)
        : key === 'ArrowDown'
          ? Math.min(rows.length - 1, index + 1)
          : Math.max(index, 0)
    const row = rows[next]
    if (!row) return
    row.focus({ preventScroll: true })
    row.scrollIntoView({ block: 'nearest' })
    if (key === 'Enter' && row instanceof HTMLButtonElement) row.click()
  }
}
