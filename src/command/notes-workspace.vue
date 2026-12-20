<script setup lang="ts">
import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import { appDataDir, sep } from '@tauri-apps/api/path'
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow'
import { listen } from '@tauri-apps/api/event'
import { openUrl } from '@tauri-apps/plugin-opener'
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import BlockImage from './block-image.vue'
import BlockVideo from './block-video.vue'
import BlockEditor, { type BlockEditorHandle } from './block-editor.vue'
import { imageMarkup, isLocalImage, MarkdownContent, markdownText, parseBlockMarkdown, videoMarkup,
  type BlockMarkdown, type ImageLayout, type ImagePart, type VideoPart } from './block-markdown'
import ImageViewer from './image-viewer.vue'
import GraphView from './graph-view.vue'
import PanelItemForm from './panel-item-form.vue'
import TaskTimingEditor from './task-timing.vue'
import { countdown, deadlineInput, type TaskTiming } from './task-clock'
import { formatJournalTitle, localDay } from './journal-date'
import Layout from './layout.vue'
import WorkspaceSearch from './workspace-search.vue'
import WorkspaceHelp from './workspace-help.vue'
import WorkspaceDialog from './workspace-dialog.vue'
import BlockMenu from './block-menu.vue'
import PageProperties from './page-properties.vue'
import { emptyBlockDecor, emptyPageDecor, type BlockDecor, type PageDecor } from './note-decor'
import { downloadText, flattenPage, pageHtml, pageMarkdown, transferFormat, type TransferPage } from './note-transfer'
import { defaults, loadPreferences, preferencesKey, readPreferences, type Preferences } from './workspace-preferences'
import PageIndex from './page-index.vue'
import VideoPlayer from './video/video-player.vue'
import StudyCenter from './video/study-center.vue'
import NativePlayerDock from './video/native-player-dock.vue'
import AiPanel, { type AiScope } from './ai/ai-panel.vue'
import { anchorMarkup, leadingTimestamp } from './video/timestamp'
import type { OnlineVideo } from './video/video-source'
import { findPlayer } from './video/player-adapter'
import { onlineVideoFromUrl, onlineVideoPage, type VideoNote } from './video/video-source'

type Marker = 'TODO' | 'DOING' | 'DONE' | null
type Page = { id: number; title: string; journal_day: string | null }
type PageIndexEntry = Page & { backlinks: number; tags: string[]; created_at: string; updated_at: string }
type Block = {
  id: number
  page_id: number
  parent_id: number | null
  position: number
  content: string
  marker: Marker
  collapsed: boolean
}
type CommentThread = { id: number; block_ids: number[] }
type Comment = { id: number; body: string; created_at: string }
type DropLanding =
  | { kind: 'before' | 'after' | 'child'; blockId: number }
  | { kind: 'page-start' | 'page-end'; blockId?: undefined }
type Note = { page: Page; blocks: Block[]; threads: CommentThread[] }
type JournalBatch = { notes: Note[]; has_more: boolean }
type Reference = { block_id: number; page_id: number; title: string; content: string; marker: Marker }
type Task = Reference & TaskTiming & {
  journal_day: string | null; completed_at: number | null; scheduled_day: string | null
  deadline_day: string | null; children: number; done: number
}
type TaskAlert = { id: number; page_id: number; content: string; deadline_at: number; reminder_minutes: number | null; failed: boolean }
type ReviewQueue = { blocks: Block[]; remaining: number; reviewed: number }
type View = { kind: 'journals' } | { kind: 'page'; id: number } | { kind: 'pages' } | { kind: 'tasks' }
  | { kind: 'graph' } | { kind: 'study' } | { kind: 'placeholder'; label: string }
type MediaTarget = { pageId: number; blockId?: number; range?: { start: number; end: number } }
const videoChunkSize = 4 * 1024 * 1024

const view = ref<View>({ kind: 'journals' })
const history: View[] = [view.value]
let historyIndex = 0
const todayId = ref<number>()
const journalDay = ref('')
const journalBatchSize = 5
const notes = ref<Note[]>([])
const decorations = ref<{ pages: Record<number, PageDecor>; blocks: Record<number, BlockDecor> }>({ pages: {}, blocks: {} })
const blockMenu = ref<{ blocks: Block[]; x: number; y: number; trigger?: HTMLElement }>()
const deleteBlocks = ref<Block[]>([])
const deleteDialog = ref<HTMLDialogElement>()
const blockDeleteError = ref('')
const previewBlockId = ref<number>()
const workspaceGraphs = ref<{ id: number; name: string }[]>([])
const graphId = ref(1)
const workspaceGraphName = computed(() => workspaceGraphs.value.find(graph => graph.id === graphId.value)?.name ?? 'Demo')
const preferences = ref(loadPreferences())
const systemTheme = window.matchMedia('(prefers-color-scheme: light)')
const systemLight = ref(systemTheme.matches)
const lightTheme = computed(() => preferences.value.theme === 'light' || (preferences.value.theme === 'system' && systemLight.value))
const editorFont = computed(() => ({
  default: 'Inter, "Microsoft YaHei", sans-serif',
  serif: 'Georgia, "Songti SC", SimSun, serif',
  mono: 'Consolas, "Microsoft YaHei", monospace',
})[preferences.value.font])
const favorites = ref<Page[]>([])
const trash = ref<Page[]>([])
const menuAction = ref<string>()
const menuPage = ref<Page>()
const menuMessage = ref('')
const menuFailure = ref('')
const currentMenuPage = computed(() => view.value.kind === 'page' || view.value.kind === 'journals'
  ? notes.value.find(note => note.page.id === blockFocus.value?.pageId)?.page ?? notes.value[0]?.page : undefined)
const favoriteItems = computed(() => favorites.value.map(page => ({ id: page.id, title: pageHeading(page) })))
const isFavorite = (page?: Page) => Boolean(page && favorites.value.some(({ id }) => id === page.id))
let customStyle: HTMLStyleElement | undefined
const entries = ref<Reference[]>([])
const tasks = ref<Task[]>([])
const taskNow = ref(Date.now())
const taskAlert = ref<TaskAlert>()
const taskAlertDialog = ref<HTMLDialogElement>()
const taskAlertError = ref('')
const taskAlertBusy = ref(false)
let taskClockTimer: ReturnType<typeof setInterval> | undefined
let checkingTaskAlert = false
const taskFormOpen = ref(false)
const cardFormOpen = ref(false)
const creationPages = ref<Page[]>([])
const createdCardNotice = ref('')
const taskFilter = ref<'all' | 'TODO' | 'DOING' | 'DONE' | 'today' | 'completedToday'>('all')
const highlightedBlock = ref<number>()
let highlightTimer: ReturnType<typeof setTimeout> | undefined
const review = ref<ReviewQueue>()
const reviewDialog = ref<HTMLDialogElement>()
const reviewOpen = ref(false)
const reviewPages = ref<Page[]>([])
const queryKey = computed(() => graphId.value === 1 ? 'logseq-first.review-page-queries'
  : `logseq-first.graph.${graphId.value}.review-page-queries`)
const reviewQueries = ref<number[]>([])
const reviewScope = ref<number | null>(null)
const newQueryOpen = ref(false)
const newQueryPage = ref<number>()
const reviewOptions = computed(() => reviewPages.value.filter(page => reviewQueries.value.includes(page.id)))
const reviewPending = ref(0)
const reviewCard = ref<Block>()
const reviewNote = ref<Note>()
const reviewDay = ref('')
const answerShown = ref(false)
const newCardLimit = ref(Number(localStorage.getItem('logseq-first.new-card-limit') ?? 20))
const reviewRetries = new Map<number, Block>()
const retriedCards = new Set<number>()
const ratings = [
  { id: 'again', label: '忘了' }, { id: 'hard', label: '困难' },
  { id: 'good', label: '记得' }, { id: 'easy', label: '简单' },
]
const hasMore = ref(false)
const busy = ref(false)
const ready = ref(false)
const error = ref('')
const notice = ref('')
const searchOpen = ref(false)
const searchPanel = ref<InstanceType<typeof WorkspaceSearch>>()
const pages = ref<PageIndexEntry[]>([])
const layout = ref<InstanceType<typeof Layout>>()
const preview = ref<Note>()
const aiScope = ref<AiScope>()
const aiSettingsRequest = ref(0)
const previewFold = ref(new Map<number, boolean>())
const lastGraphPage = ref<number>()
const graphCollapsed = ref(false)
const graphPageId = computed(() => view.value.kind === 'page' ? view.value.id
  : preview.value?.page.id ?? lastGraphPage.value ?? todayId.value)
const recentPages = ref<Page[]>([])
const recentItems = computed(() => recentPages.value.map((page) => ({ id: page.id, title: pageHeading(page) })))
const editor = ref<BlockEditorHandle>()
const assetDirectory = ref('')
const imageViewer = ref<{ images: { src: string; alt: string }[]; index: number }>()
const markdownCache = new WeakMap<Block, BlockMarkdown>()
const editing = ref<number>()
const draft = ref('')
const completion = ref<{ start: number; end: number; tag: boolean; query: string }>()
const matches = ref<Page[]>([])
const choice = ref(0)
const olderTrigger = ref<HTMLElement>()
const selection = ref<{ pageId: number; anchorId: number; ids: number[] }>()
const blockFocus = ref<{ id: number; pageId: number; collapsed: boolean; returnScroll: number; showDiscussion: boolean }>()
const dragging = ref<{
  id: number
  pageId: number
  subtreeIds: Set<number>
  landing?: DropLanding
  accepted?: DropLanding
}>()
const discussion = ref<{ pageId: number; ids: number[]; threadId?: number; comments: Comment[] }>()
const discussionCollapsed = ref(false)
const commentDraft = ref('')
const commentInput = ref<HTMLTextAreaElement>()
let observer: IntersectionObserver | undefined
let pendingOlderTrigger: HTMLElement | undefined
let journalTimer: ReturnType<typeof setInterval> | undefined
let saveTimer: ReturnType<typeof setTimeout> | undefined
let saving: Promise<void> | undefined
type TrayAction = 'tray-today' | 'tray-tasks' | 'tray-search' | 'tray-exit'
const pendingTrayAction = ref<TrayAction>()
let unlistenTrayAction: (() => void) | undefined
let unlistenNotesChanged: (() => void) | undefined
const lanRefresh = ref(false)
const lanListeners: (() => void)[] = []
const externalPages = new Set<number>()
let disposed = false

const activeNav = computed(() => {
  if (view.value.kind === 'journals' || (view.value.kind === 'page' && notes.value[0]?.page.journal_day)) return '日志'
  if (view.value.kind === 'tasks') return '任务'
  if (view.value.kind === 'study') return '学习中心'
  if (view.value.kind === 'graph') return '图谱视角'
  if (view.value.kind === 'placeholder') return view.value.label
  return '页面'
})

const reviewAnswer = computed(() => {
  if (!reviewCard.value || !reviewNote.value) return []
  const folds = new Map(reviewNote.value.blocks.map(block => [block.id, false]))
  return outlineRows(reviewNote.value, { id: reviewCard.value.id, collapsed: false }, folds).slice(1)
})

const taskGroups = computed(() => {
  const date = new Date(taskNow.value)
  const day = localDay(date)
  const start = new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()
  const end = new Date(date.getFullYear(), date.getMonth(), date.getDate() + 1).getTime()
  const groups = new Map<number, { title: string; rows: Task[] }>()
  for (const task of tasks.value) {
    const filter = taskFilter.value
    if (filter === 'today' && (task.marker === 'DONE'
      || !(task.scheduled_day === day || (task.deadline_day && task.deadline_day <= day)))) continue
    if (filter === 'completedToday' && !(task.completed_at !== null && task.completed_at >= start && task.completed_at < end)) continue
    if (['TODO', 'DOING', 'DONE'].includes(filter) && task.marker !== filter) continue
    if (!groups.has(task.page_id)) groups.set(task.page_id, {
      title: task.journal_day ? formatJournalTitle(task.journal_day) : task.title, rows: [],
    })
    groups.get(task.page_id)!.rows.push(task)
  }
  return groups
})

function taskPrefix(content: string) { return content.match(/^(?:TODO|DOING|DONE) /)?.[0] ?? '' }
function taskPriority(content: string) { return content.slice(taskPrefix(content).length).match(/^\[#([ABC])\] /)?.[1] }
function taskText(content: string) {
  const body = content.slice(taskPrefix(content).length)
  return taskPrefix(content) ? body.replace(/^\[#[ABC]\] /, '') : body
}

const outlines = computed(() => {
  const focus = blockFocus.value
  return notes.value.filter((note) => !focus || note.page.id === focus.pageId).map((note) => ({
    page: note.page, rows: outlineRows(note, focus),
  }))
})

const previewRows = computed(() => {
  if (!preview.value) return []
  const note = notes.value.find(({ page }) => page.id === preview.value?.page.id) ?? preview.value
  const root = previewBlockId.value
  return outlineRows(note, root === undefined ? undefined : { id: root, collapsed: previewFold.value.get(root) ?? false }, previewFold.value)
})

function outlineRows(note: Note, focus?: { id: number; collapsed: boolean }, folds?: Map<number, boolean>) {
  const children = new Map<number | null, Block[]>()
  for (const block of note.blocks) {
    const siblings = children.get(block.parent_id) ?? []
    siblings.push(block)
    children.set(block.parent_id, siblings)
  }
  const rows: { block: Block; depth: number; hasChildren: boolean; collapsed: boolean; markdown: BlockMarkdown }[] = []
  function append(block: Block, depth: number, collapsed = block.collapsed) {
    rows.push({
      block, depth, hasChildren: children.has(block.id), collapsed, markdown: blockMarkdown(block),
    })
    if (!collapsed) visit(block.id, depth + 1)
  }
  function visit(parent: number | null, depth: number) {
    for (const block of (children.get(parent) ?? []).sort((a, b) => a.position - b.position || a.id - b.id)) {
      append(block, depth, folds?.get(block.id))
    }
  }
  if (focus) {
    const root = note.blocks.find((block) => block.id === focus.id)
    if (root) append(root, 0, focus.collapsed)
  } else visit(null, 0)
  return rows
}

const focusAncestors = computed(() => {
  const focus = blockFocus.value
  if (!focus) return []
  const note = notes.value.find(({ page }) => page.id === focus.pageId)
  const blocks = new Map(note?.blocks.map((block) => [block.id, block]))
  const ancestors: Block[] = []
  let parent = blocks.get(focus.id)?.parent_id
  while (parent != null) {
    const block = blocks.get(parent)
    if (!block) break
    ancestors.unshift(block)
    parent = block.parent_id
  }
  return ancestors
})

const selectedRows = computed(() => {
  const range = selection.value
  if (!range) return []
  const ids = new Set(range.ids)
  return outlines.value.find(({ page }) => page.id === range.pageId)?.rows.filter(({ block }) => ids.has(block.id)) ?? []
})

function setDragPreview(transfer: DataTransfer, block: Block, handle: HTMLElement) {
  const preview = document.createElement('canvas')
  const context = preview.getContext('2d')
  if (!context) return
  const style = getComputedStyle(handle)
  const font = `14px ${style.fontFamily}`
  const line = markdownText(parseBlockMarkdown(block.content.trim().split('\n')[0], block.id)) || '空白块'
  const characters = Array.from(line)
  const label = characters.length > 32 ? characters.slice(0, 32).join('') + '…' : line
  context.font = font
  preview.width = Math.ceil(context.measureText(label).width) + 24
  preview.height = 32
  context.font = font
  context.beginPath()
  context.roundRect(.5, .5, preview.width - 1, preview.height - 1, 6)
  context.fillStyle = style.getPropertyValue('--content-bg').trim()
  context.fill()
  context.strokeStyle = style.getPropertyValue('--accent').trim()
  context.stroke()
  context.fillStyle = style.color
  context.textBaseline = 'middle'
  context.fillText(label, 12, 16)
  transfer.setDragImage(preview, 8, 12)
}

function startDrag(event: DragEvent) {
  const handle = event.target instanceof HTMLElement ? event.target.closest<HTMLElement>('.dot') : null
  if (!handle) return
  const row = handle.closest<HTMLElement>('[data-block-row]')
  const block = currentBlock(Number(row?.dataset.blockRow))
  if (!block || !event.dataTransfer || busy.value || blockFocus.value?.id === block.id) {
    event.preventDefault()
    return
  }
  const note = notes.value.find(({ page }) => page.id === block.page_id)
  if (!note) return
  const children = new Map<number, number[]>()
  for (const item of note.blocks) {
    if (item.parent_id === null) continue
    const siblings = children.get(item.parent_id) ?? []
    siblings.push(item.id)
    children.set(item.parent_id, siblings)
  }
  const subtreeIds = new Set([block.id])
  for (const id of subtreeIds) {
    for (const child of children.get(id) ?? []) subtreeIds.add(child)
  }
  event.dataTransfer.effectAllowed = 'move'
  event.dataTransfer.setData('application/x-logseq-first-block', String(block.id))
  setDragPreview(event.dataTransfer, block, handle)
  dragging.value = { id: block.id, pageId: block.page_id, subtreeIds }
}

function clearDrag() {
  dragging.value = undefined
}

function getDropLanding(event: DragEvent): DropLanding | undefined {
  const source = dragging.value
  if (!source || busy.value || !(event.target instanceof Element) || !(event.currentTarget instanceof HTMLElement)) return
  const target = event.target.closest<HTMLElement>('[data-block-row], [data-comment-for], [data-page-drop]')
  if (!target || Number(target.dataset.dropPage) !== source.pageId) return
  if (target.dataset.pageDrop === 'start') return { kind: 'page-start' }
  if (target.dataset.pageDrop === 'end') return { kind: 'page-end' }

  const inComments = target.dataset.commentFor !== undefined
  const blockId = Number(inComments ? target.dataset.commentFor : target.dataset.blockRow)
  if (source.subtreeIds.has(blockId)) return
  const row = inComments
    ? event.currentTarget.querySelector<HTMLElement>(`[data-block-row="${blockId}"]`)
    : target
  if (!row) return
  if (!inComments) {
    const handle = row.querySelector('.dot')?.getBoundingClientRect()
    if (handle && event.clientX > handle.left + handle.width / 2 + 24) return { kind: 'child', blockId }
    const rect = row.getBoundingClientRect()
    if (event.clientY < rect.top + rect.height / 2) return { kind: 'before', blockId }
  }
  return { kind: row.hasAttribute('data-expanded-children') ? 'child' : 'after', blockId }
}

function dragOver(event: DragEvent) {
  const source = dragging.value
  if (!source) {
    if (event.dataTransfer?.types.includes('Files')) {
      event.preventDefault()
      event.dataTransfer.dropEffect = !busy.value && mediaDropTarget(event) ? 'copy' : 'none'
    }
    return
  }
  event.preventDefault()
  const landing = getDropLanding(event)
  if (event.dataTransfer) event.dataTransfer.dropEffect = landing ? 'move' : 'none'
  if (source.landing?.kind !== landing?.kind || source.landing?.blockId !== landing?.blockId) {
    source.landing = landing
  }
}

function dragLeave(event: DragEvent) {
  const container = event.currentTarget as HTMLElement
  if (event.relatedTarget instanceof Node && container.contains(event.relatedTarget)) return
  if (dragging.value) dragging.value.landing = undefined
}

function dropBlock(event: DragEvent) {
  const source = dragging.value
  if (!source) {
    const transfer = event.dataTransfer
    if (!transfer?.types.includes('Files')) return
    event.preventDefault()
    const target = mediaDropTarget(event)
    const files = Array.from(transfer.files).filter(isMediaFile)
    if (target && files.length) importMedia(files, target)
    return
  }
  event.preventDefault()
  source.accepted = getDropLanding(event)
}

function endDrag() {
  const source = dragging.value
  clearDrag()
  const landing = source?.accepted
  if (!source || !landing) return
  // Wait for native dragend before changing the tree so the source handle can emit it.
  const note = notes.value.find(({ page }) => page.id === source.pageId)
  if (!note) return
  const target = note.blocks.find(({ id }) => id === landing.blockId)
  if (landing.blockId !== undefined && !target) return
  const newParentId = landing.kind === 'child' ? landing.blockId : target?.parent_id ?? null
  // The backend interprets the index in the destination siblings after removing the source.
  const siblings = note.blocks.filter((block) => block.id !== source.id && block.parent_id === newParentId)
    .sort((a, b) => a.position - b.position || a.id - b.id)
  let newPosition = 0
  if (landing.kind === 'page-end') newPosition = siblings.length
  if (landing.kind === 'before' || landing.kind === 'after') {
    const targetIndex = siblings.findIndex(({ id }) => id === landing.blockId)
    if (targetIndex < 0) return
    newPosition = targetIndex + Number(landing.kind === 'after')
  }
  void run(async () => {
    await finishEdit()
    note.blocks = await invoke<Block[]>('move_block', { blockId: source.id, newParentId, newPosition })
    selection.value = undefined
    const refreshed = await invoke<Note>('load_page', { pageId: source.pageId })
    const index = notes.value.findIndex(({ page }) => page.id === source.pageId)
    if (index >= 0) notes.value[index] = refreshed
    if (landing.kind === 'page-start') notice.value = '已移到页首'
    if (landing.kind === 'page-end') notice.value = '已移到页尾'
  })
}

function foldSubtrees(blocks: Block[], collapsed: boolean) {
  if (!blocks.length) return
  const pageId = blocks[0].page_id
  const blockIds = blocks.map(({ id }) => id)
  void run(async () => {
    await saveDraft()
    const updated = await invoke<Block[]>('set_subtrees_collapsed', { pageId, blockIds, collapsed })
    const note = notes.value.find(({ page }) => page.id === pageId)
    if (note) note.blocks = updated
    if (blockFocus.value && blockIds.includes(blockFocus.value.id)) blockFocus.value.collapsed = collapsed
    if (selection.value?.pageId === pageId) {
      const visibleIds = selectedRows.value.map(({ block }) => block.id)
      if (visibleIds.length) {
        selection.value.ids = visibleIds
        if (!visibleIds.includes(selection.value.anchorId)) selection.value.anchorId = visibleIds[0]
      } else selection.value = undefined
    }
  })
}

const discussionEnd = computed(() => {
  const active = discussion.value
  if (!active || (blockFocus.value && !blockFocus.value.showDiscussion)) return undefined
  const ids = new Set(active.ids)
  const rows = outlines.value.find(({ page }) => page.id === active.pageId)?.rows ?? []
  const linked = rows.filter(({ block }) => ids.has(block.id))
  return linked[linked.length - 1]?.block.id
})

const threadsByBlock = computed(() => {
  const threads = new Map<number, CommentThread[]>()
  for (const note of notes.value) {
    for (const thread of note.threads) {
      for (const id of thread.block_ids) {
        const attached = threads.get(id) ?? []
        attached.push(thread)
        threads.set(id, attached)
      }
    }
  }
  return threads
})

function selectBlock(block: Block, extend: boolean) {
  void run(async () => {
    await finishEdit()
    const rows = outlines.value.find(({ page }) => page.id === block.page_id)?.rows ?? []
    const index = rows.findIndex(({ block: row }) => row.id === block.id)
    if (index < 0) return
    const anchor = extend && selection.value?.pageId === block.page_id
      ? rows.findIndex(({ block: row }) => row.id === selection.value?.anchorId)
      : -1
    const start = anchor < 0 ? index : anchor
    selection.value = {
      pageId: block.page_id,
      anchorId: rows[start].block.id,
      ids: rows.slice(Math.min(start, index), Math.max(start, index) + 1).map(({ block: row }) => row.id),
    }
  })
}

function focusOutline(block: Block) {
  if (blockFocus.value?.id === block.id) return
  void run(async () => {
    await finishEdit()
    const scroll = document.querySelector('.content-scroll')
    blockFocus.value = {
      id: block.id, pageId: block.page_id, collapsed: false,
      returnScroll: blockFocus.value?.returnScroll ?? scroll?.scrollTop ?? 0,
      showDiscussion: false,
    }
    clearDrag()
    selection.value = undefined
    await nextTick()
    scroll?.scrollTo(0, 0)
  })
}

async function returnToPage() {
  const focus = blockFocus.value
  if (!focus) return
  await finishEdit()
  blockFocus.value = undefined
  clearDrag()
  selection.value = undefined
  await nextTick()
  document.querySelector('.content-scroll')?.scrollTo(0, focus.returnScroll)
}

function activateBlockDot(event: MouseEvent, block: Block) {
  if (event.shiftKey || event.ctrlKey || event.metaKey) selectBlock(block, event.shiftKey)
  else focusOutline(block)
}

function selectionMarkdown() {
  const rows = selectedRows.value
  const baseDepth = Math.min(...rows.map(({ depth }) => depth))
  return rows.map(({ block, depth }) => {
    const indent = '  '.repeat(depth - baseDepth)
    const marker = block.marker === 'DONE' ? '[x] ' : block.marker ? '[ ] ' : ''
    return indent + '- ' + marker + taskText(block.content).replace(/\n/g, '\n' + indent + '  ')
  }).join('\n')
}

function copySelection() {
  const markdown = selectionMarkdown()
  if (!markdown) return
  void run(async () => {
    await navigator.clipboard.writeText(markdown)
    notice.value = '已复制所选块'
  })
}

function blockStyle(id: number) {
  return decorations.value.blocks[id] ?? emptyBlockDecor
}

function pageStyle(id: number) {
  return decorations.value.pages[id] ?? emptyPageDecor
}

async function loadDecor(pageIds: number[], replace = false) {
  const data = pageIds.length
    ? await invoke<typeof decorations.value>('list_note_decor', { pageIds: [...new Set(pageIds)] })
    : { pages: {}, blocks: {} }
  if (replace) decorations.value = data
  else {
    Object.assign(decorations.value.pages, data.pages)
    Object.assign(decorations.value.blocks, data.blocks)
  }
}

function savePageStyle(id: number, decor: PageDecor) {
  void run(async () => {
    await invoke('set_page_decor', { id, decor })
    decorations.value.pages[id] = decor
    notice.value = '页面属性已保存'
  })
}

function showBlockMenu(event: MouseEvent, block: Block) {
  if (busy.value) return
  const trigger = event.currentTarget as HTMLElement
  const rect = trigger.getBoundingClientRect()
  const blocks = selection.value?.ids.includes(block.id) ? selectedRows.value.map(row => row.block) : [block]
  const pointer = event.clientX !== 0 || event.clientY !== 0
  blockMenu.value = { blocks, x: pointer ? event.clientX : rect.left, y: pointer ? event.clientY : rect.bottom, trigger }
}

function closeBlockMenu(restore = true) {
  const trigger = blockMenu.value?.trigger
  blockMenu.value = undefined
  if (restore && trigger instanceof HTMLButtonElement) trigger.focus({ preventScroll: true })
}

function blockSelectionText(blocks: Block[], plain = false) {
  const note = notes.value.find(({ page }) => page.id === blocks[0].page_id)
  if (!note) return ''
  const local = new Map(note.blocks.map(block => [block.id, block]))
  const chosen = new Set(blocks.map(({ id }) => id))
  const parents = new Map<number, Block[]>()
  for (const block of note.blocks) {
    if (block.parent_id === null) continue
    const siblings = parents.get(block.parent_id) ?? []
    siblings.push(block)
    parents.set(block.parent_id, siblings)
  }
  const lines: string[] = []
  function append(block: Block, depth: number) {
    const indent = '  '.repeat(depth)
    lines.push(indent + (plain ? '' : '- ') + block.content.replace(/\n/g, '\n' + indent + (plain ? '' : '  ')))
    for (const child of (parents.get(block.id) ?? []).sort((a, b) => a.position - b.position)) append(child, depth + 1)
  }
  for (const block of blocks) {
    let parent = block.parent_id
    while (parent !== null && !chosen.has(parent)) parent = local.get(parent)?.parent_id ?? null
    if (parent === null) append(local.get(block.id) ?? block, 0)
  }
  return lines.join('\n')
}

async function removeBlocks(blocks: Block[]) {
  const pageId = blocks[0].page_id
  await invoke('delete_block_subtrees', { pageId, ids: blocks.map(block => block.id) })
  const note = await invoke<Note>('load_page', { pageId })
  const index = notes.value.findIndex(({ page }) => page.id === pageId)
  if (index >= 0) notes.value[index] = note
  if (blockFocus.value?.pageId === pageId && !note.blocks.some(block => block.id === blockFocus.value?.id)) blockFocus.value = undefined
  if (previewBlockId.value && preview.value?.page.id === pageId && !note.blocks.some(block => block.id === previewBlockId.value)) {
    previewBlockId.value = undefined
  }
  selection.value = undefined
  closeDiscussion()
  await refreshReviewCount()
  notice.value = '已删除所选块'
}

function requestDeleteBlocks(blocks: Block[]) {
  deleteBlocks.value = blocks
  blockDeleteError.value = ''
  void nextTick(() => deleteDialog.value?.showModal())
}

function closeDeleteBlocks() {
  deleteDialog.value?.close()
  deleteBlocks.value = []
}

function confirmDeleteBlocks() {
  void run(async () => {
    try { await finishEdit(); await removeBlocks(deleteBlocks.value); closeDeleteBlocks() }
    catch (cause) { blockDeleteError.value = String(cause) }
  })
}

function applyBlockAction(blocks: Block[], action: string, value?: string | number | null) {
  if (!blocks.length) return
  const first = blocks[0]
  if (action === 'comment') {
    void run(async () => { await finishEdit(); discussBlocks(blocks) })
    return
  }
  if (action === 'preview') {
    openPreview(first.page_id, first.id)
    return
  }
  if (action === 'ai') {
    openAi(blocks)
    return
  }
  if (action === 'expand' || action === 'collapse') {
    foldSubtrees(blocks, action === 'collapse')
    return
  }
  if (action === 'delete') {
    requestDeleteBlocks(blocks)
    return
  }
  void run(async () => {
    await finishEdit()
    if (action === 'card') {
      for (const block of blocks) {
        const fresh = currentBlock(block.id) ?? block
        if (/(^|[^\p{L}\p{M}\p{N}_/#])#(?:card(?![\p{L}\p{M}\p{N}_-])|\[\[\s*card\s*\]\])/iu.test(fresh.content)) continue
        replaceBlock(await invoke<Block>('update_block', {
          ...fresh, content: fresh.content + (fresh.content ? '\n\n' : '') + '#card', day: localDay(),
        }))
      }
      await refreshReviewCount()
      notice.value = '已加入记忆卡片'
    } else if (['reference', 'copy', 'plain', 'export', 'cut'].includes(action)) {
      const content = action === 'reference' ? blocks.map(({ id }) => '((' + id + '))').join('\n')
        : blockSelectionText(blocks, action === 'plain')
      if (action === 'export') downloadText('块-' + first.id + '.md', content, 'text/markdown;charset=utf-8')
      else await navigator.clipboard.writeText(content)
      if (action === 'cut') await removeBlocks(blocks)
      notice.value = action === 'cut' ? '已剪切块' : action === 'export' ? '已导出块' : '已复制到剪贴板'
    } else {
      const numbered = !blockStyle(first.id).numbered
      const updates = blocks.map(block => {
        const decor = { ...blockStyle(block.id) }
        if (action === 'color') decor.color = typeof value === 'string' ? value : null
        if (action === 'heading') {
          const rows = outlines.value.find(item => item.page.id === block.page_id)?.rows
          decor.heading = value === 0 ? Math.min(6, (rows?.find(row => row.block.id === block.id)?.depth ?? 0) + 1)
            : typeof value === 'number' ? value : null
        }
        if (action === 'icon' && typeof value === 'string') decor.icon = value
        if (action === 'numbered') decor.numbered = numbered
        if (action === 'reaction' && typeof value === 'string') decor.reactions = decor.reactions.includes(value)
          ? decor.reactions.filter(item => item !== value) : [...decor.reactions, value]
        return { id: block.id, decor }
      })
      await invoke('set_block_decor', { updates })
      for (const { id, decor } of updates) decorations.value.blocks[id] = decor
    }
  })
}

/** 打开 AI 梳理面板。没有传块时梳理当前页面。 */
function openAi(blocks: Block[] = []) {
  const pageId = blocks[0]?.page_id ?? currentMenuPage.value?.id
  const note = notes.value.find(({ page }) => page.id === pageId) ?? (preview.value?.page.id === pageId ? preview.value : undefined)
  if (pageId === undefined || !note) return
  const chosen = new Set(blocks.filter(block => block.page_id === pageId).map(({ id }) => id))
  const byId = new Map(note.blocks.map(block => [block.id, block]))
  const isTop = (block: Block) => {
    for (let parent = block.parent_id; parent !== null; parent = byId.get(parent)?.parent_id ?? null)
      if (chosen.has(parent)) return false
    return true
  }
  const rows = outlines.value.find(item => item.page.id === pageId)?.rows.map(({ block }) => block) ?? note.blocks
  const tops = rows.filter(block => chosen.has(block.id) && isTop(block))
  aiScope.value = { pageId, pageTitle: note.page.title, blockIds: [...chosen], anchorId: tops[tops.length - 1]?.id }
  layout.value?.showAi()
}

function afterAiInsert(pageId: number, rootId: number, newPage: boolean) {
  void run(async () => {
    await finishEdit()
    const decor = { ...emptyBlockDecor, reactions: [], icon: '💡' }
    await invoke('set_block_decor', { updates: [{ id: rootId, decor }] })
    decorations.value.blocks[rootId] = decor
    if (newPage) {
      await navigate({ kind: 'page', id: pageId }, { track: true })
      await refreshPageMenus().catch(report)
    } else {
      const refreshed = await invoke<Note>('load_page', { pageId })
      const index = notes.value.findIndex(({ page }) => page.id === pageId)
      if (index >= 0) notes.value[index] = refreshed
      if (preview.value?.page.id === pageId) preview.value = refreshed
    }
    await refreshReviewCount()
    notice.value = '已写入 AI 梳理结果'
  })
}

/** 外部 AI 通过 MCP 写入后刷新打开着的页面；正在编辑的页面等编辑结束再刷新。 */
async function refreshExternalPages() {
  if (!externalPages.size || busy.value) return
  const editingPage = editing.value === undefined ? undefined
    : notes.value.find(({ blocks }) => blocks.some(block => block.id === editing.value))?.page.id
  const pageIds = [...externalPages].filter(id => id !== editingPage)
  if (!pageIds.length) return
  for (const id of pageIds) externalPages.delete(id)
  try {
    for (const pageId of pageIds) {
      const index = notes.value.findIndex(({ page }) => page.id === pageId)
      const shown = index >= 0 || preview.value?.page.id === pageId
      if (!shown) continue
      const refreshed = await invoke<Note>('load_page', { pageId })
      if (index >= 0) notes.value[index] = refreshed
      if (preview.value?.page.id === pageId) preview.value = refreshed
    }
    await loadDecor(pageIds)
    await Promise.all([refreshPageMenus(), refreshReviewCount()])
    notice.value = '外部 AI 写入了笔记，已刷新'
  } catch (cause) { report(cause) }
}

function chooseBlockMenu(action: string, value?: string | number | null) {
  const blocks = blockMenu.value?.blocks ?? []
  closeBlockMenu(false)
  applyBlockAction(blocks, action, value)
}

function openBlockReference(id: number) {
  void run(async () => {
    const pageId = await invoke<number | null>('find_block_page', { id })
    if (pageId === null) throw new Error('引用的块不存在或所在页面已移入回收站')
    await locateBlock(pageId, id)
  })
}

function setSelectionMarker(marker: Marker) {
  const blockIds = selectedRows.value.map(({ block }) => block.id)
  void run(async () => {
    await finishEdit()
    const updated = await invoke<Block[]>('set_blocks_marker', { blockIds, marker })
    updated.forEach(replaceBlock)
    notice.value = `已更新 ${updated.length} 个块`
  })
}

function closeDiscussion() {
  discussion.value = undefined
  discussionCollapsed.value = false
  commentDraft.value = ''
}

function startDiscussion() {
  const rows = selectedRows.value
  if (!rows.length || busy.value) return
  discussBlocks(rows.map(({ block }) => block))
}

function discussBlocks(blocks: Block[]) {
  const ids = blocks.map(({ id }) => id)
  const pageId = blocks[0].page_id
  const active = discussion.value
  if (active?.threadId !== undefined || active?.pageId !== pageId || active.ids.join() !== ids.join()) {
    commentDraft.value = ''
    discussion.value = { pageId, ids, comments: [] }
  }
  discussionCollapsed.value = false
  if (blockFocus.value) blockFocus.value.showDiscussion = true
  void nextTick(() => commentInput.value?.focus())
}

function openDiscussion(pageId: number, thread: CommentThread) {
  void run(async () => {
    const focus = blockFocus.value
    const wasHidden = focus && !focus.showDiscussion
    if (discussion.value?.threadId === thread.id) {
      if (focus) focus.showDiscussion = true
      discussionCollapsed.value = wasHidden ? false : !discussionCollapsed.value
      return
    }
    await finishEdit()
    const comments = await invoke<Comment[]>('list_comments', { threadId: thread.id })
    if (focus) focus.showDiscussion = true
    selection.value = undefined
    commentDraft.value = ''
    discussionCollapsed.value = false
    discussion.value = { pageId, ids: thread.block_ids, threadId: thread.id, comments }
    await nextTick()
    commentInput.value?.focus()
  })
}

function submitComment() {
  const active = discussion.value
  const body = commentDraft.value.trim()
  if (!active || !body) return
  void run(async () => {
    if (active.threadId !== undefined) {
      active.comments.push(await invoke<Comment>('reply_to_thread', { threadId: active.threadId, body }))
    } else {
      const [thread, comment] = await invoke<[CommentThread, Comment]>('create_comment_thread', { blockIds: active.ids, body })
      notes.value.find((note) => note.page.id === active.pageId)?.threads.push(thread)
      discussion.value = { ...active, threadId: thread.id, comments: [comment] }
      selection.value = undefined
    }
    commentDraft.value = ''
  })
}

const commentClock = new Intl.DateTimeFormat('en-US', { hour: 'numeric', minute: '2-digit', hour12: true })
const commentDate = new Intl.DateTimeFormat('sv-SE', {
  year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
})

function commentDateTime(value: string) {
  return value.includes('T') ? value : value.replace(' ', 'T') + 'Z'
}

function commentTime(value: string, formatter = commentClock) {
  return formatter.format(new Date(commentDateTime(value)))
}

const latestComment = computed(() => {
  const comments = discussion.value?.comments
  return comments?.[comments.length - 1]
})

function report(cause: unknown) {
  error.value = String(cause)
}

async function run(action: () => Promise<void>) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  notice.value = ''
  try {
    await action()
  } catch (cause) {
    report(cause)
  } finally {
    busy.value = false
  }
}

function currentBlock(id: number) {
  return notes.value.flatMap((note) => note.blocks).find((block) => block.id === id)
}

function replaceBlock(block: Block) {
  const blocks = notes.value.find((note) => note.page.id === block.page_id)?.blocks
  if (!blocks) return
  const index = blocks.findIndex((item) => item.id === block.id)
  if (index < 0) blocks.push(block)
  else blocks[index] = block
}

function saveDraft(): Promise<void> {
  clearTimeout(saveTimer)
  if (!saving) {
    saving = (async () => {
      const id = editing.value
      if (id === undefined) return
      let block = currentBlock(id)
      while (block && editing.value === id && draft.value !== block.content) {
        const checkCards = /#(?:card\b|\[\[\s*card\s*\]\])/i.test(block.content + '\n' + draft.value)
        try {
          block = await invoke<Block>('update_block', {
            id, content: draft.value, collapsed: block.collapsed, day: localDay(), base: block.content,
          })
        } catch (cause) {
          if (!String(cause).includes('EDIT_CONFLICT')) throw cause
          await keepConflictingDraft(block, draft.value)
          return
        }
        replaceBlock(block)
        if (checkCards) await refreshReviewCount().catch(report)
      }
    })().finally(() => { saving = undefined })
  }
  return saving
}

/** 同步改写了正在编辑的块：保留对方内容，把本机输入另存为紧随其后的新块。 */
async function keepConflictingDraft(block: Block, content: string) {
  const created = await invoke<Block>('create_block', { pageId: block.page_id, afterId: block.id, parentId: null })
  await invoke<Block>('update_block', { id: created.id, content, collapsed: false, day: localDay() })
  const refreshed = await invoke<Note>('load_page', { pageId: block.page_id })
  const index = notes.value.findIndex(({ page }) => page.id === block.page_id)
  if (index >= 0) notes.value[index] = refreshed
  closeEditor()
  notice.value = '此块已在其他设备上修改，你的输入已另存为下方新块，请核对后合并'
}

function closeEditor() {
  editing.value = undefined
  editor.value = undefined
  completion.value = undefined
}

async function finishEdit() {
  await saveDraft()
  closeEditor()
}

function blockMarkdown(block: Block) {
  let markdown = markdownCache.get(block)
  if (!markdown) {
    const body = taskText(block.content)
    markdown = parseBlockMarkdown(body, block.id, block.content.length - body.length)
    markdownCache.set(block, markdown)
  }
  return markdown
}

async function focusBlock(id: number, cursor = draft.value.length, point?: { x: number; y: number }) {
  await nextTick()
  const field = editor.value
  if (!field || field.blockId !== id) return
  field.focus(cursor, point)
}

/** point 是点击渲染内容时的位置：编辑器和渲染样式排版一致，光标直接落在点击处。 */
async function edit(block: Block, point?: { x: number; y: number }) {
  const markdown = blockMarkdown(block)
  if (markdown.images.length || markdown.videos.length) return
  selection.value = undefined
  if (editing.value === block.id) {
    await focusBlock(block.id)
    return
  }
  await finishEdit()
  editing.value = block.id
  draft.value = block.content
  await focusBlock(block.id, undefined, point)
}

function updateCompletion() {
  const field = editor.value
  if (!field) return
  const { start: selectionStart, end } = field.selection()
  const match = field.text().slice(0, end).match(
    /(?:#?\[\[([^\[\]\n]*)|(?<![\p{L}\p{M}\p{N}_/#])#([\p{L}\p{M}\p{N}_-]*))$/u,
  )
  completion.value = match && selectionStart === end
    ? { start: end - match[0].length, end,
        tag: match[0].startsWith('#'), query: match[1] ?? match[2] ?? '' }
    : undefined
}

function changeDraft() {
  updateCompletion()
  clearTimeout(saveTimer)
  saveTimer = setTimeout(() => void saveDraft().catch(report), 250)
}

function isVideoFile(file: File) {
  return file.type.startsWith('video/') || /\.(?:mp4|webm|mkv|mov|avi|m4v)$/i.test(file.name)
}

function isMediaFile(file: File) {
  return isVideoFile(file) || file.type.startsWith('image/')
    || /\.(?:png|jpe?g|gif|webp|bmp)$/i.test(file.name)
}

function mediaDropTarget(event: DragEvent): MediaTarget | undefined {
  if (!(event.target instanceof Element)) return
  const page = event.target.closest<HTMLElement>('[data-media-page]')
  if (!page) return outlines.value.length === 1 ? { pageId: outlines.value[0].page.id } : undefined
  const row = event.target.closest<HTMLElement>('[data-block-row]')
  const blockId = row ? Number(row.dataset.blockRow) : undefined
  const field = editor.value
  const range = field && blockId === editing.value && event.target.closest('.block-editor')
    ? field.selection()
    : undefined
  return { pageId: Number(page.dataset.mediaPage), blockId, range }
}

function pasteMedia(event: ClipboardEvent) {
  const field = editor.value
  const clipboard = event.clipboardData
  if (!field || !clipboard) return
  const block = editing.value === undefined ? undefined : currentBlock(editing.value)
  if (!block) return
  const clipboardFiles = Array.from(clipboard.files)
  // 在空块里粘贴 B 站或 YouTube 视频链接时，直接转换成可播放的视频块；块里已有文字时保持普通粘贴。
  const videoLink = clipboardFiles.length ? undefined : onlineVideoFromUrl(clipboard.getData('text/plain'))
  if (videoLink && !field.text().trim()) {
    event.preventDefault()
    const id = block.id
    void run(async () => {
      if (editing.value !== id) return
      draft.value = videoMarkup(videoLink.path, undefined, undefined, { addedAt: new Date().toISOString() })
      await saveDraft()
      closeEditor()
    })
    return
  }
  const files = (clipboardFiles.length ? clipboardFiles : Array.from(clipboard.items).flatMap((item) => {
    const file = item.kind === 'file' ? item.getAsFile() : null
    return file ? [file] : []
  })).filter(isMediaFile)
  if (!files.length && !clipboard.types.includes('Files')
    && (clipboard.getData('text/plain') || clipboard.getData('text/html'))) return

  event.preventDefault()
  importMedia(files, {
    pageId: block.page_id, blockId: block.id,
    range: field.selection(),
  }, true)
}

async function importVideo(file: File, fromClipboard: boolean) {
  notice.value = `正在导入 ${file.name || '视频'}…`
  if (fromClipboard) {
    const copied = await invoke<string | null>('copy_clipboard_video', { name: file.name, size: file.size })
    if (copied) return copied
  }
  const id = await invoke<number>('begin_video_import', { name: file.name, size: file.size })
  try {
    for (let start = 0; start < file.size; start += videoChunkSize) {
      const bytes = await file.slice(start, start + videoChunkSize).arrayBuffer()
      await invoke('append_video_import', bytes, { headers: { 'X-Video-Import': String(id) } })
      const percent = Math.floor((start + bytes.byteLength) / file.size * 100)
      notice.value = percent < 100 ? `正在导入 ${file.name}… ${percent}%` : `正在保存 ${file.name}…`
    }
    return await invoke<string>('finish_video_import', { id })
  } catch (cause) {
    await invoke('cancel_video_import', { id }).catch(() => {})
    throw cause
  }
}

function importMedia(files: File[], target: MediaTarget, fromClipboard = false) {
  void run(async () => {
    try {
      await saveDraft()
      const entries: string[] = []
      const addedAt = new Date().toISOString()
      const formatImage = (path: string) => imageMarkup(`![](${path})`, { align: 'left' }, { addedAt })
      for (const file of files) {
        if (isVideoFile(file)) entries.push(videoMarkup(await importVideo(file, fromClipboard), undefined, undefined, { addedAt }))
        else {
          const path = await invoke<string>('save_asset', await file.arrayBuffer())
          entries.push(formatImage(path))
        }
      }
      if (fromClipboard && !files.length) {
        const images = await invoke<string[]>('copy_clipboard_images')
        entries.push(...images.map(formatImage))
        const path = await invoke<string | null>('copy_clipboard_video', { name: null, size: null })
        if (path) entries.push(videoMarkup(path, undefined, undefined, { addedAt }))
      }
      if (!entries.length) return

      const block = target.blockId === undefined
        ? await invoke<Block>('create_block', {
          pageId: target.pageId, afterId: null,
          parentId: blockFocus.value?.pageId === target.pageId ? blockFocus.value.id : null,
        })
        : currentBlock(target.blockId)
      if (!block) return
      const markup = entries.join('\n')
      const content = target.range
        ? block.content.slice(0, target.range.start) + markup + block.content.slice(target.range.end)
        : [block.content, markup].filter(Boolean).join('\n')
      const saved = await invoke<Block>('update_block', { ...block, content })
      if (editing.value === block.id) closeEditor()
      if (target.blockId === undefined && blockFocus.value?.id === block.parent_id) blockFocus.value.collapsed = false
      replaceBlock(saved)
    } finally {
      notice.value = ''
    }
  })
}

watch(completion, async (value, _, onCleanup) => {
  let stale = false
  onCleanup(() => { stale = true })
  matches.value = []
  choice.value = 0
  if (!value) return
  try {
    const result = await invoke<Page[]>('find_pages', { query: value.query })
    if (!stale) matches.value = result.slice(0, 6)
  } catch (cause) {
    if (!stale) report(cause)
  }
})

async function complete(page: Page) {
  const item = completion.value
  if (!item) return
  const plainTag = item.tag && /^[\p{L}\p{M}\p{N}_-]+$/u.test(page.title)
  const text = plainTag ? `#${page.title}` : `${item.tag ? '#' : ''}[[${page.title}]]`
  const remainder = draft.value.slice(item.end)
  const tail = plainTag ? remainder : remainder.replace(/^\]\]/, '')
  draft.value = draft.value.slice(0, item.start) + text + tail
  completion.value = undefined
  const cursor = item.start + text.length
  if (editing.value !== undefined) await focusBlock(editing.value, cursor)
  clearTimeout(saveTimer)
  saveTimer = setTimeout(() => void saveDraft().catch(report), 250)
}

function assetSource(path: string) {
  if (assetDirectory.value) return convertFileSrc(assetDirectory.value + path.slice('assets/'.length))
}

function imageSource(path: string) {
  return isLocalImage(path) ? assetSource(path) : path
}

function updateBlockVideo(block: Block, video: VideoPart, width?: number, align = video.align, caption = video.caption) {
  void run(async () => {
    const fresh = currentBlock(block.id)
    const end = video.start + video.markup.length
    if (!fresh || fresh.content.slice(video.start, end) !== video.markup) return
    const markup = width === undefined ? '' : videoMarkup(video.path, width, align, { addedAt: video.addedAt, caption })
    const content = fresh.content.slice(0, video.start) + markup + fresh.content.slice(end)
    if (content !== fresh.content) replaceBlock(await invoke<Block>('update_block', { ...fresh, content }))
  })
}

function copyVideoLink(video: VideoPart) {
  void run(async () => {
    await navigator.clipboard.writeText(video.online ? onlineVideoPage(video.online) : video.path)
    notice.value = '已复制视频链接'
  })
}

function openOnlineVideo(video: VideoPart) {
  if (video.online) openMarkdownLink(onlineVideoPage(video.online))
}

// 内嵌原生播放器（带登录 Cookie）。同一时间只有一个，时间戳跳转优先控制它。
const nativeVideo = ref<{ blockId: number; online: OnlineVideo; start?: number; videoId?: number }>()
const nativeDock = ref<InstanceType<typeof NativePlayerDock>>()

function closeNativeVideo() {
  nativeVideo.value = undefined
}

async function showNative(blockId: number, online: OnlineVideo, start?: number) {
  const resource = await invoke<{ id: number; progress_ms: number | null; external_id: string; part: number } | null>('get_block_video', { blockId })
  const matched = resource?.external_id === online.id && resource.part === online.part ? resource : undefined
  nativeVideo.value = { blockId, online, videoId: matched?.id, start: start ?? (matched?.progress_ms ?? 0) / 1000 }
}

function openNativeVideo(block: Block, video: VideoPart) {
  const online = video.online
  if (online) void run(() => showNative(block.id, online))
}

function addTimestampNote(blockId: number, seconds: number) {
  void run(async () => {
    const video = currentBlock(blockId)
    if (!video) throw new Error('找不到视频所在的块')
    await addBlock(video.page_id, undefined, video.id)
    const markup = anchorMarkup({ start: Math.floor(seconds) })
    draft.value = markup
    if (editing.value !== undefined) await focusBlock(editing.value, markup.length)
    changeDraft()
  })
}

/** 视频块的直接子块里，以时间戳开头的笔记。 */
function timestampChildren(videoId: number) {
  const video = currentBlock(videoId)
  const blocks = notes.value.find(({ page }) => page.id === video?.page_id)?.blocks ?? []
  return blocks
    .filter((block) => block.parent_id === videoId)
    .sort((a, b) => a.position - b.position)
    .flatMap((block): VideoNote[] => {
      const body = taskText(block.content)
      const stamp = leadingTimestamp(body)
      return stamp ? [{ id: block.id, start: stamp.start, end: stamp.end, text: body.slice(stamp.markup.length).trim() }] : []
    })
}

const nativeNotes = computed(() => nativeVideo.value ? timestampChildren(nativeVideo.value.blockId) : [])
const savingVideoNote = ref(false)

/** 全屏播放时在右侧写的笔记：存成视频块的子块，按时间顺序插在对应位置。 */
async function saveVideoNote(videoId: number, seconds: number, text: string) {
  if (savingVideoNote.value) return
  savingVideoNote.value = true
  try {
    const video = currentBlock(videoId)
    if (!video) throw new Error('找不到视频所在的块')
    const before = timestampChildren(videoId).filter((note) => note.start <= seconds).pop()
    const created = await invoke<Block>('create_block', {
      pageId: video.page_id, afterId: before?.id ?? null, parentId: before ? null : videoId,
    })
    const content = `${anchorMarkup({ start: seconds })} ${text}`
    replaceBlock(await invoke<Block>('update_block', { ...created, content, day: localDay() }))
    if (video.collapsed) replaceBlock(await invoke<Block>('update_block', { ...video, collapsed: false }))
  } catch (cause) {
    report(cause)
  } finally {
    savingVideoNote.value = false
  }
}

function loginVideoSite(video: VideoPart) {
  const site = video.online?.platform
  if (!site) return
  void run(async () => {
    await invoke('open_site_login', { siteName: site })
    notice.value = '在新窗口登录后关闭它，视频会自动重新加载'
  })
}

function videoAncestor(block: Block) {
  const note = notes.value.find(({ page }) => page.id === block.page_id)
  let parentId = block.parent_id
  while (parentId !== null) {
    const parent = note?.blocks.find(({ id }) => id === parentId)
    if (!parent) return
    if (blockMarkdown(parent).videos.length) return parent
    parentId = parent.parent_id
  }
}

function seekVideo(block: Block, seconds: number) {
  void run(async () => {
    const parent = videoAncestor(block)
    if (parent && nativeVideo.value?.blockId === parent.id && nativeDock.value) {
      await nativeDock.value.seek(seconds)
      return
    }
    const online = parent && blockMarkdown(parent).videos[0]?.online
    // B站外链播放器锁清晰度，默认在应用内面板（完整视频页，带登录）里从这个时间点开始播
    if (parent && online?.platform === 'bilibili') {
      await showNative(parent.id, online, seconds)
      return
    }
    const player = parent && findPlayer(parent.id)
    // YouTube 嵌入播放器可直接控制；页面上没有展开时退回系统浏览器
    if (!player && online) {
      openMarkdownLink(onlineVideoPage(online, seconds))
      return
    }
    if (!player) throw new Error('请在页面中展开对应的视频')
    player.seekTo(seconds, true)
    player.element.scrollIntoView({ block: 'nearest' })
  })
}

function showImage(block: Block, image: ImagePart) {
  const rows = outlines.value.find(({ page }) => page.id === block.page_id)?.rows ?? []
  const images: { src: string; alt: string }[] = []
  let index = -1
  for (const row of rows) {
    for (const item of row.markdown.images) {
      const src = imageSource(item.path)
      if (!src) continue
      if (row.block.id === block.id && item.start === image.start) index = images.length
      images.push({ src, alt: item.alt })
    }
  }
  if (index >= 0) imageViewer.value = { images, index }
}

function openMarkdownLink(url: string) {
  void openUrl(url).catch(report)
}

function updateBlockImage(block: Block, image: ImagePart, layout?: ImageLayout, caption = image.caption) {
  void run(async () => {
    const fresh = currentBlock(block.id)
    if (!fresh) return
    const source = fresh.content
    const end = image.start + image.markup.length
    if (source.slice(image.start, end) !== image.markup) return
    const replacement = layout ? imageMarkup(image.baseMarkup, layout, { addedAt: image.addedAt, caption }) : ''
    const content = source.slice(0, image.start) + replacement + source.slice(end)
    if (content !== source) {
      replaceBlock(await invoke<Block>('update_block', { ...fresh, content }))
    }
  })
}

async function clipboardImage(src: string): Promise<Blob> {
  const response = await fetch(src)
  if (!response.ok) throw new Error('无法读取图片')
  const blob = await response.blob()
  if (blob.type === 'image/png') return blob

  const bitmap = await createImageBitmap(blob)
  try {
    const canvas = document.createElement('canvas')
    canvas.width = bitmap.width
    canvas.height = bitmap.height
    const context = canvas.getContext('2d')
    if (!context) throw new Error('无法转换图片')
    context.drawImage(bitmap, 0, 0)
    return await new Promise<Blob>((resolve, reject) => {
      canvas.toBlob((png) => png ? resolve(png) : reject(new Error('无法转换图片')), 'image/png')
    })
  } finally {
    bitmap.close()
  }
}

function copyBlockImage(image: ImagePart) {
  const src = imageSource(image.path)
  if (!src) return
  void run(async () => {
    if (!navigator.clipboard?.write || typeof ClipboardItem === 'undefined') {
      throw new Error('当前窗口不支持复制图片')
    }
    await navigator.clipboard.write([new ClipboardItem({ 'image/png': clipboardImage(src) })])
    notice.value = '已复制图片'
  })
}

function pageHeading(page: Page) {
  return page.journal_day ? formatJournalTitle(page.journal_day) : page.title
}

function olderJournals(cursor: string) {
  return invoke<JournalBatch>('list_journals_before', { cursor, limit: journalBatchSize })
}

async function load(target: View) {
  let loaded: Note[] = []
  let references: Reference[] = []
  let more = false
  if (target.kind === 'journals') {
    const day = localDay()
    const page = await invoke<Page>('get_or_create_journal', { day })
    const [today, older] = await Promise.all([
      invoke<Note>('load_page', { pageId: page.id }),
      olderJournals(day),
    ])
    todayId.value = page.id
    journalDay.value = day
    loaded = [today, ...older.notes]
    more = older.has_more
  }
  if (target.kind === 'page') {
    const [note, backlinks] = await Promise.all([
      invoke<Note>('load_page', { pageId: target.id }),
      invoke<Reference[]>('list_backlinks', { pageId: target.id }),
    ])
    loaded = [note]
    references = backlinks
  }
  if (target.kind === 'pages') pages.value = await invoke<PageIndexEntry[]>('list_page_index')
  if (target.kind === 'tasks') tasks.value = await invoke<Task[]>('list_tasks')
  if (target.kind === 'page') lastGraphPage.value = target.id
  if (preview.value) {
    preview.value = loaded.find(({ page }) => page.id === preview.value?.page.id) ?? preview.value
  }
  notes.value = loaded
  await loadDecor([...loaded.map(({ page }) => page.id), ...(preview.value ? [preview.value.page.id] : [])], true)
  closeBlockMenu(false)
  blockFocus.value = undefined
  clearDrag()
  selection.value = undefined
  closeDiscussion()
  entries.value = references
  hasMore.value = more
  view.value = target
}

async function refreshRecentPages() {
  recentPages.value = await invoke<Page[]>('list_recent_pages', { limit: 10 })
}

async function refreshPageMenus() {
  const result = await invoke<{ favorites: Page[]; trash: Page[] }>('list_page_menus')
  favorites.value = result.favorites
  trash.value = result.trash
}

function updatePreferences(values: Partial<Preferences>) {
  preferences.value = readPreferences({ ...preferences.value, ...values })
  localStorage.setItem(preferencesKey, JSON.stringify(preferences.value))
  if ('profile' in values) menuMessage.value = '本地显示名称已保存'
  if ('customCss' in values) menuMessage.value = '已应用自定义样式'
}

function syncSystemTheme(event: MediaQueryListEvent) {
  systemLight.value = event.matches
}

function syncCustomStyle(css: string) {
  if (!css) {
    customStyle?.remove()
    customStyle = undefined
    return
  }
  if (!customStyle) {
    customStyle = document.createElement('style')
    document.head.append(customStyle)
  }
  customStyle.textContent = css
}

function openWorkspaceAction(action: string) {
  if (action === 'AI 梳理本页') { openAi(); return }
  if (action === 'AI 设置') { aiSettingsRequest.value += 1; layout.value?.showAi(); return }
  if (busy.value) return
  const page = currentMenuPage.value
  menuPage.value = page
  menuMessage.value = ''
  menuFailure.value = ''
  if (action === '页面历史' || action === '备份与恢复') {
    void run(async () => {
      await finishEdit()
      menuAction.value = action
    })
    return
  }
  menuAction.value = action
}

function afterVersionRestore(id: number) {
  menuAction.value = undefined
  void run(async () => {
    preview.value = undefined
    await navigate({ kind: 'page', id })
    await Promise.all([refreshReviewCount(), refreshPageMenus()])
    notice.value = '已恢复页面，恢复前的内容可在页面历史中查看。'
  })
}

async function refreshWorkspaceGraphs() {
  const result = await invoke<{ active_id: number; graphs: { id: number; name: string }[] }>('list_workspace_graphs')
  graphId.value = result.active_id
  workspaceGraphs.value = result.graphs
  try {
    const data: unknown = JSON.parse(localStorage.getItem(queryKey.value) ?? '[]')
    reviewQueries.value = Array.isArray(data) ? data.filter((value): value is number => Number.isInteger(value)) : []
  } catch { reviewQueries.value = [] }
}

async function activateWorkspaceGraph(id: number) {
  if (id === graphId.value) return
  await invoke('switch_workspace_graph', { id })
  window.location.reload()
}

function switchWorkspaceGraph(id: number) {
  runMenu(async () => {
    await finishEdit()
    if (!menuAction.value) {
      try { await activateWorkspaceGraph(id) }
      catch (cause) { report(cause) }
    } else await activateWorkspaceGraph(id)
  })
}

function createWorkspaceGraph(name: string, files: File[]) {
  runMenu(async () => {
    await finishEdit()
    const pages = files.length ? (await Promise.all(files.map(readNoteFile))).flat() : null
    const id = await invoke<number>('create_workspace_graph', { name, pages, day: localDay() })
    await activateWorkspaceGraph(id)
  })
}

function runMenu(action: () => Promise<void>) {
  void run(async () => {
    menuFailure.value = ''
    menuMessage.value = ''
    try { await action() }
    catch (cause) { menuFailure.value = String(cause) }
  })
}

function confirmWorkspaceAction() {
  const action = menuAction.value
  const page = menuPage.value
  runMenu(async () => {
    await finishEdit()
    if (action === '导出图谱') {
      const exported = await invoke<Note[]>('export_note_graph')
      downloadText('logseq-first-notes.json', JSON.stringify({ format: transferFormat, pages: exported.map(flattenPage) }, null, 2), 'application/json')
    } else if (page && action === '添加收藏') {
      await invoke('set_page_favorite', { id: page.id, favorite: !isFavorite(page) })
      await refreshPageMenus()
    } else if (page && action === '删除本页') {
      await invoke('move_page_to_trash', { id: page.id, today: localDay() })
      if (preview.value?.page.id === page.id) preview.value = undefined
      if (lastGraphPage.value === page.id) lastGraphPage.value = undefined
      await navigate(view.value.kind === 'journals' ? { kind: 'journals' } : { kind: 'pages' })
      await Promise.all([refreshPageMenus(), refreshRecentPages(), refreshReviewCount()])
    } else if (page && (action === '导出页面' || action === '发布页面')) {
      const doc = flattenPage(await invoke<Note>('load_page', { pageId: page.id }))
      if (action === '发布页面') downloadText(doc.title + '.html', pageHtml(doc), 'text/html;charset=utf-8')
      else downloadText(doc.title + '.md', pageMarkdown(doc), 'text/markdown;charset=utf-8')
    }
    menuAction.value = undefined
  })
}

function restorePage(id: number) {
  runMenu(async () => {
    await invoke('restore_trashed_page', { id })
    if (view.value.kind === 'pages') pages.value = await invoke<PageIndexEntry[]>('list_page_index')
    if (view.value.kind === 'journals') await load({ kind: 'journals' })
    if (view.value.kind === 'tasks') tasks.value = await invoke<Task[]>('list_tasks')
    await Promise.all([refreshPageMenus(), refreshRecentPages(), refreshReviewCount()])
    menuMessage.value = '页面已恢复'
  })
}

async function readNoteFile(file: File): Promise<TransferPage[]> {
  const content = (await file.text()).replace(/^\uFEFF/, '')
  if (/\.json$/i.test(file.name)) {
    const archive = JSON.parse(content) as { format?: string; pages?: TransferPage[] }
    if (archive?.format !== transferFormat || !Array.isArray(archive.pages)) throw new Error('文件不是本应用导出的笔记图谱。')
    return archive.pages
  }
  if (!/\.(md|markdown|txt)$/i.test(file.name)) throw new Error('请选择 Markdown、纯文本或笔记图谱文件。')
  const title = file.name.replace(/\.(md|markdown|txt)$/i, '')
  if (!content.trim()) throw new Error('这个文件没有可导入的内容。')
  return [{ title, journal_day: null, blocks: [{ depth: 0, content }] }]
}

function importWorkspaceFile(file: File) {
  runMenu(async () => {
    await finishEdit()
    const imported = await readNoteFile(file)
    const count = await invoke<number>('import_note_pages', { pages: imported, day: localDay() })
    await load(view.value)
    await refreshReviewCount()
    menuMessage.value = `已导入 ${count} 个页面`
  })
}

async function recordRecentPage(pageId: number) {
  try {
    if (recentPages.value[0]?.id !== pageId) {
      await invoke('touch_recent_page', { pageId, now: Date.now() })
    }
    await refreshRecentPages()
  } catch (cause) {
    report(cause)
  }
}

function removeRecentPage(pageId: number) {
  void run(async () => {
    await invoke('remove_recent_page', { pageId })
    await refreshRecentPages()
  })
}

async function navigate(target: View, { index, track = false }: { index?: number; track?: boolean } = {}) {
  await finishEdit()
  if (target.kind === 'study') closeNativeVideo()
  await load(target)
  closeReview()
  if (target.kind !== 'tasks') taskFormOpen.value = false
  searchOpen.value = false
  if (index === undefined) {
    if (JSON.stringify(history[historyIndex]) !== JSON.stringify(target)) {
      history.splice(historyIndex + 1, history.length, target)
      historyIndex = history.length - 1
    }
  } else {
    historyIndex = index
  }
  await nextTick()
  document.querySelector('.content-scroll')?.scrollTo(0, 0)
  if (track && target.kind === 'page') await recordRecentPage(target.id)
}

function openPage(id: number) {
  void run(() => navigate({ kind: 'page', id }, { track: true }))
}

function openPreview(id: number, blockId?: number) {
  void run(async () => {
    const note = await invoke<Note>('load_page', { pageId: id })
    if (preview.value?.page.id !== id || previewBlockId.value !== blockId) previewFold.value.clear()
    previewBlockId.value = blockId
    preview.value = note
    await loadDecor([id])
    layout.value?.showPreview()
    await recordRecentPage(id)
  })
}

function navigateFromSidebar(label: string) {
  if (label === '记忆卡片') {
    openReview()
    return
  }
  const target: View = label === '日志' ? { kind: 'journals' }
    : label === '学习中心' ? { kind: 'study' }
    : label === '页面' ? { kind: 'pages' }
      : label === '任务' ? { kind: 'tasks' }
        : label === '图谱视角' ? { kind: 'graph' } : { kind: 'placeholder', label }
  void run(() => navigate(target))
}

function openByTitle(title: string) {
  void run(async () => {
    await finishEdit()
    const page = await invoke<Page>('open_page', { title })
    await navigate({ kind: 'page', id: page.id }, { track: true })
  })
}

function jumpToday() {
  void run(async () => {
    const day = localDay()
    const page = await invoke<Page>('get_or_create_journal', { day })
    todayId.value = page.id
    journalDay.value = day
    await navigate({ kind: 'page', id: page.id }, { track: true })
  })
}

function checkDayRollover() {
  const day = localDay()
  if (!ready.value || day === journalDay.value) return
  void run(async () => {
    if (view.value.kind === 'journals') {
      if (reviewOpen.value) await load({ kind: 'journals' })
      else await navigate({ kind: 'journals' })
    } else {
      const page = await invoke<Page>('get_or_create_journal', { day })
      todayId.value = page.id
      journalDay.value = day
      if (view.value.kind === 'tasks') tasks.value = await invoke<Task[]>('list_tasks')
    }
    if (reviewOpen.value) await loadReview()
  })
}

function adjacent(older: boolean) {
  void run(async () => {
    const day = notes.value[0]?.page.journal_day
    if (!day) return
    await finishEdit()
    const page = await invoke<Page | null>('adjacent_journal', { day, older })
    if (page) await navigate({ kind: 'page', id: page.id }, { track: true })
    else notice.value = older ? '没有更早的日志' : '没有更新的日志'
  })
}

function loadOlder() {
  const cursor = notes.value[notes.value.length - 1]?.page.journal_day
  if (!hasMore.value || !cursor || view.value.kind !== 'journals' || blockFocus.value || busy.value) return
  pendingOlderTrigger = undefined
  void run(async () => {
    const older = await olderJournals(cursor)
    notes.value.push(...older.notes)
    await loadDecor(older.notes.map(({ page }) => page.id))
    hasMore.value = older.has_more
  })
}

async function openSearch() {
  await run(async () => {
    await finishEdit()
    searchOpen.value = true
    await nextTick()
    searchPanel.value?.focus()
  })
}

function openSearchBlock(pageId: number, blockId: number) {
  void run(() => locateBlock(pageId, blockId))
}

function openReference(entry: Reference) {
  void run(async () => {
    await finishEdit()
    await invoke('reveal_block', { id: entry.block_id })
    await navigate({ kind: 'page', id: entry.page_id }, { track: true })
    const block = currentBlock(entry.block_id)
    if (block) await edit(block)
  })
}

async function addBlock(pageId: number, afterId?: number, childOf?: number) {
  await finishEdit()
  const focus = blockFocus.value
  const focusParent = focus?.pageId === pageId && (afterId === undefined || afterId === focus.id) ? focus.id : null
  const parentId = childOf ?? focusParent
  const block = await invoke<Block>('create_block', { pageId, afterId: parentId === null ? afterId ?? null : null, parentId })
  replaceBlock(block)
  if (focus && focus.id === parentId) {
    focus.collapsed = false
  } else if (childOf !== undefined) {
    const parent = currentBlock(childOf)
    if (parent?.collapsed) replaceBlock(await invoke<Block>('update_block', { ...parent, collapsed: false }))
  }
  await edit(block)
}

function changeBlock(block: Block, patch: Partial<Pick<Block, 'collapsed'>>) {
  if (blockFocus.value?.id === block.id && patch.collapsed !== undefined) {
    blockFocus.value.collapsed = patch.collapsed
    return
  }
  void run(async () => {
    await saveDraft()
    const fresh = currentBlock(block.id) ?? block
    replaceBlock(await invoke<Block>('update_block', { ...fresh, ...patch }))
  })
}

function handleBlockKey(event: KeyboardEvent, block: Block) {
  if (event.isComposing || event.keyCode === 229) return
  const key = event.key
  const primary = event.ctrlKey || event.metaKey
  if (!primary && !event.altKey && matches.value.length && completion.value) {
    if (key === 'ArrowUp' || key === 'ArrowDown') {
      event.preventDefault()
      choice.value = (choice.value + (key === 'ArrowDown' ? 1 : -1) + matches.value.length) % matches.value.length
      return
    }
    if (key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      const page = matches.value[choice.value]
      if (page) void complete(page)
      return
    }
  }
  if (key === 'Escape') {
    event.preventDefault()
    if (completion.value) completion.value = undefined
    else void run(finishEdit)
  } else if (primary && key === 'Enter') {
    event.preventDefault()
    const states = ['', 'TODO ', 'DOING ', 'DONE ']
    const prefix = taskPrefix(draft.value)
    draft.value = states[(states.indexOf(prefix) + 1) % states.length] + draft.value.slice(prefix.length)
    completion.value = undefined
    void run(saveDraft)
  } else if (primary && (key === 'ArrowUp' || key === 'ArrowDown')) {
    event.preventDefault()
    if (event.shiftKey) foldSubtrees([block], key === 'ArrowUp')
    else changeBlock(block, { collapsed: key === 'ArrowUp' })
  } else if (key === 'Enter' && !event.shiftKey && !event.altKey) {
    event.preventDefault()
    void run(() => addBlock(block.page_id, block.id))
  } else if (key === 'Tab' || (event.altKey && (key === 'ArrowUp' || key === 'ArrowDown'))) {
    event.preventDefault()
    const direction = key === 'Tab' ? (event.shiftKey ? 'outdent' : 'indent') : (key === 'ArrowUp' ? 'up' : 'down')
    if (blockFocus.value?.id === block.id || (blockFocus.value?.id === block.parent_id && direction === 'outdent')) return
    void run(async () => {
      await saveDraft()
      const blocks = await invoke<Block[]>('move_block', { id: block.id, direction })
      const note = notes.value.find((item) => item.page.id === block.page_id)
      if (note) note.blocks = blocks
      await focusBlock(block.id)
    })
  } else if (key === 'Backspace' && draft.value === '' && !block.marker) {
    const note = notes.value.find((item) => item.page.id === block.page_id)
    const rows = outlines.value.find((item) => item.page.id === block.page_id)?.rows ?? []
    if (!note || note.blocks.some((item) => item.parent_id === block.id)) return
    event.preventDefault()
    const index = rows.findIndex((row) => row.block.id === block.id)
    const neighbor = rows[index - 1]?.block ?? rows[index + 1]?.block
    void run(async () => {
      await finishEdit()
      await invoke('delete_block', { id: block.id })
      note.blocks = note.blocks.filter((item) => item.id !== block.id)
      for (const thread of note.threads) thread.block_ids = thread.block_ids.filter((id) => id !== block.id)
      if (discussion.value?.ids.includes(block.id)) {
        discussion.value.ids = discussion.value.ids.filter((id) => id !== block.id)
        if (!discussion.value.ids.length || discussion.value.threadId === undefined) closeDiscussion()
      }
      if (blockFocus.value?.id === block.id) await returnToPage()
      else if (neighbor) await edit(neighbor)
      else if (note.page.id === todayId.value) await addBlock(note.page.id)
    })
  }
}

async function locateBlock(pageId: number, id: number, editAfter = false) {
  await finishEdit()
  await invoke('reveal_block', { id })
  await navigate({ kind: 'page', id: pageId }, { track: true })
  highlightedBlock.value = id
  clearTimeout(highlightTimer)
  highlightTimer = setTimeout(() => { highlightedBlock.value = undefined }, 1600)
  document.querySelector(`[data-block-row="${id}"]`)?.scrollIntoView({ block: 'center' })
  const block = currentBlock(id)
  if (editAfter && block) await edit(block)
}

function toggleTask(id: number, marker: Marker) {
  void run(async () => {
    await finishEdit()
    const blocks = await invoke<Block[]>('set_blocks_marker', {
      blockIds: [id], marker: marker === 'DONE' ? 'TODO' : 'DONE',
    })
    blocks.forEach(replaceBlock)
    if (view.value.kind === 'tasks') tasks.value = await invoke<Task[]>('list_tasks')
  })
}

function updateTaskDate(task: Task, value: string | null) {
  void run(async () => {
    await invoke('set_task_dates', {
      id: task.block_id, scheduledDay: value, deadlineDay: task.deadline_day,
    })
    tasks.value = await invoke<Task[]>('list_tasks')
  })
}

function updateTaskTiming(task: Task, timing: TaskTiming, deadlineDay: string | null) {
  void run(async () => {
    replaceBlock(await invoke<Block>('set_task_timing', { id: task.block_id, timing, deadlineDay }))
    tasks.value = await invoke<Task[]>('list_tasks')
  })
}

async function checkTaskAlerts() {
  const now = Date.now()
  taskNow.value = now
  if (taskAlert.value) {
    if (!taskAlertBusy.value && !taskAlert.value.failed && now >= taskAlert.value.deadline_at) {
      taskAlert.value = { ...taskAlert.value, failed: true }
    }
    return
  }
  if (!preferences.value.taskReminders || !ready.value || disposed || busy.value || saving || checkingTaskAlert || imageViewer.value
    || dragging.value || document.querySelector('dialog:modal')) return
  checkingTaskAlert = true
  try {
    const alert = await invoke<TaskAlert | null>('next_task_alert', { now })
    if (!alert || disposed || busy.value || saving || imageViewer.value || dragging.value
      || document.querySelector('dialog:modal')) return
    taskAlertError.value = ''
    taskAlert.value = alert
    await nextTick()
    taskAlertDialog.value?.showModal()
  } catch (cause) {
    console.error(cause)
  } finally {
    checkingTaskAlert = false
  }
}

async function dismissTaskAlert(openTask = false) {
  const alert = taskAlert.value
  if (!alert || taskAlertBusy.value) return
  taskAlertBusy.value = true
  taskAlertError.value = ''
  try {
    await invoke('ack_task_alert', { alert })
    taskAlertDialog.value?.close()
    taskAlert.value = undefined
    if (openTask) await run(() => locateBlock(alert.page_id, alert.id))
  } catch (cause) {
    taskAlertError.value = String(cause)
  } finally {
    taskAlertBusy.value = false
  }
}

async function loadReview(preferred?: Block) {
  const day = localDay()
  if (reviewDay.value !== day) {
    reviewRetries.clear()
    retriedCards.clear()
  }
  const pageId = reviewScope.value
  const queue = await invoke<ReviewQueue>('review_queue', { day, newLimit: newCardLimit.value, pageId })
  const card = preferred ?? queue.blocks[0] ?? [...reviewRetries.values()].find(block => !pageId || block.page_id === pageId)
  const note = card ? await invoke<Note>('load_page', { pageId: card.page_id }) : undefined
  reviewDay.value = day
  review.value = queue
  if (pageId === null) reviewPending.value = queue.remaining
  reviewCard.value = card
  reviewNote.value = note
  answerShown.value = false
}

function openReview() {
  void run(async () => {
    await finishEdit()
    review.value = undefined
    reviewCard.value = undefined
    reviewOpen.value = true
    await nextTick()
    reviewDialog.value?.showModal()
    reviewPages.value = await invoke<Page[]>('find_pages', { query: '' })
    if (!reviewOptions.value.some(page => page.id === reviewScope.value)) reviewScope.value = null
    await loadReview()
  })
}

function closeReview() {
  if (reviewDialog.value?.open) reviewDialog.value.close()
  reviewOpen.value = false
  newQueryOpen.value = false
  cardFormOpen.value = false
}

function startPanelItem(kind: 'task' | 'card') {
  void run(async () => {
    creationPages.value = await invoke<Page[]>('list_page_choices')
    if (kind === 'task') taskFormOpen.value = true
    else {
      createdCardNotice.value = ''
      cardFormOpen.value = true
    }
  })
}

function savePanelItem(kind: 'task' | 'card',
  input: { destination: 'today' | 'new' | number; pageTitle: string; content: string; answer?: string }) {
  void run(async () => {
    const day = localDay()
    const pageId = input.destination === 'today'
      ? (await invoke<Page>('get_or_create_journal', { day })).id
      : typeof input.destination === 'number' ? input.destination : null
    const blocks = await invoke<Block[]>('create_panel_item', {
      item: {
        kind, pageId, pageTitle: input.destination === 'new' ? input.pageTitle : null,
        content: input.content, answer: input.answer ?? null, day,
      },
    })
    blocks.forEach(replaceBlock)
    if (kind === 'task') {
      taskFormOpen.value = false
      taskFilter.value = 'all'
      tasks.value = await invoke<Task[]>('list_tasks')
      notice.value = '任务已创建'
    } else {
      cardFormOpen.value = false
      if (reviewScope.value !== null && reviewScope.value !== blocks[0]?.page_id) reviewScope.value = null
      createdCardNotice.value = '卡片已创建'
      await loadReview()
      if (reviewScope.value !== null) await refreshReviewCount()
    }
  })
}

function applyReviewQuery() {
  const id = newQueryPage.value
  if (id === undefined) return
  if (!reviewQueries.value.includes(id)) {
    reviewQueries.value.push(id)
    localStorage.setItem(queryKey.value, JSON.stringify(reviewQueries.value))
  }
  reviewScope.value = id
  newQueryOpen.value = false
  void run(() => loadReview())
}

async function refreshReviewCount() {
  const queue = await invoke<ReviewQueue>('review_queue', { day: localDay(), newLimit: newCardLimit.value })
  reviewPending.value = queue.remaining
}

function gradeCard(rating: string) {
  const card = reviewCard.value
  if (!card || !answerShown.value) return
  void run(async () => {
    if (reviewDay.value !== localDay()) { await loadReview(); return }
    await invoke('rate_card', { id: card.id, day: reviewDay.value, now: Date.now(), rating })
    reviewRetries.delete(card.id)
    if (rating === 'again' && !retriedCards.has(card.id)) {
      retriedCards.add(card.id)
      reviewRetries.set(card.id, card)
    }
    await loadReview()
    if (reviewScope.value !== null) await refreshReviewCount()
  })
}

function undoReview() {
  void run(async () => {
    const card = await invoke<Block | null>('undo_card_review', { day: localDay(), pageId: reviewScope.value })
    if (card) {
      reviewRetries.delete(card.id)
      retriedCards.delete(card.id)
      await loadReview(card)
      if (reviewScope.value !== null) await refreshReviewCount()
    }
  })
}

function changeCardLimit() {
  newCardLimit.value = Math.min(100, Math.max(0, Math.trunc(Number(newCardLimit.value) || 0)))
  localStorage.setItem('logseq-first.new-card-limit', String(newCardLimit.value))
  void run(() => loadReview())
}

function exitStudyView() {
  const index = historyIndex - 1
  const target = history[index]
  if (target) void run(() => navigate(target, { index }))
  else navigateFromSidebar('日志')
}

function shortcuts(event: KeyboardEvent) {
  if (event.target instanceof HTMLElement && event.target.closest('dialog[aria-labelledby="course-heading"]')) return
  if (event.isComposing || event.defaultPrevented || !ready.value || imageViewer.value || taskAlert.value || menuAction.value) return
  const primary = event.ctrlKey || event.metaKey
  const key = event.key.toLowerCase()
  if (blockMenu.value || deleteBlocks.value.length) return
  if (reviewOpen.value) {
    if (event.target instanceof HTMLElement && event.target.closest('input, textarea, select, [contenteditable="true"]')) return
    if (event.target instanceof HTMLElement && !reviewDialog.value?.contains(event.target) && event.target !== document.body) return
    const card = reviewCard.value
    if (key === 'escape') closeReview()
    else if (primary && key === 'z') undoReview()
    else if (card && key === 'e' && !primary) void run(() => locateBlock(card.page_id, card.id, true))
    else if (card && key === ' ' && !answerShown.value && !(event.target instanceof HTMLButtonElement)) answerShown.value = true
    else if (/^[1-4]$/.test(key) && answerShown.value) gradeCard(ratings[Number(key) - 1].id)
    else return
    event.preventDefault()
    return
  }
  if (key === 'escape' && dragging.value) return
  if (searchOpen.value && key === 'escape') searchOpen.value = false
  else if (key === 'escape' && selection.value) selection.value = undefined
  else if (blockFocus.value && (key === 'escape' || (event.altKey && key === 'arrowleft') || (primary && key === '[')))
    void run(returnToPage)
  else if (primary && (key === 'arrowup' || key === 'arrowdown') && selectedRows.value.length && !searchOpen.value
    && !(event.target instanceof HTMLElement && event.target.closest('input, textarea, [contenteditable="true"]')))
    foldSubtrees(selectedRows.value.map(({ block }) => block), key === 'arrowup')
  else if (primary && key === 'c' && selectedRows.value.length && !searchOpen.value
    && !(event.target instanceof HTMLElement && event.target.closest('input, textarea, [contenteditable="true"]'))
    && !window.getSelection()?.toString()) copySelection()
  else if ((key === 'delete' || (primary && key === 'x')) && selectedRows.value.length && !searchOpen.value
    && !(event.target instanceof HTMLElement && event.target.closest('input, textarea, select, [contenteditable="true"]'))
    && !window.getSelection()?.toString()) {
    applyBlockAction(selectedRows.value.map(row => row.block), key === 'delete' ? 'delete' : 'cut')
  }
  else if (primary && event.shiftKey && key === 'a' && !searchOpen.value) openAi(selectedRows.value.map(row => row.block))
  else if (primary && key === 'j') navigateFromSidebar('日志')
  else if (primary && key === 'k') void openSearch()
  else if (primary && event.shiftKey && key === 't') navigateFromSidebar('任务')
  else if (primary && (key === '[' || key === ']')) {
    const index = historyIndex + (key === '[' ? -1 : 1)
    const target = history[index]
    if (target) void run(() => navigate(target, { index, track: true }))
  } else if (event.altKey && (key === 'arrowleft' || key === 'arrowright') && view.value.kind === 'page' && notes.value[0]?.page.journal_day) {
    adjacent(key === 'arrowleft')
  } else return
  event.preventDefault()
}

async function start() {
  await run(async () => {
    await refreshWorkspaceGraphs()
    await load({ kind: 'journals' })
    ready.value = true
    await refreshRecentPages()
    await refreshPageMenus().catch(report)
    await refreshReviewCount().catch(report)
  })
}

onMounted(() => {
  systemTheme.addEventListener('change', syncSystemTheme)
  syncCustomStyle(preferences.value.customCss)
  void appDataDir().then((directory) => {
    assetDirectory.value = directory.replace(/[\\/]+$/, '') + sep() + 'assets' + sep()
  }).catch(report)
  document.addEventListener('keydown', shortcuts)
  window.addEventListener('focus', checkDayRollover)
  window.addEventListener('focus', checkTaskAlerts)
  journalTimer = setInterval(checkDayRollover, 60_000)
  taskClockTimer = setInterval(checkTaskAlerts, 1000)
  observer = new IntersectionObserver((entries) => {
    const element = olderTrigger.value
    const matching = entries.filter(({ target }) => target === element)
    const entry = matching[matching.length - 1]
    if (!entry) return
    pendingOlderTrigger = entry.isIntersecting ? element : undefined
    if (pendingOlderTrigger) loadOlder()
  }, { root: document.querySelector('.content-scroll'), rootMargin: '0px 0px 400px' })
  void getCurrentWebviewWindow().listen<TrayAction>('tray-action', ({ payload }) => {
    pendingTrayAction.value = payload
  }).then((unlisten) => {
    if (disposed) unlisten()
    else unlistenTrayAction = unlisten
  }).catch(report)
  void listen<{ pageIds: number[] }>('notes-changed', ({ payload }) => {
    for (const id of payload.pageIds) externalPages.add(id)
    void refreshExternalPages()
  }).then((unlisten) => {
    if (disposed) unlisten()
    else unlistenNotesChanged = unlisten
  }).catch(report)
  for (const event of ['lan-synced', 'lan-error']) {
    void listen(event, () => { lanRefresh.value = true }).then(off => {
      if (disposed) off()
      else lanListeners.push(off)
    }).catch(report)
  }
  void start()
})
// 即使连接中断，已有部分页面可能成功写入。等待编辑、表单和评论完成，再重读当前视图。
watch([lanRefresh, ready, busy, editing, taskFormOpen, cardFormOpen, discussion], () => {
  if (!lanRefresh.value || !ready.value || busy.value || editing.value !== undefined
    || taskFormOpen.value || cardFormOpen.value || discussion.value) return
  lanRefresh.value = false
  void run(async () => {
    if (preview.value) preview.value = await invoke<Note>('load_page', { pageId: preview.value.page.id })
    await load(view.value)
    if (reviewOpen.value) await loadReview()
    await Promise.all([refreshReviewCount(), refreshPageMenus(), refreshRecentPages()])
    notice.value = '已重新读取本机图谱'
  })
})
watch([busy, editing], () => { void refreshExternalPages() })
watch([pendingTrayAction, busy, ready], async ([action, isBusy, isReady]) => {
  if (!action || isBusy || (!isReady && action !== 'tray-exit')) return
  pendingTrayAction.value = undefined
  switch (action) {
    case 'tray-today':
      jumpToday()
      break
    case 'tray-tasks':
      navigateFromSidebar('任务')
      break
    case 'tray-search':
      await openSearch()
      break
    case 'tray-exit': {
      const appWindow = getCurrentWebviewWindow()
      await run(async () => {
        await finishEdit()
        await appWindow.destroy()
      })
      if (error.value) {
        await appWindow.unminimize().then(() => appWindow.show()).then(() => appWindow.setFocus()).catch(report)
      }
      break
    }
  }
})
watch(olderTrigger, (element, old) => {
  if (old) observer?.unobserve(old)
  if (element) observer?.observe(element)
})
watch(() => preferences.value.customCss, syncCustomStyle)
watch(busy, (isBusy) => {
  if (!isBusy && pendingOlderTrigger && pendingOlderTrigger === olderTrigger.value) loadOlder()
}, { flush: 'post' })
onUnmounted(() => {
  systemTheme.removeEventListener('change', syncSystemTheme)
  customStyle?.remove()
  disposed = true
  unlistenTrayAction?.()
  unlistenNotesChanged?.()
  lanListeners.forEach(off => off())
  observer?.disconnect()
  window.removeEventListener('focus', checkDayRollover)
  window.removeEventListener('focus', checkTaskAlerts)
  clearInterval(journalTimer)
  clearInterval(taskClockTimer)
  clearTimeout(highlightTimer)
  document.removeEventListener('keydown', shortcuts)
  void saveDraft().catch(report)
})
</script>

<template>
  <Layout ref="layout" :active-nav="activeNav" :recent-items="recentItems" :recent-busy="busy" :has-preview="Boolean(preview)"
    :review-pending="preferences.cardBadge ? reviewPending : 0" :favorite-items="favoriteItems"
    :has-page-actions="Boolean(currentMenuPage)" :current-favorite="isFavorite(currentMenuPage)" :light-theme="lightTheme"
    :accent="lightTheme && preferences.accent === defaults.accent ? '#246b79' : preferences.accent"
    :editor-font="editorFont" :editor-size="preferences.fontSize" :global-font="preferences.globalFont"
    :graph-name="workspaceGraphName" :graphs="workspaceGraphs" :graph-id="graphId"
    @navigate="navigateFromSidebar" @search="openSearch" @open-recent="openPage"
    @preview-recent="openPreview" @remove-recent="removeRecentPage" @menu-action="openWorkspaceAction" @switch-graph="switchWorkspaceGraph">
    <template #right="{ activeTab }">
      <section v-if="activeTab === '页面图谱'" class="page-graph-panel" aria-label="页面图谱">
        <header>
          <button type="button" class="graph-panel-title" :aria-expanded="!graphCollapsed"
            @click="graphCollapsed = !graphCollapsed">
            <svg viewBox="0 0 12 12" aria-hidden="true"><path :d="graphCollapsed ? 'M4 2l4 4-4 4' : 'M2 4l4 4 4-4'"/></svg>
            页面图谱
          </button>
          <div class="actions">
            <button type="button" title="切换图谱宽度" aria-label="切换图谱宽度" @click="layout?.expandGraph()">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 6V3h3m4 0h3v3m0 4v3h-3m-4 0H3v-3"/></svg>
            </button>
            <button type="button" title="关闭页面图谱" aria-label="关闭页面图谱" @click="layout?.closeGraph()">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 4 8 8m0-8-8 8"/></svg>
            </button>
          </div>
        </header>
        <template v-if="!graphCollapsed">
          <GraphView v-if="graphPageId !== undefined" :root="graphPageId" @open="openPage" />
          <p v-else class="note-help muted">打开一个页面即可查看它的连接。</p>
        </template>
      </section>
      <section v-if="activeTab === '页面预览' && preview" class="side-preview" aria-label="页面预览">
        <header>
          <h2>{{ pageHeading(preview.page) }}</h2>
          <button type="button" class="preview-close" title="关闭预览" aria-label="关闭预览" @click="preview = undefined">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 4 8 8m0-8-8 8" /></svg>
          </button>
        </header>
        <button type="button" class="preview-open" @click="previewBlockId === undefined ? openPage(preview.page.id)
          : openBlockReference(previewBlockId)">在主区域打开</button>
        <p v-if="!previewRows.length" class="muted">此页面暂无内容</p>
        <ul v-else>
          <li v-for="{ block, depth, markdown, hasChildren, collapsed } in previewRows" :key="block.id"
            :style="{ marginInlineStart: Math.min(depth, 7) * 12 + 'px' }">
            <button v-if="hasChildren" type="button" class="preview-fold" :aria-expanded="!collapsed"
              :aria-label="collapsed ? '展开预览子块' : '折叠预览子块'" @click="previewFold.set(block.id, !collapsed)">
              <svg viewBox="0 0 12 12" aria-hidden="true"><path :d="collapsed ? 'M4 2l4 4-4 4' : 'M2 4l4 4 4-4'" /></svg>
            </button>
            <div class="preview-block">
              <span v-if="block.marker" class="marker">{{ block.marker }}</span>
              <MarkdownContent class="block-text" :markdown="markdown" :open-page="openByTitle" :open-link="openMarkdownLink"
                :open-block="openBlockReference">
                <template #image="{ image }">
                  <img v-if="imageSource(image.path)" :src="imageSource(image.path)" :alt="image.alt" loading="lazy" />
                </template>
                <template #video="{ video }">
                  <VideoPlayer v-if="video.online || assetSource(video.path)" class="preview-video"
                    :src="video.online ? undefined : assetSource(video.path)" :online="video.online" />
                </template>
              </MarkdownContent>
            </div>
          </li>
        </ul>
      </section>
      <nav v-if="activeTab === '目录' && outlines.length" class="note-outline" aria-label="日志目录">
        <button v-for="outline in outlines" :key="outline.page.id" type="button"
          @click="openPage(outline.page.id)">
          {{ pageHeading(outline.page) }}
        </button>
      </nav>
      <WorkspaceHelp v-if="activeTab === '帮助'" />
      <AiPanel v-show="activeTab === 'AI'" :scope="aiScope" :settings-request="aiSettingsRequest"
        :current-page="currentMenuPage" @inserted="afterAiInsert" />
    </template>

    <div class="notes" :class="{ 'single-note-drop': outlines.length === 1, 'page-index-content': view.kind === 'pages' || view.kind === 'study',
      'graph-content': view.kind === 'graph' }"
      @dragstart="startDrag" @dragover.capture="dragOver" @dragleave="dragLeave"
      @drop.capture="dropBlock" @dragend="endDrag">
      <WorkspaceDialog :action="menuAction" :page="menuPage" :favorite="isFavorite(menuPage)"
        @version-restored="afterVersionRestore"
        :trash="trash" :preferences="preferences" :busy="busy" :message="menuMessage" :failure="menuFailure"
        :graphs="workspaceGraphs" :graph-id="graphId"
        @close="menuAction = undefined" @confirm="confirmWorkspaceAction" @restore="restorePage"
        @change="updatePreferences" @import="importWorkspaceFile"
        @create-graph="createWorkspaceGraph" @switch-graph="switchWorkspaceGraph" />
      <BlockMenu v-if="blockMenu" :x="blockMenu.x" :y="blockMenu.y" :multiple="blockMenu.blocks.length > 1"
        @action="chooseBlockMenu" @close="closeBlockMenu()" />
      <dialog ref="deleteDialog" class="task-alert-dialog" aria-labelledby="block-delete-title"
        @cancel.prevent="!busy && closeDeleteBlocks()">
        <template v-if="deleteBlocks.length">
          <h2 id="block-delete-title">删除所选块</h2>
          <p>将删除所选的 {{ deleteBlocks.length }} 个块，以及它们的子块。</p>
          <p v-if="blockDeleteError" class="error" role="alert">{{ blockDeleteError }}</p>
          <div class="actions">
            <button type="button" :disabled="busy" @click="closeDeleteBlocks">取消</button>
            <button type="button" :disabled="busy" @click="confirmDeleteBlocks">确认删除</button>
          </div>
        </template>
      </dialog>
      <NativePlayerDock v-if="nativeVideo" ref="nativeDock" :key="nativeVideo.blockId" :online="nativeVideo.online"
        :start="nativeVideo.start" :video-id="nativeVideo.videoId" :graph-id="graphId" @close="closeNativeVideo" @error="report"
        :notes="nativeNotes" :saving="savingVideoNote"
        @record="addTimestampNote(nativeVideo.blockId, $event)"
        @note="(seconds, text) => nativeVideo && saveVideoNote(nativeVideo.blockId, seconds, text)" />
      <ImageViewer v-if="imageViewer" :images="imageViewer.images" :start-index="imageViewer.index"
        @close="imageViewer = undefined" />
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <p v-if="notice" role="status">{{ notice }}</p>
      <template v-if="!ready">
        <p v-if="busy" role="status">正在打开日志…</p>
        <button v-else type="button" @click="start">重试</button>
      </template>

      <WorkspaceSearch v-if="searchOpen" ref="searchPanel" :key="graphId"
        @close="searchOpen = false" @page="openPage" @block="openSearchBlock" @create="openByTitle" />

      <template v-if="ready">
        <div v-if="!blockFocus && view.kind === 'page' && notes[0]?.page.journal_day" class="actions journal-nav" aria-label="日志导航">
          <button type="button" @click="jumpToday">今天</button>
          <button type="button" @click="adjacent(true)">上一篇</button>
          <button type="button" @click="adjacent(false)">下一篇</button>
          <button type="button" @click="navigateFromSidebar('日志')">日志流</button>
        </div>

        <article v-for="outline in outlines" :key="outline.page.id" class="note" :data-media-page="outline.page.id">
          <nav v-if="blockFocus" class="block-breadcrumb" aria-label="块路径">
            <button type="button" @click="run(returnToPage)">{{ pageHeading(outline.page) }}</button>
            <template v-for="ancestor in focusAncestors" :key="ancestor.id">
              <span aria-hidden="true">/</span>
              <button type="button" @click="focusOutline(ancestor)">{{ ancestor.content.split('\n')[0] || '空白块' }}</button>
            </template>
          </nav>
          <PageProperties v-else :decor="pageStyle(outline.page.id)" :busy="busy" @save="savePageStyle(outline.page.id, $event)">
            <h1 v-if="view.kind === 'page'">
              <span v-if="pageStyle(outline.page.id).icon" class="page-icon">{{ pageStyle(outline.page.id).icon }}</span>
              {{ pageHeading(outline.page) }}
            </h1>
            <h2 v-else>
              <button class="date-title" type="button" @click="openPage(outline.page.id)">
                <span v-if="pageStyle(outline.page.id).icon" class="page-icon">{{ pageStyle(outline.page.id).icon }}</span>
                {{ pageHeading(outline.page) }}
              </button>
            </h2>
          </PageProperties>
          <div v-if="!blockFocus && dragging?.pageId === outline.page.id" class="page-drop-slot">
            <div class="page-drop-zone page-drop-start" :class="{ 'drop-active': dragging.landing?.kind === 'page-start' }"
              data-page-drop="start" :data-drop-page="outline.page.id" aria-hidden="true"></div>
          </div>
          <template v-for="{ block, depth, hasChildren, collapsed, markdown } in outline.rows" :key="block.id">
          <div v-if="selectedRows[0]?.block.id === block.id" class="selection-actions" role="group" aria-label="所选块操作">
            <span class="muted" aria-live="polite">已选 {{ selectedRows.length }} 块</span>
            <button type="button" :disabled="busy" @click="copySelection">复制</button>
            <button type="button" :disabled="busy" @click="setSelectionMarker('TODO')">设为待办</button>
            <button type="button" :disabled="busy" @click="setSelectionMarker('DONE')">标记完成</button>
            <button type="button" :disabled="busy" @click="openAi(selectedRows.map(({ block }) => block))">AI 梳理</button>
            <button type="button" :disabled="busy" @click="startDiscussion">添加评论</button>
            <button type="button" :disabled="busy" @click="foldSubtrees(selectedRows.map(({ block }) => block), true)">折叠子块</button>
            <button type="button" :disabled="busy" @click="foldSubtrees(selectedRows.map(({ block }) => block), false)">展开子块</button>
            <button type="button" :disabled="busy" @click="selection = undefined">取消选中</button>
          </div>
          <div class="block" :class="{ 'block-selected': selection?.ids.includes(block.id),
            'block-highlighted': highlightedBlock === block.id,
            'block-discussed': discussionEnd !== undefined && !discussionCollapsed && discussion?.ids.includes(block.id),
            'block-dragging': dragging?.subtreeIds.has(block.id) }"
            :style="{ '--depth': Math.min(depth, 12) }" :data-block-color="blockStyle(block.id).color ?? undefined"
            @contextmenu.prevent="showBlockMenu($event, block)"
            :data-block-row="block.id" :data-drop-page="outline.page.id"
            :data-expanded-children="hasChildren && !collapsed ? '' : undefined"
            :data-drop="dragging?.landing?.blockId === block.id ? dragging.landing.kind : undefined">
            <button v-if="hasChildren" class="bullet fold" type="button" :aria-expanded="!collapsed"
              :disabled="busy"
              :aria-label="collapsed ? '展开子块' : '折叠子块'"
              @click="changeBlock(block, { collapsed: !collapsed })">
              <svg viewBox="0 0 12 12" aria-hidden="true"><path :d="collapsed ? 'M4 2l4 4-4 4' : 'M2 4l4 4 4-4'" /></svg>
            </button>
            <span v-else class="fold-space" aria-hidden="true"></span>
            <button class="bullet dot" type="button" :disabled="busy" aria-label="进入块，按住 Ctrl 或 Shift 可选择块"
              :class="{ 'dot-collapsed': hasChildren && collapsed, 'dot-numbered': blockStyle(block.id).numbered }"
              :draggable="!busy && blockFocus?.id !== block.id" title="点击进入块，拖动可移动块"
              :aria-pressed="selection?.ids.includes(block.id) ?? false"
              @click="activateBlockDot($event, block)">{{ blockStyle(block.id).numbered ? (block.position + 1) + '.' : '' }}</button>
            <span v-if="blockStyle(block.id).icon" class="block-icon">{{ blockStyle(block.id).icon }}</span>
            <template v-if="block.marker && (editing !== block.id || taskPrefix(draft))">
              <input type="checkbox" class="task-check" :class="{ 'task-doing': block.marker === 'DOING' }"
                :aria-label="block.marker === 'DONE' ? '重新打开任务' : '完成任务'"
                :title="block.marker === 'DOING' ? '进行中' : block.marker === 'DONE' ? '已完成' : '未开始'"
                :checked="block.marker === 'DONE'" :disabled="busy"
                @click.stop.prevent="toggleTask(block.id, block.marker)" />
              <span v-if="taskPriority(block.content)" class="marker">{{ taskPriority(block.content) }}</span>
            </template>
            <div class="block-body">
              <template v-if="editing === block.id">
                <div class="block-text block-text-editing" :data-block-heading="blockStyle(block.id).heading ?? undefined"
                  :class="{ 'task-done': taskPrefix(draft) === 'DONE ' }">
                  <BlockEditor :ref="(node) => { if (node) editor = node as unknown as BlockEditorHandle }" v-model="draft"
                    :block-id="block.id" :readonly="busy"
                    @input="changeDraft" @selection="updateCompletion" @paste="pasteMedia"
                    @blur="completion = undefined; saveDraft().catch(report)"
                    @keydown="handleBlockKey($event, block)" />
                </div>
                <ul v-if="completion && matches.length" class="completion results" aria-label="页面补全">
                  <li v-for="(page, index) in matches" :key="page.id">
                    <button type="button" :class="{ chosen: index === choice }"
                      @mousedown.prevent @click="complete(page)">{{ page.title }}</button>
                  </li>
                </ul>
              </template>
              <div v-else class="block-text" :data-block-heading="blockStyle(block.id).heading ?? undefined"
                :role="blockStyle(block.id).heading ? 'heading' : undefined" :aria-level="blockStyle(block.id).heading ?? undefined"
                :class="{ 'block-text-editable': !markdown.images.length && !markdown.videos.length,
                'task-done': block.marker === 'DONE' }"
                @click="!markdown.images.length && !markdown.videos.length && run(() => edit(block, { x: $event.clientX, y: $event.clientY }))">
                <MarkdownContent :markdown="markdown" :open-page="openByTitle" :open-link="openMarkdownLink" :open-block="openBlockReference"
                  :seek-video="markdown.hasTimestamp && videoAncestor(block) ? (seconds) => seekVideo(block, seconds) : undefined">
                  <template #image="{ image }">
                    <BlockImage :src="imageSource(image.path)" :alt="image.alt" :width="image.width" :align="image.align"
                      :added-at="image.addedAt" :caption="image.caption" :disabled="busy" @preview="showImage(block, image)"
                      @resize="updateBlockImage(block, image, { align: image.align, width: $event })"
                      @align="updateBlockImage(block, image, { align: $event, width: image.width })"
                      @caption="updateBlockImage(block, image, image, $event)"
                      @copy="copyBlockImage(image)" @remove="updateBlockImage(block, image)" />
                  </template>
                  <template #video="{ video }">
                    <BlockVideo :src="video.online ? undefined : assetSource(video.path)" :online="video.online"
                      :graph-id="graphId"
                      @screenshot="(seconds,body)=>saveVideoNote(block.id,seconds,body)"
                      :player-key="video === markdown.videos[0] ? block.id : undefined"
                      :width="video.width" :align="video.align"
                      :added-at="video.addedAt" :caption="video.caption"
                      :disabled="busy" :block-dragging="Boolean(dragging)"
                      @resize="updateBlockVideo(block, video, $event)"
                      @align="updateBlockVideo(block, video, video.width, $event)"
                      @caption="updateBlockVideo(block, video, video.width, video.align, $event)"
                      @copy="copyVideoLink(video)" @open="openOnlineVideo(video)" @login="loginVideoSite(video)" @native="openNativeVideo(block, video)" @remove="updateBlockVideo(block, video)" />
                  </template>
                </MarkdownContent>
                <button v-if="!markdown.images.length && !markdown.videos.length" class="edit-button visually-hidden"
                  type="button" @click.stop="run(() => edit(block))">
                  编辑块
                </button>
              </div>
              <div v-if="blockStyle(block.id).reactions.length" class="block-reactions" aria-label="块反应">
                <button v-for="reaction in blockStyle(block.id).reactions" :key="reaction" type="button"
                  :title="'移除反应 ' + reaction" aria-pressed="true" :disabled="busy"
                  @click.stop="applyBlockAction([block], 'reaction', reaction)">{{ reaction }} 1</button>
              </div>
            </div>
            <div v-if="threadsByBlock.has(block.id) || markdown.images.length || markdown.videos.length" class="thread-links"
              :class="{ 'image-row-actions': markdown.images.length || markdown.videos.length }">
              <button v-if="markdown.images.length || markdown.videos.length" type="button" class="add-image-child"
                aria-label="新增子块" title="新增子块" :disabled="busy"
                @click="run(() => addBlock(block.page_id, undefined, block.id))">
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8h10M8 3v10" /></svg>
              </button>
              <button v-for="(thread, index) in threadsByBlock.get(block.id)" :key="thread.id" type="button"
                :disabled="busy" :aria-expanded="discussionEnd !== undefined && discussion?.threadId === thread.id && !discussionCollapsed"
                @click="openDiscussion(block.page_id, thread)">
                {{ (threadsByBlock.get(block.id)?.length ?? 0) > 1 ? `评论 ${index + 1}` : '评论' }}
              </button>
            </div>
            <button class="block-more" type="button" aria-label="块操作" title="块操作" :disabled="busy"
              @click.stop="showBlockMenu($event, block)">
              <svg viewBox="0 0 20 20" aria-hidden="true"><circle cx="4" cy="10" r="1.4"/><circle cx="10" cy="10" r="1.4"/><circle cx="16" cy="10" r="1.4"/></svg>
            </button>
          </div>
          <section v-if="discussion && discussionEnd === block.id" class="discussion" aria-label="块评论"
            :class="{ 'discussion-collapsed': discussionCollapsed }"
            :data-comment-for="block.id" :data-drop-page="outline.page.id">
            <button class="discussion-toggle" type="button" :aria-expanded="!discussionCollapsed"
              :aria-label="discussionCollapsed ? '展开评论' : '折叠评论'" :disabled="busy"
              @click="discussionCollapsed = !discussionCollapsed">
              <svg viewBox="0 0 16 16" aria-hidden="true">
                <path d="M3 3.5h10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H7l-3.5 2v-2H3a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1Z" />
              </svg>
            </button>
            <button v-if="discussionCollapsed" class="discussion-summary" type="button" aria-expanded="false"
              :disabled="busy" @click="discussionCollapsed = false">
              <strong>{{ discussion.comments.length ? `${discussion.comments.length} 条评论` : '评论草稿' }}</strong>
              <template v-if="latestComment">
                <span class="muted"> · 最新</span>
                <time class="muted" :datetime="commentDateTime(latestComment.created_at)"
                  :title="commentTime(latestComment.created_at, commentDate)">{{ commentTime(latestComment.created_at) }}</time>
              </template>
            </button>
            <div v-else class="discussion-header">
              <strong>{{ discussion.threadId === undefined ? '添加评论' : '评论' }}</strong>
              <span class="muted">关联 {{ discussion.ids.length }} 块<span v-if="discussion.comments.length"> · {{ discussion.comments.length }} 条评论</span></span>
            </div>
            <div v-show="!discussionCollapsed">
            <ol v-if="discussion.comments.length" class="comments">
              <li v-for="comment in discussion.comments" :key="comment.id">
                <time class="muted" :datetime="commentDateTime(comment.created_at)"
                  :title="commentTime(comment.created_at, commentDate)">{{ commentTime(comment.created_at) }}</time>
                <p>{{ comment.body }}</p>
              </li>
            </ol>
            <form class="comment-form" @submit.prevent="submitComment">
              <textarea :ref="(node) => { if (node) commentInput = node as HTMLTextAreaElement }"
                v-model="commentDraft" rows="2" :readonly="busy" aria-label="评论内容"
                :placeholder="discussion.threadId === undefined ? '写下对这些块的评论…' : '回复…'"></textarea>
              <button type="submit" :disabled="busy || !commentDraft.trim()">发送</button>
            </form>
            </div>
          </section>
          </template>
          <div class="page-drop-slot">
            <div v-if="!blockFocus && dragging?.pageId === outline.page.id" class="page-drop-zone page-drop-end"
              :class="{ 'drop-active': dragging.landing?.kind === 'page-end' }"
              data-page-drop="end" :data-drop-page="outline.page.id" aria-hidden="true"></div>
            <button class="add-block" type="button" @click="run(() => addBlock(outline.page.id))">
              {{ blockFocus ? '＋ 新建子块' : '＋ 新建块' }}
            </button>
          </div>
        </article>

        <button v-if="hasMore && !blockFocus" :key="`${journalDay}:${notes.length}`" ref="olderTrigger" type="button"
          :disabled="busy" @click="loadOlder">加载更早的日志</button>

        <PageIndex v-if="view.kind === 'pages'" :pages="pages" @open="openPage" @preview="openPreview" @create="openSearch" />
        <StudyCenter v-if="view.kind === 'study'" :graph-id="graphId" :asset-source="assetSource"
          @settings="openWorkspaceAction('AI 设置')"
          :import-video="importVideo" :notice="notice" @busy="busy = $event; notice = ''"
          @locate="openSearchBlock" @cards="refreshReviewCount" @review="openReview" />
        <GraphView v-if="view.kind === 'graph'" @open="openPage" @exit="exitStudyView" />

        <section v-if="view.kind === 'tasks'" aria-label="任务面板">
          <h1>任务</h1>
          <div class="actions study-tools">
            <button type="button" :disabled="busy || taskFormOpen" @click="startPanelItem('task')">＋ 新增任务</button>
            <label>筛选 <select v-model="taskFilter">
              <option value="all">全部</option><option value="TODO">未开始</option>
              <option value="DOING">进行中</option><option value="DONE">已完成</option>
              <option value="today">今天该做</option><option value="completedToday">今天完成</option>
            </select></label>
          </div>
          <PanelItemForm v-if="taskFormOpen" kind="task" :pages="creationPages" :today-id="todayId"
            :busy="busy" @save="savePanelItem('task', $event)" @cancel="taskFormOpen = false" />
          <p v-if="!taskGroups.size" class="muted">当前筛选下没有任务</p>
          <details v-for="[id, group] in taskGroups" :key="id" class="task-group" open>
            <summary>{{ group.title }} <span class="muted">{{ group.rows.length }}</span></summary>
            <ul>
              <li v-for="task in group.rows" :key="task.block_id" class="task-list-row">
                <input type="checkbox" class="task-check" :class="{ 'task-doing': task.marker === 'DOING' }"
                  :checked="task.marker === 'DONE'" :aria-label="task.marker === 'DONE' ? '重新打开任务' : '完成任务'"
                  :disabled="busy" @click.prevent="toggleTask(task.block_id, task.marker)" />
                <button type="button" class="task-link" :class="{ 'task-done': task.marker === 'DONE' }"
                  @click="run(() => locateBlock(task.page_id, task.block_id))">
                  {{ taskText(task.content).split('\n')[0] || '空白任务' }}
                </button>
                <span v-if="taskPriority(task.content)" class="marker">{{ taskPriority(task.content) }}</span>
                <span v-if="task.children" class="muted" title="子任务进度">{{ task.done }}/{{ task.children }}</span>
                <TaskTimingEditor :task="task" :busy="busy" :now="taskNow"
                  @schedule="updateTaskDate(task, $event)" @save="(timing, day) => updateTaskTiming(task, timing, day)" />
              </li>
            </ul>
          </details>
        </section>

        <dialog ref="taskAlertDialog" class="task-alert-dialog" aria-labelledby="task-alert-title"
          @cancel.prevent="dismissTaskAlert()">
          <template v-if="taskAlert">
            <h2 id="task-alert-title" :class="{ 'alert-failed': taskAlert.failed }">
              {{ taskAlert.failed ? '任务失败 · 已超过截止时间' : '任务即将截止' }}
            </h2>
            <p>{{ taskText(taskAlert.content) }}</p>
            <p class="muted">
              {{ taskAlert.failed ? '截止于 ' + deadlineInput(taskAlert.deadline_at).replace('T', ' ')
                : '剩余 ' + countdown(taskAlert.deadline_at - taskNow) }}
            </p>
            <p v-if="taskAlertError" class="error" role="alert">{{ taskAlertError }}</p>
            <div class="actions">
              <button type="button" :disabled="taskAlertBusy" @click="dismissTaskAlert(true)">查看任务</button>
              <button type="button" :disabled="taskAlertBusy" @click="dismissTaskAlert()">知道了</button>
            </div>
          </template>
        </dialog>

        <dialog ref="reviewDialog" class="review-dialog" aria-labelledby="review-title" @cancel.prevent="closeReview">
          <template v-if="reviewOpen">
          <header class="review-dialog-header">
            <h2 id="review-title" tabindex="-1" autofocus>记忆卡片</h2>
            <button type="button" aria-label="关闭记忆卡片" title="关闭记忆卡片" @click="closeReview">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 4 8 8m0-8-8 8" /></svg>
            </button>
          </header>
          <div class="actions study-tools review-toolbar">
            <select v-model="reviewScope" aria-label="卡片查询" :disabled="busy"
              @change="run(() => loadReview())">
              <option :value="null">全部卡片</option>
              <option v-for="page in reviewOptions" :key="page.id" :value="page.id">{{ pageHeading(page) }}</option>
            </select>
            <button type="button" :disabled="busy" :aria-expanded="newQueryOpen" @click="newQueryOpen = !newQueryOpen">＋ 添加查询</button>
            <button type="button" :disabled="busy || cardFormOpen" @click="startPanelItem('card')">＋ 新增卡片</button>
            <span v-if="review" class="muted" aria-label="已复习 / 总数">
              {{ review.reviewed }}/{{ review.reviewed + review.remaining + [...reviewRetries.values()].filter(block => !reviewScope || block.page_id === reviewScope).length }}
            </span>
          </div>
          <form v-if="newQueryOpen" class="actions study-tools" @submit.prevent="applyReviewQuery">
            <label>按页面复习 <select v-model="newQueryPage">
              <option :value="undefined" disabled>选择页面</option>
              <option v-for="page in reviewPages" :key="page.id" :value="page.id">{{ pageHeading(page) }}</option>
            </select></label>
            <button type="submit" :disabled="busy || newQueryPage === undefined">保存查询</button>
          </form>
          <PanelItemForm v-if="cardFormOpen" kind="card" :pages="creationPages" :today-id="todayId"
            :default-page="reviewScope ?? (view.kind === 'page' ? view.id : undefined)" :busy="busy"
            @save="savePanelItem('card', $event)" @cancel="cardFormOpen = false" />
          <p v-if="createdCardNotice" class="muted" role="status">{{ createdCardNotice }}</p>
          <details class="review-settings">
            <summary>复习设置</summary>
            <div class="actions study-tools">
            <label>每日新卡 <input type="number" min="0" max="100" v-model.number="newCardLimit"
              :disabled="busy" @change="changeCardLimit" /></label>
            <button type="button" :disabled="busy || !review?.reviewed" @click="undoReview">撤销评分</button>
            </div>
          </details>
          <div class="review-dialog-content">
          <p v-if="error" role="alert" class="error">{{ error }}</p>
          <p v-if="busy && !review" role="status">正在读取卡片…</p>
          <div v-else-if="reviewCard" class="review-card">
            <div class="block-text review-question">
              <MarkdownContent :markdown="parseBlockMarkdown(taskText(reviewCard.content).replace(
                /(^|[^\p{L}\p{M}\p{N}_/#])#(?:card(?![\p{L}\p{M}\p{N}_-])|\[\[\s*card\s*\]\])/giu, '$1').trim(), reviewCard.id)"
                :open-page="openByTitle" :open-link="openMarkdownLink" />
            </div>
            <button v-if="!answerShown" type="button" :disabled="busy" @click="answerShown = true">显示答案 <kbd>Space</kbd></button>
            <template v-else>
              <p v-if="!reviewAnswer.length" class="muted">这张卡没有答案</p>
              <div v-for="{ block, depth, markdown } in reviewAnswer" :key="block.id" class="block-text review-answer"
                :style="{ marginInlineStart: (Math.min(depth, 8) - 1) * 14 + 'px' }">
                <MarkdownContent :markdown="markdown" :open-page="openByTitle" :open-link="openMarkdownLink">
                  <template #image="{ image }"><img v-if="imageSource(image.path)" :src="imageSource(image.path)" :alt="image.alt" /></template>
                  <template #video="{ video }">
                    <VideoPlayer v-if="video.online || assetSource(video.path)" class="preview-video"
                      :src="video.online ? undefined : assetSource(video.path)" :online="video.online" />
                  </template>
                </MarkdownContent>
              </div>
              <div class="actions review-ratings">
                <button v-for="(rating, index) in ratings" :key="rating.id" type="button" :disabled="busy"
                  @click="gradeCard(rating.id)">{{ rating.label }} <kbd>{{ index + 1 }}</kbd></button>
              </div>
            </template>
            <button type="button" class="muted" :disabled="busy"
              @click="run(async () => { if (reviewCard) await locateBlock(reviewCard.page_id, reviewCard.id, true) })">编辑原块</button>
          </div>
          <div v-else class="review-empty">
            <h3>{{ review?.reviewed ? '当前复习已完成' : '当前没有待复习的卡片' }}</h3>
            <p class="muted">在笔记块中添加 <code>#card</code>，再把答案写在它的子块里。</p>
          </div>
          </div>
          </template>
        </dialog>

        <section v-if="!blockFocus && view.kind === 'page'" class="references">
          <h2>反向链接</h2>
          <p v-if="!entries.length" class="muted">暂无反向链接</p>
          <ul v-else class="results">
            <li v-for="entry in entries" :key="entry.block_id">
              <button class="reference" type="button" @click="openReference(entry)">
                <span class="muted">{{ entry.title }}</span>
                <span><span v-if="entry.marker" class="marker">{{ entry.marker }} </span>{{ taskText(entry.content) || '空白块' }}</span>
              </button>
            </li>
          </ul>
        </section>
      </template>
    </div>
  </Layout>
</template>

<style scoped>
.notes {
  --notes-top-padding: 54px;
  --notes-bottom-padding: 48px;
  max-width: 720px;
  margin-inline: auto;
  padding: var(--notes-top-padding) clamp(12px, 4vw, 48px) var(--notes-bottom-padding);
  overflow-wrap: anywhere;
}
.notes.single-note-drop {
  min-height: calc(100% - var(--notes-top-padding) - var(--notes-bottom-padding));
}
.notes.page-index-content { max-width: 1220px; padding-inline: clamp(12px, 3vw, 32px); }
.notes .block-body .block-text { font-family: var(--editor-font); font-size: var(--editor-size); }
.notes.graph-content {
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  height: 100%;
  max-width: none;
  padding: var(--notes-top-padding) 0 0;
}
.graph-content > :is(.search-panel, p) { margin-inline: 16px; }
.study-tools { margin-bottom: 16px; gap: 10px; }
.study-tools label { font-size: .87rem; }
.study-tools :is(input, select) { color: inherit; background: #10343d; border: 1px solid var(--divider); border-radius: 5px; padding: 4px 6px; color-scheme: dark; }
.study-tools input { width: 58px; }
.task-group { border-top: 1px solid var(--divider); padding-block: 10px; }
.task-group summary { cursor: pointer; }
.task-group ul { padding: 0; margin: 6px 0 0; list-style: none; }
.task-list-row { display: flex; align-items: start; flex-wrap: wrap; gap: 6px; margin-block: 5px; }
.task-link { text-align: start; flex: 1; }
.task-alert-dialog { width: min(410px, calc(100% - 40px)); box-sizing: border-box; padding: 21px; border: 1px solid #31545d; border-radius: 10px; color: #d4ebee; background: #0d3039; overflow-wrap: anywhere; }
.task-alert-dialog::backdrop { background: #00191dbb; }
.task-alert-dialog h2 { font-size: 18px; }
.task-alert-dialog h2.alert-failed { color: #ffc0ad; }
.task-alert-dialog .actions { justify-content: flex-end; }
.task-check { accent-color: #8ad0d7; flex: none; margin: .44em 3px 0; cursor: pointer; }
.task-doing { outline: 1px solid #f0ca9d; outline-offset: 2px; border-radius: 2px; }
.task-done { text-decoration: line-through; color: #9ebbc1; }
.block-highlighted { background: #225565; border-radius: 5px; }
.review-card { padding: 18px; border: 1px solid var(--divider); border-radius: 7px; background: #10343d; }
.review-question { color: #edf7f8; font-size: 1.12rem; margin-bottom: 12px; }
.review-answer { margin-block: 6px; }
.review-card button { border-color: var(--divider); }
.review-card kbd { color: #a9cbd1; margin-inline-start: 4px; }
.review-ratings { margin-block: 12px; }
.review-card :is(img, video) { display: block; max-width: 100%; }
.preview-video { aspect-ratio: 16 / 9; max-width: 100%; }
.review-dialog {
  box-sizing: border-box; width: min(900px, calc(100% - 32px)); height: min(630px, calc(100% - 40px));
  max-width: none; max-height: none; padding: clamp(16px, 3vw, 30px); color: #d4ebee;
  border: 1px solid #31545d; border-radius: 12px; background: #0d3039; overflow: auto;
  box-shadow: 0 18px 54px #0012189c;
}
.review-dialog::backdrop { background: #00191dc4; }
.review-dialog-header, .page-graph-panel header { display: flex; align-items: center; justify-content: space-between; gap: 6px; }
.review-dialog-header { margin-bottom: 18px; }
.review-dialog-header h2 { margin: 0; font-size: 19px; }
.review-dialog-header h2:focus { outline: none; }
.review-dialog-header svg, .page-graph-panel svg { display: block; width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 1.4; stroke-linecap: round; }
.review-toolbar select { min-width: min(215px, 100%); }
.review-toolbar span { font-variant-numeric: tabular-nums; }
.review-settings { color: #afd0d6; font-size: .87rem; }
.review-settings summary { width: fit-content; cursor: pointer; margin-bottom: 10px; }
.review-dialog-content { border-top: 1px solid var(--divider); margin-top: 12px; padding-top: 20px; }
.review-empty h3 { font-size: 1rem; margin: 0 0 8px; }
.review-empty p { margin: 0; }
.page-graph-panel { margin: 8px; border: 1px solid var(--divider); border-radius: 8px; }
.page-graph-panel header { padding: 7px 8px; border-bottom: 1px solid var(--divider); }
.graph-panel-title { display: flex; align-items: center; gap: 4px; }

h1, h2 { margin: 0 0 14px; color: #edf7f8; line-height: 1.2; }
h1, .note h2 { font-size: clamp(22px, 3vw, 33px); font-weight: 650; font-variant-numeric: tabular-nums; }
.references h2 { font-size: 18px; }
.note + .note, .references { margin-top: 32px; padding-top: 24px; border-top: 1px solid var(--divider); }
.references:first-child { border-top: 0; }
.actions { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.journal-nav { margin-bottom: 22px; }

button, input, textarea { font: inherit; color: inherit; }
button {
  padding: 4px 8px;
  border: 1px solid transparent;
  border-radius: 5px;
  background: transparent;
  cursor: pointer;
}
button:hover, button.chosen { background: var(--hover); }
button:focus-visible, input:focus-visible, textarea:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
.actions button { border-color: var(--divider); }
.date-title { padding: 0 4px; margin-left: -4px; text-align: left; }
.page-icon { font-weight: normal; font-size: .78em; margin-inline-end: .2em; }
.block-more { flex: none; align-self: start; padding: 2px 4px; opacity: 0; }
.block-more svg { display: block; width: 15px; height: 15px; fill: currentColor; }
.block:is(:hover, :focus-within, .block-selected) .block-more { opacity: 1; }
.block-icon { flex: none; margin-inline: 2px; }
.bullet.dot-numbered { min-width: 24px; width: auto; flex: 0 0 auto; padding-inline: 2px; font-size: 11px; }
.dot.dot-numbered::before, .dot.dot-numbered::after { display: none; }
.block[data-block-color] { background: color-mix(in srgb, var(--block-tint) 22%, var(--content-bg)); border-radius: 5px; }
.block[data-block-color="yellow"] { --block-tint: #e9b843; }
.block[data-block-color="red"] { --block-tint: #ed5b65; }
.block[data-block-color="pink"] { --block-tint: #df64a4; }
.block[data-block-color="green"] { --block-tint: #60c893; }
.block[data-block-color="blue"] { --block-tint: #559ef4; }
.block[data-block-color="purple"] { --block-tint: #ab80ed; }
.block[data-block-color="gray"] { --block-tint: #a2b1bd; }
.notes .block-body .block-text[data-block-heading] { font-weight: 680; line-height: 1.3; }
.notes .block-body .block-text[data-block-heading="1"] { font-size: 1.7em; }
.notes .block-body .block-text[data-block-heading="2"] { font-size: 1.5em; }
.notes .block-body .block-text[data-block-heading="3"] { font-size: 1.33em; }
.notes .block-body .block-text[data-block-heading="4"] { font-size: 1.2em; }
.notes .block-body .block-text[data-block-heading="5"] { font-size: 1.12em; }
.notes .block-body .block-text[data-block-heading="6"] { font-size: 1em; }
.block-reactions { display: flex; gap: 4px; flex-wrap: wrap; margin: 2px 4px; }
.block-reactions button { font-size: 12px; padding: 1px 5px; border-color: var(--divider); }
.block-breadcrumb { display: flex; align-items: center; flex-wrap: wrap; gap: 4px; margin-bottom: 38px; }
.block-breadcrumb button { padding: 3px 6px; color: #a9cbd1; text-align: left; }
.add-block, .muted, .edit-button { color: #a9cbd1; }
.add-block { margin-top: 6px; }
.page-drop-slot { position: relative; }
.page-drop-zone {
  position: absolute;
  z-index: 2;
  inset-inline: 18px 0;
}
.page-drop-start { bottom: 1px; min-height: 17px; }
.page-drop-end { top: 3px; min-height: 27px; }
.page-drop-zone.drop-active::before {
  content: '';
  position: absolute;
  inset: 50% 0 auto;
  height: 2px;
  background: var(--accent);
  pointer-events: none;
}
.page-drop-start.drop-active::before { inset-block: auto 0; }
.page-drop-end.drop-active::before { inset-block: 0 auto; }

.block {
  position: relative;
  display: flex;
  align-items: baseline;
  gap: 5px;
  margin-left: min(calc(var(--depth) * 18px), 38%);
  min-height: 28px;
}
.block-selected, .block-discussed { background: var(--hover); border-radius: 5px; }
.block-dragging { opacity: .5; }
.block[data-drop]::after {
  content: '';
  position: absolute;
  z-index: 1;
  inset-inline: 28px 0;
  height: 2px;
  background: var(--accent);
  pointer-events: none;
}
.block[data-drop="before"]::after { top: 0; }
.block[data-drop="after"]::after, .block[data-drop="child"]::after { bottom: 0; }
.block[data-drop="child"]::after { inset-inline-start: 46px; }
.block-selected .dot::after { width: 8px; height: 8px; }
.selection-actions, .discussion-header, .comment-form {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 10px;
  align-items: center;
}
.selection-actions { padding: 4px 6px; margin-block: 6px; border: 1px solid var(--divider); border-radius: 6px; }
.selection-actions button, .discussion button { border-color: var(--divider); }
.selection-actions button:disabled, .discussion button:disabled { opacity: .65; cursor: default; }
.thread-links { display: flex; flex-wrap: wrap; justify-content: flex-end; max-width: 38%; }
.thread-links button { color: #a9cbd1; font-size: .82rem; white-space: nowrap; }
.image-row-actions { align-self: flex-start; }
.thread-links .add-image-child { display: grid; place-items: center; width: 26px; height: 26px; padding: 0; }
.add-image-child svg { width: 14px; height: 14px; fill: none; stroke: currentColor; stroke-width: 1.4; }
.discussion { position: relative; margin: 6px 0 12px 43px; border: 1px solid var(--divider); border-radius: 8px; padding: 10px 12px; }
.discussion-collapsed { padding: 0; }
.discussion .discussion-summary {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px;
  width: 100%;
  min-height: 30px;
  padding: 3px 9px;
  border: 0;
  border-radius: inherit;
  background: color-mix(in srgb, var(--hover) 65%, transparent);
  text-align: left;
  font-size: .78rem;
}
.discussion .discussion-summary:hover { background: var(--hover); }
.discussion .discussion-toggle {
  position: absolute;
  inset: 3px auto auto -24px;
  width: 20px;
  height: 20px;
  display: grid;
  place-items: center;
  padding: 0;
  border: 0;
  border-radius: 50%;
  color: #a9cbd1;
}
.discussion-collapsed .discussion-toggle { background: var(--hover); }
.discussion-toggle svg { width: 13px; height: 13px; fill: none; stroke: currentColor; }
.comments { list-style: none; padding: 0; margin: 10px 0; }
.comments li + li { margin-top: 10px; }
.comments time { display: block; font-size: .77rem; font-variant-numeric: tabular-nums; width: fit-content; }
.comments p { margin: 2px 0 0; white-space: pre-wrap; }
.comment-form { margin-top: 8px; align-items: flex-end; }
.comment-form textarea { flex: 1 1 160px; resize: vertical; }
.bullet { width: 20px; flex: 0 0 20px; align-self: flex-start; margin-top: 3px; }
.bullet.fold, .fold-space { width: 13px; flex: 0 0 13px; }
.dot { position: relative; height: 20px; cursor: grab; }
.dot[draggable="false"] { cursor: pointer; }
.dot:active { cursor: grabbing; }
.dot::before, .dot::after {
  position: absolute;
  inset: 50% auto auto 50%;
  transform: translate(-50%, -50%);
  border-radius: 50%;
}
.dot::after { content: ''; width: 5px; height: 5px; background: var(--accent); }
.dot-collapsed::before { content: ''; width: 16px; height: 16px; background: color-mix(in srgb, var(--accent) 23%, transparent); }
.fold { padding: 2px 0; line-height: 1; opacity: 0; }
.block:hover .fold, .block:focus-within .fold, .block-selected .fold { opacity: 1; }
@media (hover: none) {
  .fold { opacity: 1; }
}
.fold svg { width: 12px; height: 12px; fill: none; stroke: var(--accent); stroke-width: 1.4; stroke-linecap: round; }
.marker { color: #f0ca9d; font-size: 0.78rem; font-weight: 700; }
.block-body { position: relative; flex: 1; min-width: 0; }
.block-text { min-height: 24px; padding: 2px 4px; white-space: pre-wrap; }
.block-text-editable { cursor: text; }
/* 编辑中的块保持渲染样式，只用一圈淡色描边标出正在编辑的位置。 */
.block-text-editing {
  border-radius: 3px;
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 35%, transparent);
  cursor: text;
}
.block-text :deep(.inline-link),
.block-text :deep(.block-markdown a) {
  display: inline;
  padding: 0;
  border: 0;
  color: var(--accent);
  text-decoration: underline;
  text-underline-offset: 3px;
  overflow-wrap: anywhere;
}
.block-text :deep(.inline-link) { color: var(--accent); font: inherit; background: transparent; cursor: pointer; }
.block-text :deep(.page-reference) { text-decoration: none; }
.block-text :deep(.video-timestamp) {
  padding: 0 3px;
  border: 0;
  color: var(--accent);
  background: transparent;
  font: inherit;
  font-variant-numeric: tabular-nums;
  cursor: pointer;
}
.block-text :deep(.video-timestamp:hover) { background: var(--hover); }
.block-text :deep(.video-range) { border-radius: 4px; background: color-mix(in srgb, var(--accent) 12%, transparent); }
.block-text :deep(.video-timestamp:focus-visible) { outline: 2px solid var(--accent); }
.block-text :deep(.inline-link:hover) { background: var(--hover); }
.block-text :deep(.inline-link:focus-visible) { outline: 2px solid var(--accent); }
.block-text :deep(.block-markdown) { white-space: normal; }
.block-text :deep(.block-markdown > :first-child) { margin-top: 0; }
.block-text :deep(.block-markdown > :last-child) { margin-bottom: 0; }
.block-text :deep(.block-markdown p) { margin: 0 0 .55em; white-space: pre-wrap; }
.block-text :deep(.block-markdown :is(h1, h2, h3, h4, h5, h6)) {
  margin: .65em 0 .32em;
  color: #edf7f8;
  line-height: 1.28;
}
.block-text :deep(.block-markdown h1) { font-size: 1.55em; }
.block-text :deep(.block-markdown h2) { font-size: 1.35em; }
.block-text :deep(.block-markdown h3) { font-size: 1.15em; }
.block-text :deep(.block-markdown :is(h4, h5, h6)) { font-size: 1em; }
.block-text :deep(.block-markdown :is(ul, ol)) { margin: .4em 0; padding-inline-start: 1.45em; }
.block-text :deep(.block-markdown li > p:last-child) { margin-bottom: 0; }
.block-text :deep(.block-markdown input[type="checkbox"]) { margin-inline: 0 .35em; }
.block-text :deep(.block-markdown blockquote) {
  margin: .5em 0;
  padding: .25em .85em;
  border-inline-start: 1px solid var(--accent);
  background: color-mix(in srgb, var(--hover) 45%, transparent);
}
.block-text :deep(.block-markdown :is(code, pre)) {
  border-radius: 4px;
  background: #133d46;
  font-family: Consolas, ui-monospace, monospace;
  font-size: .92em;
}
.block-text :deep(.block-markdown code) { padding: .12em .25em; }
.block-text :deep(.block-markdown pre) { margin: .5em 0; padding: 9px 12px; overflow: auto; white-space: pre; }
.block-text :deep(.block-markdown pre > code) { padding: 0; font-size: inherit; }
.block-text :deep(.block-markdown hr) { margin: .75em 0; border: 0; border-top: 1px solid var(--divider); }
.block-text :deep(.markdown-table) { margin: .45em 0; overflow-x: auto; }
.block-text :deep(.markdown-table table) { border-collapse: collapse; }
.block-text :deep(.markdown-table :is(td, th)) { padding: 4px 8px; border: 1px solid var(--divider); }
.block-text :deep(.markdown-table th) { background: #133d46; }
.edit-button { padding: 0; }
.edit-button.visually-hidden:not(:focus-visible) {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip-path: inset(50%);
}
textarea {
  display: block;
  box-sizing: border-box;
  width: 100%;
  min-height: 25px;
  overflow: hidden;
  padding: 2px 4px;
  border: 0;
  border-radius: 3px;
  background: var(--left-bg);
  caret-color: var(--accent);
  resize: none;
}
textarea::placeholder, input::placeholder { color: #a9cbd1; }
.completion { border: 1px solid var(--divider); border-radius: 6px; background: var(--left-bg); }
.completion { position: absolute; z-index: 1; top: 100%; width: min(100%, 260px); }
.results { list-style: none; margin: 0; padding: 4px; }
.results button { width: 100%; text-align: left; overflow-wrap: anywhere; }
.page-list { margin-top: 12px; }
.reference { display: grid; gap: 2px; padding-block: 7px; white-space: pre-wrap; }
.reference .muted { font-size: 12px; }
.note-outline, .note-help { display: grid; margin: 8px; }
.side-preview { margin: 12px; min-width: 0; font-size: 13px; overflow-wrap: anywhere; }
.side-preview header { display: flex; justify-content: space-between; align-items: start; gap: 6px; }
.side-preview h2 { margin: 3px 0 6px; font-size: 18px; }
.preview-close { flex: none; padding: 4px; }
.preview-close svg { display: block; width: 14px; height: 14px; stroke: currentColor; fill: none; stroke-width: 1.4; }
.preview-open { padding-inline: 4px; color: var(--accent); }
.side-preview ul { padding-inline-start: 18px; }
.side-preview li { position: relative; margin-block: 8px; padding-inline-start: 2px; }
.side-preview li:has(.preview-fold) { list-style: none; }
.preview-fold { position: absolute; inset-inline-end: 100%; top: 0; padding: 3px; }
.preview-fold svg { display: block; width: 12px; height: 12px; fill: none; stroke: currentColor; stroke-width: 1.4; }
.side-preview img, .side-preview video { display: block; max-width: 100%; }
.note-outline button { text-align: left; }
.error { color: #ffc0b7; }
</style>
