<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { localDay } from '../command/journal-date'
import MobileTasks from './MobileTasks.vue'
import MobileReview from './MobileReview.vue'
import MobileSearch from './MobileSearch.vue'
import MobileData from './MobileData.vue'
import MobileStudy from './MobileStudy.vue'
import MobileAi from './MobileAi.vue'
import MobileImage from './MobileImage.vue'
import MobileVideo from './MobileVideo.vue'
import MobileBlock from './MobileBlock.vue'
import { imagePaths, videoPaths, videoMarkup, forgetMissingImages } from './images'
import { completeLink, cycleHeading, cycleTask, linkQuery, pageLink, toggleWrap, type Edit } from './format'
import { native, openExternal } from './native'
import { configureSync, schedule, pause, syncNow, syncState } from './sync'
import { refreshReminders, takeTarget } from './reminders'
import './mobile.css'

interface Page { id: number; title: string; journal_day: string | null }
interface Block { id: number; parent_id: number | null; collapsed: boolean; content: string }
interface Note { page: Page; blocks: Block[] }
interface Reference { block_id: number; page_id: number; title: string; content: string }
const tabs = [
  ['日记', 'M4 5a2 2 0 012-2h14v18H6a2 2 0 01-2-2zm0 14a2 2 0 012-2h14M9 8h6'],
  ['查找', 'M17 10a7 7 0 11-14 0 7 7 0 0114 0zm-2 5 6 6'],
  ['任务', 'M20 12v7a2 2 0 01-2 2H5a2 2 0 01-2-2V6a2 2 0 012-2h9M8 11l4 4 9-11'],
  ['复习', 'M3 11a9 9 0 119 10 9 9 0 01-7-3M3 5v6h6m3-4v6l4 2'],
  ['学习', 'M3 6a2 2 0 012-2h14a2 2 0 012 2v10a2 2 0 01-2 2H5a2 2 0 01-2-2zm7 3v4.5l4-2.25zM8 21h8'],
  ['数据管理', 'M4 6a8 3 0 1016 0a8 3 0 10-16 0v12a8 3 0 0016 0V6M4 12a8 3 0 0016 0'],
]
const managing = ref(false)
const study = ref<InstanceType<typeof MobileStudy>>()
const assistant = ref<InstanceType<typeof MobileAi>>()
const aiOpen = ref(false)
function aiInserted(blockId: number) {
  aiOpen.value = false
  if (note.value) void open(note.value.page.id, blockId)
}
const tab = ref(0)
const query = ref('')
const note = ref<Note>()
const main = ref<HTMLElement>()
const error = ref('')
const busy = ref(false)
const selected = ref<Block>()
const target = ref<number>()
const confirmDelete = ref(false)
const folded = ref(new Set<number>())
const draft = ref('')
const editor = ref<HTMLTextAreaElement>()
const composing = ref(false)
const graph = ref<number>()
const saving = ref(false)
const storageError = ref(false)
const recovered = ref<string>()
const picking = ref(false)
const imageVersion = ref(0)
const notice = ref('')
/** 经页面链接打开的页面路径，返回时逐级退回。 */
const trail = ref<{ id: number; title: string }[]>([])
const cursor = ref(0)
const choices = ref<Page[]>()
/** 链接到当前页的其他块，按所在页面分组显示在页尾。 */
const refs = ref<Reference[]>([])
const refGroups = computed(() => {
  const groups = new Map<number, { page_id: number; title: string; items: Reference[] }>()
  for (const r of refs.value) {
    if (r.page_id === note.value?.page.id) continue
    if (!groups.has(r.page_id)) groups.set(r.page_id, { page_id: r.page_id, title: pageLabel(r.title), items: [] })
    groups.get(r.page_id)!.items.push(r)
  }
  return [...groups.values()]
})
const refCount = computed(() => refGroups.value.reduce((n, g) => n + g.items.length, 0))
function pageLabel(title: string) {
  const day = /^\d{4}-\d{2}-\d{2}$/.test(title) && new Date(title + 'T12:00:00')
  return day && !isNaN(day.getTime()) ? `${day.getMonth() + 1} 月 ${day.getDate()} 日` : title
}
async function loadRefs(pageId: number) {
  const list = await invoke<Reference[]>('list_backlinks', { pageId }).catch(() => [])
  if (note.value?.page.id === pageId) refs.value = list
}
const journal = computed(() => note.value?.page.journal_day)
const date = computed(() => new Date((journal.value || localDay()) + 'T12:00:00'))
const week = computed(() => Array.from({ length: 7 }, (_, i) => {
  const d = new Date(date.value)
  d.setDate(d.getDate() - (d.getDay() + 6) % 7 + i)
  return { day: localDay(d), number: d.getDate(), label: '一二三四五六日'[i] }
}))
const rows = computed(() => {
  const children = new Map<number | null, Block[]>()
  for (const b of note.value?.blocks ?? []) {
    if (!children.has(b.parent_id)) children.set(b.parent_id, [])
    children.get(b.parent_id)!.push(b)
  }
  const result: { block: Block; depth: number; branch: boolean; first: boolean }[] = []
  function visit(parent: number | null, depth: number) {
    children.get(parent)?.forEach((block, i) => {
      result.push({ block, depth, branch: children.has(block.id), first: !i })
      if (!folded.value.has(block.id)) visit(block.id, depth + 1)
    })
  }
  visit(null, 0)
  return result
})
const current = computed(() => rows.value.find(r => r.block.id === selected.value?.id))
function draftKey(b: Block) {
  return ['mobile-draft', graph.value, note.value!.page.id, b.id].join(':')
}
function cache(b: Block) {
  try {
    if (draft.value === b.content && !saving.value) localStorage.removeItem(draftKey(b))
    else localStorage.setItem(draftKey(b), draft.value)
    storageError.value = false
  } catch { storageError.value = true }
}
let timer: ReturnType<typeof setTimeout>
let pending: Promise<void> | undefined
async function flush() {
  clearTimeout(timer)
  if (pending) return pending
  const b = selected.value
  if (!b || recovered.value !== undefined || draft.value === b.content) return
  saving.value = true
  pending = (async () => {
    while (b.content !== draft.value) {
      const content = draft.value
      try {
        await invoke('update_block', { id: b.id, content, collapsed: b.collapsed, day: localDay(), base: b.content })
      } catch (e) {
        if (!String(e).includes('EDIT_CONFLICT')) throw e
        await keepConflict(b, content)
        draft.value = b.content = content
        return
      }
      b.content = content
    }
    schedule(20_000)
  })()
  try { await pending }
  finally {
    pending = undefined
    saving.value = false
    cache(b)
  }
}
/** 同步改写了正在编辑的块：保留同步内容，本机输入另存为下一块。 */
async function keepConflict(b: Block, content: string) {
  const pageId = note.value!.page.id
  const created = await invoke<Block>('create_block', { pageId, afterId: b.id, parentId: null })
  await invoke('update_block', { id: created.id, content, collapsed: false, day: localDay() })
  try { localStorage.removeItem(draftKey(b)) } catch { storageError.value = true }
  selected.value = undefined
  await reload()
  notice.value = '这一块已在电脑上修改，你的输入已另存为下一块，请核对。'
}
async function reload() {
  if (!note.value) return
  const loaded = await invoke<Note>('load_page', { pageId: note.value.page.id })
  if (note.value?.page.id === loaded.page.id && !selected.value) note.value = loaded
  await loadRefs(loaded.page.id)
}
function cursorAt() {
  const el = editor.value
  return el ? el.selectionEnd ?? draft.value.length : draft.value.length
}
/** 拍照、录像或从相册选一张图片或一段视频，插到光标处。视频用和电脑端相同的视频块写法。 */
function insertMedia(action: 'take-photo' | 'record-video' | 'pick-media') {
  picking.value = false
  const at = cursorAt()
  return run(async () => {
    const kind = await native(action)
    if (kind === 'cancel') return
    if (kind === 'video') notice.value = '正在保存视频…'
    const markup = kind === 'video'
      ? videoMarkup(await invoke<string>('import_picked_video', { graphId: graph.value }).finally(() => { notice.value = '' }))
      : `![](${await invoke<string>('import_picked_image', { graphId: graph.value })})`
    const before = draft.value.slice(0, at)
    const after = draft.value.slice(at)
    const inserted = (before && !before.endsWith('\n') ? '\n' : '') + markup + (after && !after.startsWith('\n') ? '\n' : '')
    draft.value = before + inserted + after
    await nextTick()
    input()
    await flush()
  })
}
/** 格式按钮改写正文后保持键盘和选区，照常进入自动保存。 */
function format(change: (edit: Edit) => Edit) {
  const el = editor.value
  if (!el || busy.value || recovered.value !== undefined) return
  const next = change({ text: draft.value, start: el.selectionStart, end: el.selectionEnd })
  composing.value = false
  draft.value = el.value = next.text
  el.focus()
  el.setSelectionRange(next.start, next.end)
  cursor.value = next.end
  input()
}
const asking = computed(() => selected.value && recovered.value === undefined ? linkQuery(draft.value, cursor.value) : undefined)
const suggestions = computed(() => {
  const ask = asking.value
  if (!ask || !choices.value) return []
  const q = ask.query.trim().toLowerCase()
  const own = note.value?.page.id
  const hits = choices.value.filter(p => p.id !== own && (!q || p.title.toLowerCase().includes(q)))
  hits.sort((a, b) => Number(!a.title.toLowerCase().startsWith(q)) - Number(!b.title.toLowerCase().startsWith(q)))
  return hits.slice(0, 8)
})
const exact = computed(() => !!asking.value && choices.value?.some(p => p.title.toLowerCase() === asking.value!.query.trim().toLowerCase()))
watch(asking, ask => {
  if (ask && !choices.value) invoke<Page[]>('list_page_choices').then(list => { choices.value = list }).catch(() => { choices.value = [] })
})
function choose(title: string) {
  const ask = asking.value
  if (!ask || !title.trim()) return
  format(edit => completeLink(edit.text, ask.from, edit.end, title.trim()))
}
function trackCursor() {
  const el = editor.value
  if (el && document.activeElement === el) cursor.value = el.selectionEnd
}
function remember() {
  const page = note.value?.page
  if (!page || trail.value[trail.value.length - 1]?.id === page.id) return
  trail.value.push({ id: page.id, title: pageLabel(page.journal_day ?? page.title) })
}
function openTitle(title: string) {
  return run(async () => {
    const page = await invoke<Page>('open_page', { title })
    if (page.id === note.value?.page.id) return
    remember()
    await show(page.id)
  })
}
function openReference(id: number) {
  return run(async () => {
    const pageId = await invoke<number | null>('find_block_page', { id })
    if (pageId === null) throw new Error('引用的块不存在或所在页面已移入回收站')
    if (pageId !== note.value?.page.id) remember()
    await show(pageId, id)
  })
}
function openLink(url: string) {
  openExternal(url).catch(e => { error.value = String(e) })
}
function follow(pageId: number, blockId?: number) {
  return run(async () => {
    if (pageId !== note.value?.page.id) remember()
    await show(pageId, blockId)
  })
}
function toggleRef(r: Reference) {
  return run(async () => {
    const done = r.content.startsWith('DONE ')
    const [updated] = await invoke<Block[]>('set_blocks_marker', { blockIds: [r.block_id], marker: done ? 'TODO' : 'DONE' })
    if (updated) r.content = updated.content
    schedule(20_000)
  })
}
function goBack() {
  const last = trail.value.pop()
  if (last) void run(() => show(last.id))
}
function toggleTask(b: Block) {
  return run(async () => {
    const done = b.content.startsWith('DONE ')
    const [updated] = await invoke<Block[]>('set_blocks_marker', { blockIds: [b.id], marker: done ? 'TODO' : 'DONE' })
    if (updated) b.content = updated.content
    schedule(20_000)
  })
}
function save() {
  flush().catch(e => { error.value = '保存失败 · ' + e })
}
function resize() {
  const el = editor.value
  if (!el) return
  el.style.height = 'auto'
  el.style.height = el.scrollHeight + 'px'
}
function input() {
  cache(selected.value!)
  resize()
  trackCursor()
  clearTimeout(timer)
  if (!composing.value) timer = setTimeout(save, 450)
}
async function run(action?: () => Promise<void> | void) {
  if (busy.value || recovered.value !== undefined) return
  busy.value = true
  error.value = ''
  notice.value = ''
  confirmDelete.value = false
  try {
    await flush()
    await action?.()
  } catch (e) { error.value = String(e) }
  finally {
    busy.value = false
    // 保存、勾选、删除都可能改动任务，提醒随之重排。
    refreshReminders()
  }
}
/** 点开了任务提醒通知：打开任务所在页并定位到任务。 */
async function openTarget() {
  const t = await takeTarget()
  if (!t) return
  for (let i = 0; i < 50 && (busy.value || managing.value); i++) await new Promise(r => setTimeout(r, 100))
  aiOpen.value = false
  // 桌面小组件的「＋」：打开今天的日记并新建一条记录。
  if (t === 'capture') {
    if (selected.value) await run(finish)
    await day()
    return add()
  }
  await open(t.page, t.block)
}
function finish() {
  selected.value = undefined
  composing.value = false
}
function retry() {
  if (selected.value) return run()
  if (!note.value && !tab.value) return day()
  error.value = ''
}
async function locate(id: number) {
  await nextTick()
  const center = () => document.getElementById('row-' + id)?.scrollIntoView({ block: 'center' })
  center()
  // 上方的图片和视频随后才知道高度，会把目标块挤出屏幕；加载完成时重新对准，用户开始滑动后不再干预。
  const el = main.value
  if (!el) return
  const media = (e: Event) => { if (e.target instanceof HTMLImageElement || e.target instanceof HTMLVideoElement) center() }
  const stop = () => {
    el.removeEventListener('load', media, true)
    el.removeEventListener('loadedmetadata', media, true)
    el.removeEventListener('touchstart', stop)
  }
  el.addEventListener('load', media, true)
  el.addEventListener('loadedmetadata', media, true)
  el.addEventListener('touchstart', stop, { passive: true })
  setTimeout(stop, 4000)
}
async function edit(b: Block) {
  selected.value = b
  target.value = undefined
  draft.value = b.content
  try {
    const backup = localStorage.getItem(draftKey(b))
    if (backup !== null && backup !== b.content) recovered.value = backup
  } catch { storageError.value = true }
  await nextTick()
  resize()
  // Opening the software keyboard requires an editable field at focus time.
  if (recovered.value === undefined && editor.value) {
    editor.value.readOnly = false
    editor.value.focus()
  }
  await locate(b.id)
}
async function restore(use: boolean) {
  if (use) draft.value = recovered.value!
  recovered.value = undefined
  await nextTick()
  input()
  editor.value?.focus()
}
async function show(pageId: number, blockId?: number) {
  const loaded = await invoke<Note>('load_page', { pageId })
  finish()
  note.value = loaded
  refs.value = []
  void loadRefs(pageId)
  target.value = blockId
  folded.value = new Set(loaded.blocks.filter(b => b.collapsed).map(b => b.id))
  let parent = loaded.blocks.find(b => b.id === blockId)?.parent_id
  while (parent) {
    folded.value.delete(parent)
    parent = loaded.blocks.find(b => b.id === parent)?.parent_id
  }
  main.value?.scrollTo(0, 0)
  if (blockId) await locate(blockId)
  else {
    try {
      const backup = note.value.blocks.find(b => {
        const value = localStorage.getItem(draftKey(b))
        return value !== null && value !== b.content
      })
      if (backup) {
        folded.value.clear()
        await edit(backup)
      }
    } catch { storageError.value = true }
  }
}
function day(value = localDay()) {
  if (!value) return
  trail.value = []
  return run(async () => {
    graph.value ??= (await invoke<{ active_id: number }>('list_workspace_graphs')).active_id
    const page = await invoke<Page>('get_or_create_journal', { day: value })
    await show(page.id)
    tab.value = 0
  })
}
function navigate(index: number) {
  if (managing.value) return
  if (!index) return day()
  trail.value = []
  return run(async () => {
    finish()
    note.value = undefined
    tab.value = index
    main.value?.scrollTo(0, 0)
  })
}
function open(id: number, blockId?: number) { return run(() => show(id, blockId)) }
function create(title: string) {
  return run(async () => {
    const page = await invoke<Page>('open_page', { title })
    await show(page.id)
  })
}
function add(afterId: number | null = null) {
  return run(async () => {
    const blocks = note.value!.blocks
    const last = blocks.filter(b => b.parent_id === null).pop()
    if (afterId === null && last && !last.content && !blocks.some(b => b.parent_id === last.id)) return edit(last)
    const b = await invoke<Block>('create_block', { pageId: note.value!.page.id, afterId, parentId: null })
    blocks.splice(afterId === null ? blocks.length : blocks.findIndex(x => x.id === afterId) + 1, 0, b)
    await edit(blocks.find(x => x.id === b.id)!)
  })
}
function move(direction: string) {
  return run(async () => {
    const id = selected.value!.id
    note.value!.blocks = await invoke<Block[]>('move_block', { id, direction })
    const b = note.value!.blocks.find(x => x.id === id)!
    if (b.parent_id) folded.value.delete(b.parent_id)
    await edit(b)
  })
}
function remove() {
  return run(async () => {
    const pageId = note.value!.page.id
    const ids = [selected.value!.id]
    await invoke('delete_block_subtrees', { pageId, ids })
    finish()
    const removed = new Set(ids)
    for (const { block } of rows.value) {
      if (block.parent_id && removed.has(block.parent_id)) removed.add(block.id)
    }
    note.value!.blocks = note.value!.blocks.filter(b => !removed.has(b.id))
    await show(pageId)
  })
}
function toggle(id: number) {
  return run(async () => {
    finish()
    if (folded.value.has(id)) folded.value.delete(id)
    else folded.value.add(id)
  })
}
function visibility() {
  if (document.hidden) {
    save()
    pause()
    return
  }
  if (tab.value === 0 && journal.value === today && today !== localDay() && !selected.value) void day()
  today = localDay()
  schedule(1500)
  refreshReminders(300)
  void openTarget()
}
function back(event: Event) {
  if (!aiOpen.value && !busy.value && !selected.value && !tab.value && !trail.value.length && journal.value === localDay()) return
  event.preventDefault()
  if (aiOpen.value) return assistant.value?.back()
  if (busy.value || managing.value || recovered.value !== undefined) return
  if (confirmDelete.value) confirmDelete.value = false
  else if (picking.value) picking.value = false
  else if (selected.value) void run(finish)
  else if (tab.value === 4 && !note.value && study.value?.back()) return
  else if (trail.value.length) goBack()
  else if (tab.value && note.value) void navigate(tab.value)
  else if (tab.value === 1 && query.value) query.value = ''
  else void day()
}
let today = localDay()
configureSync({
  graph: () => graph.value,
  ready: () => !selected.value && !busy.value && !managing.value && recovered.value === undefined && !picking.value,
  changed: () => {
    forgetMissingImages()
    imageVersion.value++
    refreshReminders()
    if (!selected.value) void reload().catch(e => { error.value = String(e) })
  },
})
function syncTap() {
  if (syncState.state === 'syncing') return
  if (syncState.state === 'paused' || syncState.state === 'none') return navigate(5)
  void syncNow().catch(e => { error.value = String(e) })
}
const syncLabel = computed(() => {
  const s = syncState
  if (s.state === 'syncing') return s.message || '同步中…'
  if (s.state === 'paused') return '自动同步已暂停：图谱不一致，点按处理'
  if (s.state === 'offline') return '「' + s.device + '」暂不在线，稍后自动重试 · 点按立即同步'
  if (s.state === 'error') return '同步失败，点按重试 · ' + s.message
  if (s.state === 'ok') return '已与「' + s.device + '」同步 ' + new Date(s.last).toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit' })
  return ''
})
onMounted(() => {
  void day()?.then(() => schedule(1500)).then(openTarget)
  refreshReminders(500)
  window.addEventListener('task-target', openTarget)
  window.addEventListener('mobile-back', back)
  window.addEventListener('pagehide', save)
  document.addEventListener('visibilitychange', visibility)
  document.addEventListener('selectionchange', trackCursor)
})
onUnmounted(() => {
  window.removeEventListener('mobile-back', back)
  window.removeEventListener('task-target', openTarget)
  window.removeEventListener('pagehide', save)
  document.removeEventListener('visibilitychange', visibility)
  document.removeEventListener('selectionchange', trackCursor)
  pause()
  save()
})
</script>

<template>
  <div class="mobile-app">
    <div v-if="error" class="notice" role="alert">{{ error }}
      <button @click="retry">{{ selected || (!note && !tab) ? '重试' : '关闭' }}</button>
    </div>
    <div v-if="storageError" class="notice">本地草稿不可用，请保存后再离开。</div>
    <div v-if="notice" class="notice info" role="status">{{ notice }} <button @click="notice = ''">关闭</button></div>
    <main ref="main">
      <template v-if="note">
        <button v-if="trail.length" class="back" @click="goBack">‹ 返回「{{ trail[trail.length - 1].title }}」</button>
        <button v-else-if="tab" class="back" @click="navigate(tab)">‹ 返回{{ tabs[tab][0] }}</button>
        <template v-if="journal">
          <div class="date-head">
            <label>
              {{ date.getFullYear() }} 年 {{ date.getMonth()+1 }} 月 ﹀
              <input type="date" aria-label="选择日期" :value="journal" @change="day(($event.target as HTMLInputElement).value)" />
            </label>
            <button @click="day()">今天</button>
          </div>
          <div class="week">
            <button v-for="d in week" :key="d.day" :aria-pressed="d.day === journal" :aria-label="d.day" @click="day(d.day)">
              {{ d.label }}<strong>{{ d.number }}</strong>
            </button>
          </div>
          <h1>{{ date.getMonth()+1 }} 月 {{ date.getDate() }} 日 <small>星期{{ '日一二三四五六'[date.getDay()] }}</small></h1>
        </template>
        <h1 v-else>{{ note.page.title }}</h1>
        <div class="page-tools">
          <button class="capture" @click="add()">＋ 快速记录</button>
          <button v-if="!selected" class="ai-open" :disabled="busy" aria-label="AI 助手" @click="aiOpen = true">
            <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round">
              <path d="M12 3l1.8 4.7L18.5 9.5l-4.7 1.8L12 16l-1.8-4.7L5.5 9.5l4.7-1.8zM18.5 15l.8 2 2 .8-2 .8-.8 2-.8-2-2-.8 2-.8z" />
            </svg>AI
          </button>
        </div>
        <div v-for="{block:b, depth, branch} in rows" :key="b.id" :id="'row-'+b.id"
          class="entry" :class="{ marked:target===b.id, active:selected?.id===b.id }" :style="{marginLeft:Math.min(depth,6)*14+'px'}">
          <button v-if="branch" class="bullet" :aria-label="folded.has(b.id)?'展开':'收起'" @click="toggle(b.id)">{{ folded.has(b.id) ? '▸' : '▾' }}</button>
          <span v-else class="bullet">•</span>
          <div v-if="selected?.id===b.id" class="editing">
            <textarea :ref="el => editor = el as HTMLTextAreaElement" :value="draft"
              rows="2" placeholder="写点什么…" aria-label="编辑记录" :readonly="busy || recovered !== undefined"
              @compositionstart="composing = true" @compositionend="composing = false; input()"
              @input="draft = ($event.target as HTMLTextAreaElement).value; input()" @keydown.ctrl.enter.prevent="run(finish)" />
            <div v-if="imagePaths(draft).length" class="images">
              <MobileImage v-for="path in imagePaths(draft)" :key="path" :path="path" :version="imageVersion" />
            </div>
            <div v-if="videoPaths(draft).length" class="videos">
              <MobileVideo v-for="path in videoPaths(draft)" :key="path" :path="path" :version="imageVersion" :graph="graph" />
            </div>
          </div>
          <div v-else class="view">
            <MobileBlock :id="b.id" :content="b.content" :version="imageVersion" :graph="graph"
              @edit="run(() => edit(b))" @toggle="toggleTask(b)" @page="openTitle" @block="openReference" @link="openLink" />
          </div>
        </div>
        <section v-if="refCount" class="refs" aria-label="引用本页的块">
          <h2>{{ refCount }} 处引用</h2>
          <div v-for="g in refGroups" :key="g.page_id" class="ref-group">
            <button class="ref-page" @click="follow(g.page_id)">{{ g.title }}</button>
            <div v-for="r in g.items" :key="r.block_id" class="entry">
              <span class="bullet">•</span>
              <div class="view">
                <MobileBlock :id="r.block_id" :content="r.content" :version="imageVersion" :graph="graph"
                  @edit="follow(r.page_id, r.block_id)" @toggle="toggleRef(r)" @page="openTitle" @block="openReference" @link="openLink" />
              </div>
            </div>
          </div>
        </section>
      </template>
      <MobileSearch v-else-if="tab===1" v-model="query" @open="open" @create="create" />
      <MobileTasks v-else-if="tab===2" @open="open" />
      <MobileReview v-else-if="tab===3" @open="open" />
      <MobileStudy v-else-if="tab===4" ref="study" :graph="graph" :version="imageVersion" @open="open" />
      <MobileData v-else-if="tab===5" @busy="managing = $event" />
      <p v-else-if="busy">正在打开日记…</p>
    </main>
    <MobileAi v-if="aiOpen && note" ref="assistant" :page-id="note.page.id" :title="note.page.title"
      @close="aiOpen = false" @inserted="aiInserted" />
    <footer v-if="selected">
      <template v-if="recovered !== undefined">
        <div class="backup">发现未保存草稿<br />{{ recovered || '（空白）' }}</div>
        <div class="tools"><button @click="restore(false)">保留原文</button><button class="primary" @click="restore(true)">恢复草稿</button></div>
      </template>
      <div class="tools" v-else-if="confirmDelete">
        <span>删除此块{{ current?.branch ? '及全部子块' : '' }}？</span>
        <button @click="confirmDelete=false">取消</button><button class="danger" @click="remove">确认删除</button>
      </div>
      <div class="tools" v-else-if="picking">
        <button @click="insertMedia('take-photo')">拍照</button>
        <button @click="insertMedia('record-video')">录像</button>
        <button @click="insertMedia('pick-media')">相册</button>
        <button @click="picking=false">取消</button>
      </div>
      <template v-else>
      <div v-if="asking && (suggestions.length || asking.query.trim())" class="suggest" role="listbox" aria-label="链接到页面">
        <button v-for="p in suggestions" :key="p.id" role="option" @pointerdown.prevent @mousedown.prevent @click="choose(p.title)">{{ p.title }}</button>
        <button v-if="asking.query.trim() && !exact" class="new" @pointerdown.prevent @mousedown.prevent @click="choose(asking.query)">新页面「{{ asking.query.trim() }}」</button>
      </div>
      <div class="format" role="toolbar" aria-label="格式">
        <button @pointerdown.prevent @mousedown.prevent @click="format(cycleTask)">待办</button>
        <button @pointerdown.prevent @mousedown.prevent @click="format(cycleHeading)">标题</button>
        <button class="bold" @pointerdown.prevent @mousedown.prevent @click="format(e => toggleWrap(e, '**'))">加粗</button>
        <button class="italic" @pointerdown.prevent @mousedown.prevent @click="format(e => toggleWrap(e, '*'))">斜体</button>
        <button class="strike" @pointerdown.prevent @mousedown.prevent @click="format(e => toggleWrap(e, '~~'))">划线</button>
        <button class="code" @pointerdown.prevent @mousedown.prevent @click="format(e => toggleWrap(e, '`'))">代码</button>
        <button @pointerdown.prevent @mousedown.prevent @click="format(pageLink)">[[ 链接</button>
      </div>
      <div class="tools">
        <button :disabled="busy" @click="picking=true">图片视频</button>
        <button :disabled="!selected.parent_id" @click="move('outdent')">提级</button>
        <button :disabled="current?.first" @click="move('indent')">缩进</button>
        <button @click="add(selected.id)">下方新增</button>
        <button class="danger" @click="confirmDelete=true">删除</button>
        <button class="primary" @click="run(finish)">{{ saving ? '保存中' : '完成' }}</button>
      </div>
      </template>
    </footer>
    <button v-if="!selected && syncLabel" class="sync-line" :class="syncState.state" @click="syncTap">{{ syncLabel }}</button>
    <nav v-if="!selected" aria-label="底部导航">
      <button v-for="([name,path],i) in tabs" :key="name" :disabled="managing || busy" :aria-current="tab===i ? 'page' : undefined" @click="navigate(i)">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path :d="path" /></svg>
        {{ name }}
      </button>
    </nav>
  </div>
</template>
