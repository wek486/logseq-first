<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { localDay } from '../command/journal-date'
import MobileTasks from './MobileTasks.vue'
import MobileReview from './MobileReview.vue'
import MobileSearch from './MobileSearch.vue'
import MobileData from './MobileData.vue'
import MobileImage from './MobileImage.vue'
import MobileVideo from './MobileVideo.vue'
import { imagePaths, videoPaths, videoMarkup, withoutMedia, forgetMissingImages } from './images'
import { native } from './native'
import { configureSync, schedule, pause, syncNow, syncState } from './sync'
import './mobile.css'

interface Page { id: number; title: string; journal_day: string | null }
interface Block { id: number; parent_id: number | null; collapsed: boolean; content: string }
interface Note { page: Page; blocks: Block[] }
const tabs = [
  ['日记', 'M4 5a2 2 0 012-2h14v18H6a2 2 0 01-2-2zm0 14a2 2 0 012-2h14M9 8h6'],
  ['查找', 'M17 10a7 7 0 11-14 0 7 7 0 0114 0zm-2 5 6 6'],
  ['任务', 'M20 12v7a2 2 0 01-2 2H5a2 2 0 01-2-2V6a2 2 0 012-2h9M8 11l4 4 9-11'],
  ['复习', 'M3 11a9 9 0 119 10 9 9 0 01-7-3M3 5v6h6m3-4v6l4 2'],
  ['数据管理', 'M4 6a8 3 0 1016 0a8 3 0 10-16 0v12a8 3 0 0016 0V6M4 12a8 3 0 0016 0'],
]
const managing = ref(false)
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
  finally { busy.value = false }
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
  document.getElementById('row-' + id)?.scrollIntoView({ block: 'center' })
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
}
function back(event: Event) {
  if (!busy.value && !selected.value && !tab.value && journal.value === localDay()) return
  event.preventDefault()
  if (busy.value || managing.value || recovered.value !== undefined) return
  if (confirmDelete.value) confirmDelete.value = false
  else if (picking.value) picking.value = false
  else if (selected.value) void run(finish)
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
    if (!selected.value) void reload().catch(e => { error.value = String(e) })
  },
})
function syncTap() {
  if (syncState.state === 'syncing') return
  if (syncState.state === 'paused' || syncState.state === 'none') return navigate(4)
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
  void day()?.then(() => schedule(1500))
  window.addEventListener('mobile-back', back)
  window.addEventListener('pagehide', save)
  document.addEventListener('visibilitychange', visibility)
})
onUnmounted(() => {
  window.removeEventListener('mobile-back', back)
  window.removeEventListener('pagehide', save)
  document.removeEventListener('visibilitychange', visibility)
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
        <button v-if="tab" class="back" @click="navigate(tab)">‹ 返回{{ tabs[tab][0] }}</button>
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
        <button class="capture" @click="add()">＋ 快速记录</button>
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
            <button class="body" @click="run(() => edit(b))">
              <span v-if="withoutMedia(b.content) || !(imagePaths(b.content).length || videoPaths(b.content).length)">{{ withoutMedia(b.content) || '开始输入…' }}</span>
              <span v-if="imagePaths(b.content).length" class="images">
                <MobileImage v-for="path in imagePaths(b.content)" :key="path" :path="path" :version="imageVersion" />
              </span>
            </button>
            <!-- 视频控件不能放在按钮里，否则点播放会进入编辑。 -->
            <div v-if="videoPaths(b.content).length" class="videos">
              <MobileVideo v-for="path in videoPaths(b.content)" :key="path" :path="path" :version="imageVersion" :graph="graph" />
            </div>
          </div>
        </div>
      </template>
      <MobileSearch v-else-if="tab===1" v-model="query" @open="open" @create="create" />
      <MobileTasks v-else-if="tab===2" @open="open" />
      <MobileReview v-else-if="tab===3" @open="open" />
      <MobileData v-else-if="tab===4" @busy="managing = $event" />
      <p v-else-if="busy">正在打开日记…</p>
    </main>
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
      <div v-else class="tools">
        <button :disabled="busy" @click="picking=true">图片视频</button>
        <button :disabled="!selected.parent_id" @click="move('outdent')">提级</button>
        <button :disabled="current?.first" @click="move('indent')">缩进</button>
        <button @click="add(selected.id)">下方新增</button>
        <button class="danger" @click="confirmDelete=true">删除</button>
        <button class="primary" @click="run(finish)">{{ saving ? '保存中' : '完成' }}</button>
      </div>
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
