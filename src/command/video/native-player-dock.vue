<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { formatTimestamp } from './timestamp'
import { progressWriter } from './study'
import FrameNote from './frame-note.vue'
import type { OnlineVideo, VideoNote } from './video-source'

// 内嵌原生播放器面板。真正的播放器是 Rust 在主窗口上叠的一层子 webview（第一方访问，带登录 Cookie），
// 这个组件只负责占位、把占位区域的位置同步给它、约每秒采样一次播放状态，并提供控制按钮。
// 原生图层永远盖在网页内容上面，所以面板不跟着笔记滚动，有三种摆法：
// - 全屏（默认）：视频铺满整个应用窗口。点「记录」（或 Alt+N）时右侧滑出笔记栏，暂停视频、定住时间；
//   保存、按 Esc 或点视频时收起并继续播放。「回到笔记」（或 Alt+Q）关掉播放器，并把看到的位置交给笔记页记住；
// - 侧栏：贴在内容区右侧，笔记区域自动让出同样宽度，不会被挡住；
// - 浮窗：固定在窗口右下角。
// 侧栏和浮窗的宽度可以拖动标题栏左侧的手柄调整，宽度会记住。
const props = defineProps<{ online: OnlineVideo; start?: number; notes?: VideoNote[]; saving?: boolean; graphId: number; videoId?: number; inlineNote?: boolean; caption?: string }>()
const emit = defineEmits<{
  close: [seconds?: number]; record: [seconds: number]; note: [seconds: number, text: string]; error: [message: string]
  sample: [seconds: number, duration: number | null]
}>()

type PlayerState = { currentTime: number; duration: number | null; paused: boolean; playbackRate: number }
type Signal = 'record' | 'back' | 'pointer' | 'capture'
const rates = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2]
type DockMode = 'full' | 'float' | 'side'
const modes: { value: DockMode; label: string; title: string }[] = [
  { value: 'full', label: '全屏', title: '视频铺满窗口' },
  { value: 'side', label: '侧栏', title: '靠右侧栏，笔记不会被挡住' },
  { value: 'float', label: '浮窗', title: '右下角浮窗' },
]
const storageKey = 'logseq-first.video-dock'
const saved = (() => {
  try {
    return JSON.parse(localStorage.getItem(storageKey) ?? '{}') as { float?: number; side?: number }
  } catch {
    return {}
  }
})()
// 每次打开都从全屏开始
const mode = ref<DockMode>('full')
const widths = ref({ float: saved.float ?? 640, side: saved.side ?? 560 })
const content = ref<DOMRect>()
const width = computed(() => mode.value === 'full' ? window.innerWidth : clampWidth(widths.value[mode.value]))
const dockStyle = computed(() => {
  if (mode.value === 'full') return {}
  if (mode.value === 'side' && content.value) {
    return { width: `${width.value}px`, top: `${content.value.top + 8}px`, right: `${window.innerWidth - content.value.right + 8}px` }
  }
  return { width: `${width.value}px`, right: '16px', bottom: '16px' }
})

function clampWidth(value: number) {
  const room = mode.value === 'side' && content.value ? content.value.width - 240 : window.innerWidth - 48
  return Math.round(Math.max(320, Math.min(value, Math.max(320, room))))
}

function save() {
  localStorage.setItem(storageKey, JSON.stringify(widths.value))
}

function measureContent() {
  content.value = document.querySelector('main.content')?.getBoundingClientRect()
}

/** 侧栏模式下让笔记区域右边留出面板的宽度。 */
function reserveSpace() {
  const space = mode.value === 'side' ? `${width.value + 16}px` : '0px'
  document.documentElement.style.setProperty('--video-dock-space', space)
}

function setMode(value: DockMode) {
  if (value !== 'full') closeNotes(false)
  mode.value = value
}

let drag: { pointer: number; x: number; width: number } | undefined
function startDrag(event: PointerEvent) {
  drag = { pointer: event.pointerId, x: event.clientX, width: width.value }
  ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
}
function moveDrag(event: PointerEvent) {
  if (!drag || drag.pointer !== event.pointerId || mode.value === 'full') return
  // 面板靠右摆放，往左拖是变宽
  widths.value[mode.value] = clampWidth(drag.width + drag.x - event.clientX)
}
function stopDrag() {
  if (!drag) return
  drag = undefined
  save()
}
function nudge(delta: number) {
  if (mode.value === 'full') return
  widths.value[mode.value] = clampWidth(width.value + delta)
  save()
}

const slot = ref<HTMLElement>()
const state = ref<PlayerState>()
const frameNote = ref<InstanceType<typeof FrameNote>>()
async function captureFrame() {
  if (!state.value || frameNote.value?.busy) return
  await control('pause')
  await sample()
  if (state.value) await frameNote.value?.capture(state.value.currentTime)
}
const persist = props.videoId ? progressWriter(props.graphId, props.videoId, e => emit('error', e)) : undefined
watch(state, s => {
  if (!s) return
  persist?.(s.currentTime, s.duration, s.paused)
  emit('sample', s.currentTime, s.duration)
})
const opening = ref(true)
const label = computed(() => props.online.platform === 'bilibili' ? 'B站' : 'YouTube')
let poll: ReturnType<typeof setInterval> | undefined
let signalPoll: ReturnType<typeof setInterval> | undefined
let observer: ResizeObserver | undefined
let stopLoginListener: (() => void) | undefined
let disposed = false
let frame = 0

function bounds() {
  const rect = slot.value?.getBoundingClientRect()
  return rect && { x: rect.left, y: rect.top, width: Math.max(1, rect.width), height: Math.max(1, rect.height) }
}

function syncBounds() {
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(() => {
    const value = bounds()
    if (value && !opening.value) void invoke('set_video_view_bounds', { bounds: value }).catch(() => {})
  })
}

async function open(start = props.start ?? 0) {
  const value = bounds()
  if (!value) return
  opening.value = true
  state.value = undefined
  try {
    await invoke('open_video_view', {
      platform: props.online.platform, id: props.online.id, part: props.online.part, start, bounds: value,
    })
  } catch (cause) {
    emit('error', String(cause))
  } finally {
    opening.value = false
    syncBounds()
  }
}

async function sample() {
  if (opening.value) return
  try {
    state.value = await invoke<PlayerState | null>('video_view_state', {
      expectedPart: props.online.part, expectedId: props.online.platform === 'bilibili' ? props.online.id : null,
    }) ?? undefined
  } catch {
    state.value = undefined
  }
}

function control(action: 'play' | 'pause') {
  return invoke<boolean>('video_view_control', { action }).catch(() => false)
}

/** 供笔记里的时间戳调用。播放器还没加载出视频元素时，带着时间重新打开。 */
async function seek(seconds: number) {
  const done = await invoke<boolean>('video_view_control', { action: 'seek', seconds, play: true }).catch(() => false)
  if (!done) await open(seconds)
}

function setRate(event: Event) {
  const rate = Number((event.target as HTMLSelectElement).value)
  void invoke('video_view_control', { action: 'rate', seconds: rate }).then(sample)
    .catch((cause) => emit('error', String(cause)))
}

// 全屏模式的笔记栏：点「记录」时定住当前时间并暂停，写完保存后收起、继续播放
const noting = ref(false)
const draft = ref('')
const draftTime = ref<number>()
const noteInput = ref<HTMLTextAreaElement>()
const noteList = ref<HTMLElement>()
let pausedForNote = false
const noteTime = computed(() => draftTime.value ?? state.value?.currentTime)
const sortedNotes = computed(() => [...props.notes ?? []].sort((a, b) => a.start - b.start || a.id - b.id))
const activeNote = computed(() => {
  const time = noteTime.value
  if (time === undefined) return
  let active: VideoNote | undefined
  for (const note of sortedNotes.value) {
    if (note.start <= time + 0.5) active = note
    else break
  }
  return active
})

async function record() {
  if (!state.value) return
  if (mode.value !== 'full' && !props.inlineNote) {
    emit('record', state.value.currentTime)
    return
  }
  if (props.inlineNote) mode.value = 'full'
  if (draftTime.value === undefined || !draft.value.trim()) draftTime.value = Math.floor(state.value.currentTime)
  noting.value = true
  if (!state.value.paused && !pausedForNote) {
    pausedForNote = true
    void control('pause').then(sample)
  }
  await nextTick()
  noteInput.value?.focus()
}

/** 收起笔记栏。没写完的内容会留着，下次点「记录」还在。 */
function closeNotes(resume = true) {
  if (!noting.value) return
  noting.value = false
  if (pausedForNote && resume) void control('play').then(sample)
  pausedForNote = false
}

function refreshDraftTime() {
  if (state.value) draftTime.value = Math.floor(state.value.currentTime)
}

function submitNote() {
  const text = draft.value.trim()
  const seconds = noteTime.value
  if (!text || seconds === undefined || props.saving) return
  emit('note', Math.floor(seconds), text)
  draft.value = ''
  draftTime.value = undefined
  closeNotes()
}

function noteKeydown(event: KeyboardEvent) {
  // 别让笔记页面的全局快捷键（Esc 返回、复制选中块等）抢走输入
  event.stopPropagation()
  if (event.isComposing) return
  if (event.key === 'Escape') {
    event.preventDefault()
    closeNotes()
  } else if (event.key === 'Enter' && !event.shiftKey) {
    event.preventDefault()
    submitNote()
  }
}

function jump(note: VideoNote) {
  draftTime.value = undefined
  pausedForNote = false
  void seek(note.start)
}

function backToNotes() {
  emit('close', state.value?.currentTime)
}

function handleSignal(signal: Signal) {
  if (document.querySelector('dialog:modal')) return
  if (signal === 'record') void record()
  else if (signal === 'capture') void captureFrame()
  else if (signal === 'back') backToNotes()
  else if (signal === 'pointer') closeNotes()
}

async function takeSignals() {
  if (opening.value) return
  const signals = await invoke<Signal[]>('video_view_signals').catch(() => [] as Signal[])
  signals.forEach(handleSignal)
}

/** 焦点在应用界面（不在视频里）时的快捷键。 */
function shortcuts(event: KeyboardEvent) {
  if (document.querySelector('dialog:modal')) return
  if (event.isComposing || !event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return
  if (event.code === 'KeyN') void record()
  else if (event.code === 'KeyS') void captureFrame()
  else if (event.code === 'KeyQ') backToNotes()
  else return
  event.preventDefault()
  event.stopPropagation()
}

watch(activeNote, async (note) => {
  if (!note || !noting.value) return
  await nextTick()
  noteList.value?.querySelector(`[data-note="${note.id}"]`)?.scrollIntoView({ block: 'nearest' })
})

function login() {
  void invoke('open_site_login', { siteName: props.online.platform }).catch((cause) => emit('error', String(cause)))
}

function relayout() {
  measureContent()
  reserveSpace()
  syncBounds()
}

onMounted(() => {
  measureContent()
  reserveSpace()
  void open()
  observer = new ResizeObserver(relayout)
  if (slot.value) observer.observe(slot.value)
  const main = document.querySelector('main.content')
  if (main) observer.observe(main)
  window.addEventListener('resize', relayout)
  window.addEventListener('keydown', shortcuts, true)
  poll = setInterval(() => void sample(), 1000)
  signalPoll = setInterval(() => void takeSignals(), 300)
  void listen<string>('site-login-closed', ({ payload }) => {
    if (payload === props.online.platform) void open(state.value?.currentTime ?? props.start ?? 0)
  }).then((stop) => {
    if (disposed) stop()
    else stopLoginListener = stop
  }).catch(() => {})
})

onBeforeUnmount(() => {
  if (state.value) persist?.(state.value.currentTime, state.value.duration, true)
  disposed = true
  clearInterval(poll)
  clearInterval(signalPoll)
  cancelAnimationFrame(frame)
  observer?.disconnect()
  window.removeEventListener('resize', relayout)
  window.removeEventListener('keydown', shortcuts, true)
  document.documentElement.style.removeProperty('--video-dock-space')
  stopLoginListener?.()
  void invoke('close_video_view').catch(() => {})
})

watch(() => [props.online.platform, props.online.id, props.online.part], () => void open())
watch([mode, width], async () => {
  if (mode.value !== 'full') save()
  reserveSpace()
  await nextTick()
  relayout()
})

defineExpose({ seek, state })
</script>

<template>
  <section class="native-dock" :class="`native-dock-${mode}`" :style="dockStyle" aria-label="内嵌视频播放器">
    <header class="native-dock-bar" @pointerdown="closeNotes()">
      <button v-if="mode === 'full'" type="button" class="native-dock-back" title="关闭视频回到笔记，下次从这里接着看（Alt+Q）"
        @click="backToNotes">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M10 3 5 8l5 5"/></svg>回到笔记
      </button>
      <button v-else type="button" class="native-dock-grip" aria-label="拖动调整播放器宽度" title="拖动调整宽度，方向键微调"
        @pointerdown.prevent="startDrag" @pointermove="moveDrag" @pointerup="stopDrag" @pointercancel="stopDrag"
        @keydown.left.prevent="nudge(32)" @keydown.right.prevent="nudge(-32)">⋮⋮</button>
      <span class="native-dock-title">{{ label }}</span>
      <span class="native-dock-time" role="status" aria-live="off">
        <template v-if="state">{{ formatTimestamp(state.currentTime) }}<template v-if="state.duration"> / {{ formatTimestamp(state.duration) }}</template></template>
        <template v-else>{{ opening ? '打开中…' : '等待播放器…' }}</template>
      </span>
      <select :disabled="!state" aria-label="播放倍速" title="播放倍速" :value="state?.playbackRate ?? 1" @change="setRate">
        <option v-for="rate in rates" :key="rate" :value="rate">{{ rate }}×</option>
      </select>
      <button type="button" class="native-dock-record" :disabled="!state" :aria-pressed="noting"
        :title="mode === 'full' ? '暂停并在这个时间点写笔记（Alt+N）' : '在视频块下新建一条带当前时间的笔记（Alt+N）'"
        @pointerdown.stop @click="record">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 13h3l7-7-3-3-7 7v3Z"/></svg>
        记录<span v-if="state" class="native-dock-record-time">{{ formatTimestamp(state.currentTime) }}</span>
      </button>
      <button type="button" :disabled="!state || saving || frameNote?.busy" title="截图笔记（Alt+S）" @pointerdown.stop @click="captureFrame">截图</button>
      <FrameNote ref="frameNote" native @note="(at,body)=>emit('note',at,body)" @error="emit('error',$event)" />
      <span class="native-dock-tools">
        <button type="button" :title="`在新窗口登录${label}，关闭后播放器会带上登录状态`" @click="login">登录</button>
        <span class="native-dock-modes" role="group" aria-label="播放器摆法">
          <button v-for="option in modes" :key="option.value" type="button" :title="option.title"
            :aria-pressed="mode === option.value" @click="setMode(option.value)">{{ option.label }}</button>
        </span>
        <button v-if="mode !== 'full'" type="button" aria-label="关闭内嵌播放器" title="关闭，下次从这里接着看（Alt+Q）"
          @click="backToNotes">✕</button>
      </span>
    </header>
    <div class="native-dock-body">
      <div ref="slot" class="native-dock-slot"></div>
      <aside v-if="mode === 'full' && noting" class="native-dock-notes" aria-label="记录笔记">
        <header class="notes-head">
          <strong>记录笔记</strong>
          <button type="button" class="notes-close" aria-label="收起笔记栏" title="收起并继续播放（Esc）"
            @click="closeNotes()">✕</button>
        </header>
        <form class="composer" @submit.prevent="submitNote">
          <div class="composer-time">
            <span class="time-chip">{{ noteTime === undefined ? '--:--' : formatTimestamp(noteTime) }}</span>
            <button type="button" class="link-button" :disabled="!state" title="改用视频当前的播放时间"
              @click="refreshDraftTime">用当前时间</button>
          </div>
          <textarea ref="noteInput" v-model="draft" rows="5" placeholder="这一刻想记下什么？" aria-label="笔记内容"
            :disabled="saving" @keydown="noteKeydown"></textarea>
          <div class="composer-foot">
            <span class="hint"><kbd>Enter</kbd> 保存 · <kbd>Shift</kbd>+<kbd>Enter</kbd> 换行 · <kbd>Esc</kbd> 收起</span>
            <button type="submit" class="save-button" :disabled="!draft.trim() || noteTime === undefined || saving">
              {{ saving ? '保存中…' : '保存' }}
            </button>
          </div>
        </form>
        <h3 class="notes-title">这个视频的笔记<span>{{ sortedNotes.length }}</span></h3>
        <ol ref="noteList" class="timeline">
          <li v-for="note in sortedNotes" :key="note.id" :data-note="note.id"
            :class="{ active: activeNote?.id === note.id }">
            <button type="button" class="stamp" :title="`跳到 ${formatTimestamp(note.start)}`" @click="jump(note)">
              {{ formatTimestamp(note.start) }}<template v-if="note.end !== undefined">–{{ formatTimestamp(note.end) }}</template>
            </button>
            <p :class="{ empty: !note.text }">{{ note.text || '空白笔记' }}</p>
          </li>
          <li v-if="!sortedNotes.length" class="timeline-empty">还没有笔记。写下第一条，它会出现在笔记页的视频下面。</li>
        </ol>
      </aside>
    </div>
    <div v-if="caption" class="caption">{{ caption }}</div>
  </section>
</template>

<style scoped>
.native-dock {
  position: fixed;
  z-index: 40;
  display: flex;
  flex-direction: column;
  max-width: calc(100vw - 32px);
  border: 1px solid #63858c;
  border-radius: 8px;
  background: #0b2a31;
  box-shadow: 0 8px 24px #05181d88;
  color: #d6eaee;
  overflow: hidden;
}
.native-dock-full { inset: 0; max-width: none; border: 0; border-radius: 0; box-shadow: none; background: #000; }
.caption { padding: 8px 14px; text-align: center; white-space: pre-wrap; font-size: 16px; }
svg { width: 14px; height: 14px; fill: none; stroke: currentColor; stroke-width: 1.6; stroke-linecap: round; stroke-linejoin: round; }

/* 顶栏 */
.native-dock-bar { display: flex; align-items: center; gap: 6px; padding: 6px 8px; background: #0b2a31; font-size: .8rem; }
.native-dock-full .native-dock-bar { gap: 10px; padding: 8px 12px; font-size: .85rem; border-bottom: 1px solid #1c424b; }
.native-dock-title { font-weight: 600; }
.native-dock-time { flex: 1; color: #99bbc3; font-variant-numeric: tabular-nums; }
.native-dock-tools { display: inline-flex; align-items: center; gap: 6px; }
.native-dock-modes { display: inline-flex; padding: 2px; border: 1px solid #2c5560; border-radius: 6px; }
.native-dock-bar button, .native-dock-bar select {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 3px 8px;
  border: 1px solid #2c5560;
  border-radius: 6px;
  background: #12363e;
  color: inherit;
  font: inherit;
  cursor: pointer;
}
.native-dock-modes button { border-color: transparent; background: none; padding: 2px 8px; }
.native-dock-modes button[aria-pressed="true"] { background: #2b6572; }
.native-dock-bar button:hover:not(:disabled) { background: #1d4a54; }
.native-dock-bar button:disabled, .native-dock-bar select:disabled { opacity: .5; cursor: default; }
.native-dock-bar .native-dock-grip { padding: 3px 4px; letter-spacing: -2px; cursor: ew-resize; touch-action: none; }
.native-dock-bar .native-dock-back { border-color: transparent; background: none; padding-left: 4px; }
.native-dock-bar .native-dock-record { border-color: #3d8f9d; background: #1f5f6b; font-weight: 600; }
.native-dock-bar .native-dock-record:hover:not(:disabled), .native-dock-bar .native-dock-record[aria-pressed="true"] { background: #2b7a88; }
.native-dock-record-time { font-weight: 400; font-variant-numeric: tabular-nums; opacity: .85; }
button:focus-visible, select:focus-visible, textarea:focus-visible { outline: 2px solid var(--accent, #7fd1de); outline-offset: 1px; }

/* 视频区 + 笔记栏 */
.native-dock-body { display: flex; min-height: 0; }
.native-dock-full .native-dock-body { flex: 1; }
.native-dock-slot { aspect-ratio: 16 / 9; width: 100%; background: #041519; }
.native-dock-full .native-dock-slot { flex: 1; aspect-ratio: auto; width: auto; background: #000; }
.native-dock-notes {
  display: flex;
  flex-direction: column;
  gap: 12px;
  width: clamp(300px, 30vw, 420px);
  padding: 14px 14px 0;
  background: #0d252b;
  border-left: 1px solid #1c424b;
  font-size: .9rem;
  animation: notes-in .16s ease-out;
}
@keyframes notes-in { from { opacity: 0; transform: translateX(12px); } }
.notes-head { display: flex; align-items: center; justify-content: space-between; }
.notes-head strong { font-size: 1rem; }
.notes-close { padding: 2px 6px; border: 0; border-radius: 6px; background: none; color: #99bbc3; cursor: pointer; font: inherit; }
.notes-close:hover { background: #1d4a54; color: inherit; }

.composer {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  border: 1px solid #1f4b55;
  border-radius: 10px;
  background: #0a1f24;
}
.composer:focus-within { border-color: #3d8f9d; }
.composer-time { display: flex; align-items: center; gap: 10px; }
.time-chip {
  padding: 2px 10px;
  border-radius: 999px;
  background: #1f5f6b;
  color: #e6f6f8;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.link-button { padding: 0; border: 0; background: none; color: #7fbcc8; font: inherit; font-size: .8rem; cursor: pointer; }
.link-button:hover:not(:disabled) { text-decoration: underline; }
.link-button:disabled { opacity: .5; cursor: default; }
.composer textarea {
  min-height: 96px;
  resize: vertical;
  padding: 0;
  border: 0;
  background: none;
  color: inherit;
  font: inherit;
  line-height: 1.6;
}
.composer textarea:focus-visible { outline: none; }
.composer textarea::placeholder { color: #5f8790; }
.composer-foot { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
.hint { color: #6f97a0; font-size: .75rem; }
kbd { padding: 0 4px; border: 1px solid #2c5560; border-radius: 4px; font: inherit; font-size: .7rem; }
.save-button {
  padding: 4px 14px;
  border: 0;
  border-radius: 6px;
  background: #3d8f9d;
  color: #fff;
  font: inherit;
  font-weight: 600;
  cursor: pointer;
}
.save-button:hover:not(:disabled) { background: #4aa3b2; }
.save-button:disabled { opacity: .45; cursor: default; }

.notes-title { display: flex; align-items: center; gap: 6px; margin: 4px 0 0; color: #99bbc3; font-size: .8rem; font-weight: 600; }
.notes-title span { padding: 0 6px; border-radius: 999px; background: #1a3c44; font-weight: 400; }
.timeline { flex: 1; min-height: 0; margin: 0 -6px; padding: 0 0 14px; overflow-y: auto; list-style: none; }
.timeline li { position: relative; display: flex; gap: 10px; padding: 6px 8px 6px 22px; border-radius: 8px; }
.timeline li::before {
  content: '';
  position: absolute;
  top: 13px;
  left: 9px;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #2c5560;
}
.timeline li:not(:last-child)::after {
  content: '';
  position: absolute;
  top: 22px;
  bottom: -8px;
  left: 12px;
  width: 1px;
  background: #1f4049;
}
.timeline li.active { background: #12363e; }
.timeline li.active::before { background: #7fd1de; box-shadow: 0 0 0 3px #7fd1de33; }
.timeline .stamp {
  flex: none;
  align-self: flex-start;
  padding: 0;
  border: 0;
  background: none;
  color: #7fd1de;
  font: inherit;
  font-variant-numeric: tabular-nums;
  cursor: pointer;
}
.timeline .stamp:hover { text-decoration: underline; }
.timeline p { margin: 0; line-height: 1.5; white-space: pre-wrap; overflow-wrap: anywhere; }
.timeline p.empty { color: #5f8790; font-style: italic; }
.timeline .timeline-empty { padding-left: 8px; color: #6f97a0; }
.timeline .timeline-empty::before, .timeline .timeline-empty::after { display: none; }
</style>
