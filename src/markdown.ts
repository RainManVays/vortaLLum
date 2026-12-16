import MarkdownIt from 'markdown-it'

// Keep model output inert, including reference-style images and links.
const parser = new MarkdownIt({ html: false, linkify: false, breaks: true })
parser.disable(['image', 'link', 'autolink'])
export function markdown(text: string) {
  return parser.render(text)
}
export async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text)
    return true
  } catch {
    const field = document.createElement('textarea')
    field.value = text
    field.style.position = 'fixed'
    field.style.opacity = '0'
    document.body.append(field)
    field.select()
    try {
      return document.execCommand('copy')
    } finally {
      field.remove()
    }
  }
}
