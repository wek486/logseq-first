type ExportPage = {
  page: { title: string; journal_day: string | null }
  blocks: { id: number; parent_id: number | null; position: number; content: string }[]
}
export type TransferPage = {
  title: string; journal_day: string | null; blocks: { depth: number; content: string }[]
}
export const transferFormat = 'logseq-first-notes-v1'

export function flattenPage(item: ExportPage): TransferPage {
  const parents = new Map<number | null, ExportPage['blocks']>()
  for (const block of item.blocks) {
    if (!parents.has(block.parent_id)) parents.set(block.parent_id, [])
    parents.get(block.parent_id)!.push(block)
  }
  const blocks: TransferPage['blocks'] = []
  function visit(parent: number | null, depth: number) {
    for (const block of (parents.get(parent) ?? []).sort((a, b) => a.position - b.position || a.id - b.id)) {
      blocks.push({ depth, content: block.content })
      visit(block.id, depth + 1)
    }
  }
  visit(null, 0)
  return { title: item.page.title, journal_day: item.page.journal_day, blocks }
}

export function pageMarkdown(page: TransferPage) {
  return '# ' + page.title.replace(/\n/g, ' ') + '\n\n' + page.blocks.map(({ depth, content }) => {
    const indent = '  '.repeat(depth)
    return indent + '- ' + content.replace(/\n/g, '\n' + indent + '  ')
  }).join('\n') + '\n'
}

function escapeHtml(text: string) {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
}

export function pageHtml(page: TransferPage) {
  const title = escapeHtml(page.title)
  const content = page.blocks.map(({ depth, content }) =>
    '<div style="margin-inline-start:' + Math.min(depth, 24) + 'rem">' + escapeHtml(content) + '</div>').join('\n')
  return '<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">'
    + '<title>' + title + '</title><style>body{max-width:48rem;margin:4rem auto;padding:0 1rem;font:16px/1.65 system-ui;color:#183039}'
    + 'main div{white-space:pre-wrap;overflow-wrap:anywhere;padding:.35rem 0}</style><main><h1>' + title + '</h1>' + content + '</main></html>'
}

export function downloadText(name: string, content: string, type: string) {
  const url = URL.createObjectURL(new Blob([content], { type }))
  const link = document.createElement('a')
  link.href = url
  link.download = name.replace(/[<>:"/\\|?*\u0000-\u001f]/g, '_')
  document.body.append(link)
  link.click()
  link.remove()
  setTimeout(() => URL.revokeObjectURL(url), 1000)
}
