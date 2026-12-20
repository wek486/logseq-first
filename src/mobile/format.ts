/** 手机编辑器的格式按钮：纯文本变换，返回新正文和新的选区，便于测试。 */
export type Edit = { text: string; start: number; end: number }

const TASK = /^(TODO|DOING|DONE) /
const TASK_STATES = ['', 'TODO ', 'DOING ', 'DONE ']

/** 块开头的任务标记在 无 → TODO → DOING → DONE → 无 之间切换，与电脑端快捷键顺序一致。 */
export function cycleTask({ text, start, end }: Edit): Edit {
  const prefix = text.match(TASK)?.[0] ?? ''
  const next = TASK_STATES[(TASK_STATES.indexOf(prefix) + 1) % TASK_STATES.length]
  const shift = next.length - prefix.length
  const move = (at: number) => Math.max(next.length, at + shift)
  return { text: next + text.slice(prefix.length), start: move(start), end: move(end) }
}

/** 光标所在行的标题级别在 无 → # → ## → ### → 无 之间切换；首行的任务标记保持在最前。 */
export function cycleHeading({ text, start, end }: Edit): Edit {
  const lineStart = text.lastIndexOf('\n', start - 1) + 1
  const lead = lineStart === 0 ? text.match(TASK)?.[0] ?? '' : ''
  const at = lineStart + lead.length
  const current = text.slice(at).match(/^(#{1,6}) /)?.[0] ?? ''
  const level = current ? current.length - 1 : 0
  const next = level > 0 && level < 3 ? '#'.repeat(level + 1) + ' ' : level === 0 ? '# ' : ''
  const shift = next.length - current.length
  const move = (pos: number) => pos < at ? pos : Math.max(at + next.length, pos + shift)
  return { text: text.slice(0, at) + next + text.slice(at + current.length), start: move(start), end: move(end) }
}

function run(text: string, from: number, step: -1 | 1, char: string) {
  let count = 0
  for (let i = step < 0 ? from - 1 : from; i >= 0 && i < text.length && text[i] === char; i += step) count++
  return count
}

/** 一段标记连续出现 count 个字符时是否包含这种标记：** 要两个，* 要奇数个（* 或 ***），其他按长度。 */
function holds(count: number, marker: string) {
  if (marker === '*') return count % 2 === 1
  return count >= marker.length
}

/**
 * 用成对标记包住选区；选区两侧（或选区本身首尾）已有这种标记时去掉，再点一次即取消。
 * 没有选中文字时插入一对标记，光标停在中间。
 */
export function toggleWrap({ text, start, end }: Edit, marker: string): Edit {
  const char = marker[0]
  const outside = holds(run(text, start, -1, char), marker) && holds(run(text, end, 1, char), marker)
  if (outside && start - marker.length >= 0) {
    return {
      text: text.slice(0, start - marker.length) + text.slice(start, end) + text.slice(end + marker.length),
      start: start - marker.length, end: end - marker.length,
    }
  }
  const inner = text.slice(start, end)
  if (inner.length >= marker.length * 2 && holds(run(inner, 0, 1, char), marker) && holds(run(inner, inner.length, -1, char), marker)) {
    const body = inner.slice(marker.length, inner.length - marker.length)
    return { text: text.slice(0, start) + body + text.slice(end), start, end: start + body.length }
  }
  return {
    text: text.slice(0, start) + marker + inner + marker + text.slice(end),
    start: start + marker.length, end: end + marker.length,
  }
}

/** 页面链接：选中文字时把它变成 [[文字]]，否则插入 [[]] 并把光标放在中间，等待补全。 */
export function pageLink({ text, start, end }: Edit): Edit {
  const inner = text.slice(start, end).trim()
  const value = `[[${inner}]]`
  const cursor = start + 2 + inner.length
  return { text: text.slice(0, start) + value + text.slice(end), start: cursor, end: cursor }
}

/** 光标前若是一个尚未闭合的 [[查询，返回查询文字和它的起点，用于页面补全。 */
export function linkQuery(text: string, cursor: number): { query: string; from: number } | undefined {
  const before = text.slice(0, cursor)
  const open = before.lastIndexOf('[[')
  if (open < 0) return undefined
  const query = before.slice(open + 2)
  if (/[\[\]\n]/.test(query) || query.length > 60) return undefined
  return { query, from: open + 2 }
}

/** 选中补全项：替换 [[ 之后的查询文字，补上缺少的 ]]，光标移到链接之后。 */
export function completeLink(text: string, from: number, cursor: number, title: string): Edit {
  const rest = text.slice(cursor)
  const closed = rest.startsWith(']]')
  const value = title + (closed ? '' : ']]')
  const after = from + title.length + 2
  return { text: text.slice(0, from) + value + rest, start: after, end: after }
}
