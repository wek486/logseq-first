<script setup lang="ts">
import { defaultKeymap, history, historyKeymap, insertNewline } from '@codemirror/commands'
import { insertNewlineContinueMarkup, markdown, markdownLanguage } from '@codemirror/lang-markdown'
import { Compartment, EditorSelection, EditorState, Prec } from '@codemirror/state'
import { EditorView, keymap } from '@codemirror/view'
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { liveMarkdown } from './live-markdown'

/** 块的所见即所得编辑器：内容仍是 Markdown 原文，显示为渲染后的样式。 */
export type BlockEditorHandle = {
  blockId: number
  text(): string
  selection(): { start: number; end: number }
  focus(cursor?: number, point?: { x: number; y: number }): void
}

const props = defineProps<{ modelValue: string; blockId: number; readonly?: boolean }>()
const emit = defineEmits<{
  'update:modelValue': [value: string]
  input: []
  selection: []
  keydown: [event: KeyboardEvent]
  paste: [event: ClipboardEvent]
  blur: []
}>()

const host = ref<HTMLDivElement>()
const readOnly = new Compartment()
let view: EditorView | undefined

onMounted(() => {
  view = new EditorView({
    parent: host.value!,
    state: EditorState.create({
      doc: props.modelValue,
      extensions: [
        Prec.highest(EditorView.domEventHandlers({
          keydown(event) {
            emit('keydown', event)
            return event.defaultPrevented
          },
          paste(event) {
            emit('paste', event)
            return event.defaultPrevented
          },
          // 拖入的文件交给工作区导入为图片或视频，不要当成文本读进块里。
          drop(event) { return Boolean(event.dataTransfer?.types.includes('Files')) },
          blur() { emit('blur') },
        })),
        Prec.high(keymap.of([{
          key: 'Shift-Enter',
          run: (target) => insertNewlineContinueMarkup(target) || insertNewline(target),
        }])),
        history(),
        keymap.of([...historyKeymap, ...defaultKeymap]),
        markdown({ base: markdownLanguage, addKeymap: false }),
        liveMarkdown,
        EditorView.lineWrapping,
        readOnly.of(EditorState.readOnly.of(Boolean(props.readonly))),
        EditorView.contentAttributes.of({ 'aria-label': '编辑块', 'aria-multiline': 'true' }),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            const value = update.state.doc.toString()
            if (value !== props.modelValue) emit('update:modelValue', value)
            emit('input')
          } else if (update.selectionSet) emit('selection')
        }),
      ],
    }),
  })
})

onBeforeUnmount(() => {
  view?.destroy()
  view = undefined
})

// 外部改了草稿（Ctrl+Enter 切换任务状态、补全页面名等）时，只替换变化的部分，保留光标。
watch(() => props.modelValue, (value) => {
  if (!view) return
  const current = view.state.doc.toString()
  if (value === current) return
  let start = 0
  while (start < value.length && start < current.length && value[start] === current[start]) start++
  let end = 0
  while (end < value.length - start && end < current.length - start
    && value[value.length - 1 - end] === current[current.length - 1 - end]) end++
  view.dispatch({ changes: { from: start, to: current.length - end, insert: value.slice(start, value.length - end) } })
})

watch(() => props.readonly, (value) => {
  view?.dispatch({ effects: readOnly.reconfigure(EditorState.readOnly.of(Boolean(value))) })
})

defineExpose<BlockEditorHandle>({
  get blockId() { return props.blockId },
  text: () => view?.state.doc.toString() ?? props.modelValue,
  selection() {
    const main = view?.state.selection.main
    return { start: main?.from ?? 0, end: main?.to ?? 0 }
  },
  focus(cursor, point) {
    if (!view) return
    const length = view.state.doc.length
    const position = point ? view.posAtCoords(point) ?? cursor : cursor
    view.focus()
    const anchor = Math.min(Math.max(position ?? length, 0), length)
    view.dispatch({ selection: EditorSelection.cursor(anchor), scrollIntoView: true })
  },
})
</script>

<template>
  <div ref="host" class="block-editor" :data-block="blockId"></div>
</template>

<style>
.block-editor .cm-editor { background: transparent; color: inherit; font: inherit; }
.block-editor .cm-editor.cm-focused { outline: none; }
.block-editor .cm-scroller { font-family: inherit; line-height: inherit; overflow: visible; }
.block-editor .cm-content { padding: 0; caret-color: var(--accent); white-space: pre-wrap; }
.block-editor .cm-line { padding: var(--mt, 0px) 0 0; }
.block-editor .cm-cursor { border-left-color: var(--accent); }

.block-editor .cm-md-h { color: #edf7f8; font-weight: 700; line-height: 1.28; }
.block-editor .cm-md-h1 { font-size: 1.55em; }
.block-editor .cm-md-h2 { font-size: 1.35em; }
.block-editor .cm-md-h3 { font-size: 1.15em; }
.block-editor .cm-md-h4, .block-editor .cm-md-h5, .block-editor .cm-md-h6 { font-size: 1em; }
.block-editor .cm-md-collapsed, .block-editor .cm-md-gap, .block-editor .cm-md-fence { line-height: 0; }
.block-editor .cm-md-strong { font-weight: 700; }
.block-editor .cm-md-em { font-style: italic; }
.block-editor .cm-md-del { text-decoration: line-through; }
.block-editor .cm-md-code {
  padding: .12em .25em;
  border-radius: 4px;
  background: #133d46;
  font-family: Consolas, ui-monospace, monospace;
  font-size: .92em;
}
.block-editor .cm-md-link {
  color: var(--accent);
  text-decoration: underline;
  text-underline-offset: 3px;
  overflow-wrap: anywhere;
}
.block-editor .cm-md-bullet { display: inline-block; width: 1.45em; padding-inline-end: .45em; box-sizing: border-box;
  text-align: right; text-indent: 0; }
.block-editor .cm-md-ordered { padding-inline-end: .25em; }
.block-editor .cm-md-task { margin-inline: 0 .35em; vertical-align: middle; }
/* 引用和代码块有背景色：外边距部分（--mt）用渐变留成透明，背景只画在内容区域。 */
.block-editor .cm-md-quote {
  padding-inline: .85em;
  background:
    linear-gradient(var(--accent), var(--accent)) 0 var(--mt, 0px) / 1px 100% no-repeat,
    linear-gradient(color-mix(in srgb, var(--hover) 45%, transparent), color-mix(in srgb, var(--hover) 45%, transparent))
      0 var(--mt, 0px) / 100% 100% no-repeat;
}
.block-editor .cm-md-quote-first { padding-top: calc(var(--mt, 0px) + .25em); }
.block-editor .cm-md-quote-last { padding-bottom: .8em; }
.block-editor .cm-md-pre {
  padding-inline: 12px;
  background: linear-gradient(#133d46, #133d46) 0 var(--mt, 0px) / 100% 100% no-repeat;
  font-family: Consolas, ui-monospace, monospace;
  font-size: .92em;
}
.block-editor .cm-md-pre-first { padding-top: calc(var(--mt, 0px) + 9px); }
.block-editor .cm-md-pre-last { padding-bottom: 9px; }
.block-editor .cm-md-table { font-family: Consolas, ui-monospace, monospace; font-size: .92em; }
.block-editor .cm-md-hr { display: inline-block; width: 100%; vertical-align: middle; border-top: 1px solid var(--divider); }
</style>
