import { ensureSyntaxTree, syntaxTree } from '@codemirror/language'
import type { EditorState, Range } from '@codemirror/state'
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from '@codemirror/view'
import type { SyntaxNode } from '@lezer/common'
import { leadingTimestamp } from './video/timestamp'

/**
 * 编辑态的“实时预览”：文档仍是块的 Markdown 原文（保存的内容不变），
 * 但 Markdown 标记（**、#、- 、[[ ]] 等）在光标不在其所在语法元素上时被隐藏，
 * 文字按照非编辑态的样式显示。光标移进某个元素时，只把这个元素的标记露出来以便修改。
 */

class TextWidget extends WidgetType {
  constructor(readonly text: string, readonly className: string) { super() }
  eq(other: TextWidget) { return other.text === this.text && other.className === this.className }
  toDOM() {
    const span = document.createElement('span')
    span.className = this.className
    span.textContent = this.text
    return span
  }
  ignoreEvent() { return false }
}

class CheckboxWidget extends WidgetType {
  constructor(readonly checked: boolean, readonly from: number, readonly to: number) { super() }
  eq(other: CheckboxWidget) { return other.checked === this.checked && other.from === this.from }
  toDOM(view: EditorView) {
    const box = document.createElement('input')
    box.type = 'checkbox'
    box.className = 'cm-md-task'
    box.checked = this.checked
    box.addEventListener('mousedown', (event) => event.preventDefault())
    box.addEventListener('click', (event) => {
      event.preventDefault()
      if (view.state.readOnly) return
      view.dispatch({ changes: { from: this.from, to: this.to, insert: this.checked ? '[ ]' : '[x]' } })
    })
    return box
  }
  ignoreEvent() { return true }
}

class RuleWidget extends WidgetType {
  eq() { return true }
  toDOM() {
    const span = document.createElement('span')
    span.className = 'cm-md-hr'
    return span
  }
}

const hidden = Decoration.replace({})
const bullets = ['•', '◦', '▪']
const codeNodes = new Set(['InlineCode', 'FencedCode', 'CodeBlock', 'CodeText', 'CodeMark', 'URL', 'Autolink'])
const inlineStyles: Record<string, string> = {
  Emphasis: 'cm-md-em', StrongEmphasis: 'cm-md-strong', Strikethrough: 'cm-md-del', InlineCode: 'cm-md-code',
}
const inlineMarks: Record<string, string> = {
  Emphasis: 'EmphasisMark', StrongEmphasis: 'EmphasisMark', Strikethrough: 'StrikethroughMark', InlineCode: 'CodeMark',
}

function taskPrefixLength(text: string) {
  return text.match(/^(?:TODO|DOING|DONE) (?:\[#[ABC]\] )?/)?.[0].length ?? 0
}

function listDepth(node: SyntaxNode) {
  let depth = 0
  for (let parent = node.parent; parent; parent = parent.parent) {
    if (parent.name === 'BulletList' || parent.name === 'OrderedList') depth++
  }
  return depth
}

const headingScale = [1.55, 1.35, 1.15, 1, 1, 1]
/** 非编辑态里各类块元素的上下外边距（em，以正文字号计），用来在编辑态排出相同的间距。 */
function blockMargins(name: string): [number, number] {
  const heading = name.match(/^(?:ATXHeading([1-6])|SetextHeading([12]))$/)
  if (heading) {
    const scale = headingScale[Number(heading[1] ?? heading[2]) - 1]
    return [.65 * scale, .32 * scale]
  }
  if (name === 'Paragraph') return [0, .55]
  if (name === 'BulletList' || name === 'OrderedList') return [.4, .4]
  if (name === 'Blockquote' || name === 'FencedCode' || name === 'CodeBlock') return [.5, .5]
  if (name === 'HorizontalRule') return [.75, .75]
  if (name === 'Table') return [.45, .45]
  return [0, 0]
}

function build(view: EditorView): DecorationSet {
  const state: EditorState = view.state
  const doc = state.doc
  const tree = ensureSyntaxTree(state, doc.length, 200) ?? syntaxTree(state)
  const focused = view.hasFocus
  const ranges = state.selection.ranges
  const touches = (from: number, to: number) => focused && ranges.some((range) => range.from <= to && range.to >= from)
  const decorations: Range<Decoration>[] = []
  const hide = (from: number, to: number) => { if (to > from) decorations.push(hidden.range(from, to)) }
  const mark = (from: number, to: number, className: string) => {
    if (to > from) decorations.push(Decoration.mark({ class: className }).range(from, to))
  }
  const lineClasses = new Map<number, Set<string>>()
  const lineStyles = new Map<number, string>()
  const addLineClass = (line: number, className: string) => {
    const set = lineClasses.get(line) ?? new Set<string>()
    set.add(className)
    lineClasses.set(line, set)
  }
  const listLines = new Map<number, { depth: number; start: boolean }>()
  const lineScale = new Map<number, number>()
  const spaceAbove = new Map<number, number>()
  const addSpace = (map: Map<number, number>, line: number, size: number) => map.set(line, Math.max(map.get(line) ?? 0, size))

  // 任务前缀（TODO / DOING / DONE 和优先级）在编辑区外由复选框显示，和非编辑态一致。
  const prefix = taskPrefixLength(doc.sliceString(0, Math.min(doc.length, 16)))
  if (prefix && !touches(0, prefix)) hide(0, prefix)
  // 视频时间点笔记开头的 [mm:ss]
  const stamp = leadingTimestamp(doc.sliceString(prefix, Math.min(doc.length, prefix + 40)))
  if (stamp) mark(prefix, prefix + stamp.markup.length, 'video-timestamp')

  tree.iterate({
    enter: (ref) => {
      const node = ref.node
      const name = ref.name
      if (/^ATXHeading[1-6]$/.test(name) || /^SetextHeading[12]$/.test(name)) {
        const level = name.endsWith('1') ? 1 : Number(name.slice(-1))
        const first = doc.lineAt(ref.from).number
        const last = doc.lineAt(ref.to).number
        for (let line = first; line <= last; line++) {
          addLineClass(line, `cm-md-h cm-md-h${level}`)
          lineScale.set(line, headingScale[level - 1])
        }
        const shown = touches(ref.from, ref.to)
        for (let child = node.firstChild; child; child = child.nextSibling) {
          if (child.name !== 'HeaderMark' || shown) continue
          if (name.startsWith('Setext')) {
            hide(doc.lineAt(child.from).from, child.to)
            addLineClass(doc.lineAt(child.from).number, 'cm-md-collapsed')
          } else if (child.from === ref.from) {
            hide(child.from, doc.sliceString(child.to, child.to + 1) === ' ' ? child.to + 1 : child.to)
          } else hide(doc.sliceString(child.from - 1, child.from) === ' ' ? child.from - 1 : child.from, child.to)
        }
        return
      }
      if (name in inlineStyles) {
        mark(ref.from, ref.to, inlineStyles[name])
        if (!touches(ref.from, ref.to)) {
          for (let child = node.firstChild; child; child = child.nextSibling) {
            if (child.name === inlineMarks[name]) hide(child.from, child.to)
          }
        }
        return name !== 'InlineCode'
      }
      if (name === 'Link') {
        const marks: SyntaxNode[] = []
        for (let child = node.firstChild; child; child = child.nextSibling) if (child.name === 'LinkMark') marks.push(child)
        const wiki = doc.sliceString(ref.from - 1, ref.from) === '[' || doc.sliceString(ref.from + 1, ref.from + 2) === '['
        if (!wiki && marks.length >= 4 && doc.sliceString(ref.from, ref.from + 1) === '[') {
          mark(marks[0].to, marks[1].from, 'cm-md-link')
          if (!touches(ref.from, ref.to)) {
            hide(ref.from, marks[0].to)
            hide(marks[1].from, ref.to)
          }
        }
        return false
      }
      if (name === 'URL' && node.parent?.name !== 'Link') {
        mark(ref.from, ref.to, 'cm-md-link')
        return false
      }
      if (name === 'Autolink') {
        mark(ref.from, ref.to, 'cm-md-link')
        if (!touches(ref.from, ref.to)) { hide(ref.from, ref.from + 1); hide(ref.to - 1, ref.to) }
        return false
      }
      if (name === 'Escape') {
        if (!touches(ref.from, ref.to)) hide(ref.from, ref.from + 1)
        return false
      }
      if (name === 'ListItem') {
        const depth = listDepth(node)
        const first = doc.lineAt(ref.from).number
        const last = doc.lineAt(ref.to).number
        for (let line = first; line <= last; line++) listLines.set(line, { depth, start: line === first })
        return
      }
      if ((name === 'BulletList' || name === 'OrderedList') && listDepth(node) > 0) {
        // 嵌套列表在非编辑态有 .4em 的上下外边距；位于外层列表末尾时和外层的外边距合并。
        const first = doc.lineAt(ref.from).number
        const last = doc.lineAt(ref.to).number
        let outer: SyntaxNode = node
        while (outer.parent && outer.parent.name !== 'Document') outer = outer.parent
        addSpace(spaceAbove, first, .4)
        if (last < doc.lineAt(outer.to).number) addSpace(spaceAbove, last + 1, .4)
        return
      }
      if (name === 'ListMark') {
        const line = doc.lineAt(ref.from)
        const end = doc.sliceString(ref.to, ref.to + 1) === ' ' ? ref.to + 1 : ref.to
        if (touches(line.from, end)) return false
        const ordered = node.parent?.parent?.name === 'OrderedList'
        const depth = node.parent ? listDepth(node.parent) : 1
        const text = ordered ? doc.sliceString(ref.from, ref.to) : bullets[(depth - 1) % bullets.length]
        const className = ordered ? 'cm-md-bullet cm-md-ordered' : 'cm-md-bullet'
        decorations.push(Decoration.replace({ widget: new TextWidget(text, className) }).range(ref.from, end))
        return false
      }
      if (name === 'TaskMarker') {
        if (!touches(ref.from, ref.to)) {
          const checked = /x/i.test(doc.sliceString(ref.from, ref.to))
          decorations.push(Decoration.replace({ widget: new CheckboxWidget(checked, ref.from, ref.to) }).range(ref.from, ref.to))
        }
        return false
      }
      if (name === 'Blockquote') {
        const first = doc.lineAt(ref.from).number
        const last = doc.lineAt(ref.to).number
        for (let line = first; line <= last; line++) addLineClass(line, 'cm-md-quote')
        addLineClass(first, 'cm-md-quote-first')
        addLineClass(last, 'cm-md-quote-last')
        return
      }
      if (name === 'QuoteMark') {
        const end = doc.sliceString(ref.to, ref.to + 1) === ' ' ? ref.to + 1 : ref.to
        const line = doc.lineAt(ref.from)
        if (!touches(line.from, end)) hide(ref.from, end)
        return false
      }
      if (name === 'FencedCode' || name === 'CodeBlock') {
        const first = doc.lineAt(ref.from).number
        const last = doc.lineAt(ref.to).number
        const shown = touches(ref.from, ref.to)
        for (let line = first; line <= last; line++) addLineClass(line, 'cm-md-pre')
        addLineClass(first, 'cm-md-pre-first')
        addLineClass(last, 'cm-md-pre-last')
        if (name === 'FencedCode' && !shown) {
          for (const line of new Set([first, last])) {
            const info = doc.line(line)
            if (/^\s*(?:```|~~~)/.test(info.text)) {
              hide(info.from, info.to)
              addLineClass(line, 'cm-md-fence')
            }
          }
        }
        return false
      }
      if (name === 'HorizontalRule') {
        if (!touches(ref.from, ref.to)) decorations.push(Decoration.replace({ widget: new RuleWidget() }).range(ref.from, ref.to))
        return false
      }
      if (name === 'Table') {
        const first = doc.lineAt(ref.from).number
        const last = doc.lineAt(ref.to).number
        for (let line = first; line <= last; line++) addLineClass(line, 'cm-md-table')
        return false
      }
    },
  })

  // 页面链接 [[页面]]、标签 #标签、块引用 ((id))：和非编辑态的显示方式一致。
  const text = doc.toString()
  const pattern = /#?\[\[([^\[\]\r\n]+)\]\]|(?<![\p{L}\p{M}\p{N}_/#])#([\p{L}\p{M}\p{N}_-]+)|\(\((\d+)\)\)/gu
  for (const match of text.matchAll(pattern)) {
    const from = match.index
    const to = from + match[0].length
    const inner = tree.resolveInner(from, 1)
    let code = false
    for (let node: SyntaxNode | null = inner; node; node = node.parent) if (codeNodes.has(node.name)) code = true
    if (code) continue
    const shown = touches(from, to)
    if (match[3]) {
      if (shown) mark(from, to, 'inline-link')
      else decorations.push(Decoration.replace({ widget: new TextWidget('块引用 ' + match[3], 'inline-link') }).range(from, to))
    } else if (match[1]) {
      const tag = match[0].startsWith('#')
      const open = tag ? 3 : 2
      mark(from, to, tag ? 'inline-link' : 'inline-link page-reference')
      if (!shown) {
        if (tag) decorations.push(Decoration.replace({ widget: new TextWidget('#', 'inline-link') }).range(from, from + open))
        else decorations.push(Decoration.replace({ widget: new TextWidget('{', 'inline-link page-reference') }).range(from, from + open))
        if (tag) hide(to - 2, to)
        else decorations.push(Decoration.replace({ widget: new TextWidget('}', 'inline-link page-reference') }).range(to - 2, to))
      }
    } else mark(from, to, 'inline-link')
  }

  // 列表缩进：隐藏源码里的缩进空格，用悬挂缩进排版，和非编辑态的 ul/ol 对齐。
  for (const [number, { depth, start }] of listLines) {
    const line = doc.line(number)
    const indent = line.text.match(/^[ \t]+/)?.[0].length ?? 0
    if (indent && !touches(line.from, line.from + indent)) hide(line.from, line.from + indent)
    lineStyles.set(number, `padding-inline-start: calc(${depth} * 1.45em)` + (start ? '; text-indent: -1.45em' : ''))
    addLineClass(number, 'cm-md-li')
  }

  // 块元素之间的间距：和非编辑态的外边距一致（相邻外边距取较大值，首尾为 0）。
  const blocks: SyntaxNode[] = []
  for (let child = tree.topNode.firstChild; child; child = child.nextSibling) {
    if (!/^(?:Comment|LinkReference)/.test(child.name)) blocks.push(child)
  }
  for (let index = 1; index < blocks.length; index++) {
    const gap = Math.max(blockMargins(blocks[index - 1].name)[1], blockMargins(blocks[index].name)[0])
    addSpace(spaceAbove, doc.lineAt(blocks[index].from).number, gap)
  }
  // 空行在非编辑态不占位置（间距已经由上面的外边距给出）；光标所在的空行恢复正常高度。
  for (let number = 1; number <= doc.lines; number++) {
    const line = doc.line(number)
    if (!line.text.trim() && doc.lines > 1 && !touches(line.from, line.to) && !lineClasses.get(number)?.has('cm-md-pre')) {
      addLineClass(number, 'cm-md-gap')
    }
  }
  for (const [number, size] of spaceAbove) {
    if (number > doc.lines || !size) continue
    const scale = lineScale.get(number) ?? 1
    lineStyles.set(number, [lineStyles.get(number), `--mt: ${(size / scale).toFixed(3)}em`].filter(Boolean).join('; '))
  }

  const numbers = new Set([...lineClasses.keys(), ...lineStyles.keys()])
  for (const number of numbers) {
    const attributes: Record<string, string> = {}
    const classes = lineClasses.get(number)
    if (classes) attributes.class = [...classes].join(' ')
    const style = lineStyles.get(number)
    if (style) attributes.style = style
    decorations.push(Decoration.line({ attributes }).range(doc.line(number).from))
  }
  return Decoration.set(decorations, true)
}

export const liveMarkdown = ViewPlugin.fromClass(class {
  decorations: DecorationSet
  constructor(view: EditorView) { this.decorations = build(view) }
  update(update: ViewUpdate) {
    if (update.docChanged || update.selectionSet || update.focusChanged || update.viewportChanged) {
      this.decorations = build(update.view)
    }
  }
}, { decorations: (plugin) => plugin.decorations })
