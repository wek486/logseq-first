<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { localDay } from '../journal-date'
import CourseEditor from './course-editor.vue'
import NativePlayerDock from './native-player-dock.vue'
import VideoPlayer from './video-player.vue'
import FrameNote from './frame-note.vue'
import SubtitlePanel from './subtitle-panel.vue'
import { formatTimestamp, anchorMarkup, leadingTimestamp, parseTimestamp } from './timestamp'
import { videoPlatformLabel, type OnlineVideo, type VideoNote } from './video-source'
import { keyOf, matches, type Clip, type Course, type Library, type Line } from './study'

const props = defineProps<{ graphId: number; assetSource: (path: string) => string | undefined
  importVideo: (file: File, clipboard: boolean) => Promise<string>; notice: string }>()
const emit = defineEmits<{ locate: [page: number, block: number]; busy: [value: boolean]; cards: []; review: []; settings: [] }>()
const data = ref<Library>({ courses: [], videos: [], goal: 1 })
const tabs = ['我的课程', '全部视频', '稍后观看', '学习记录', '已学完']
const tab = ref('我的课程')
const courseId = ref<number>()
const course = computed(() => data.value.courses.find(c => c.id === courseId.value))
const editor = ref(false)
const editing = ref<Course>()
const filter = ref('')
const failure = ref('')
const loaded = ref(false)
const working = ref(false)
const goal = ref(1)
const goalOpen = ref(false)
const byKey = computed(() => new Map(data.value.videos.map(v => [keyOf(v), v])))
const today = ref(localDay())
const completed = computed(() => new Set(data.value.videos.filter(v => v.done === today.value).map(v => v.id)).size)
const active = ref<Clip>()
const lines = ref<Line[]>([])
const overview = ref('目录')
const collected = ref<Line[]>([])
const grouped = computed(() => {
  const groups = new Map<number,Line[]>()
  for (const line of collected.value) {
    if (overview.value === '闪卡' ? !line.card : line.start === null) continue
    if (!groups.has(line.root)) groups.set(line.root, [])
    groups.get(line.root)!.push(line)
  }
  return groups
})
async function showOverview(mode: string) {
  overview.value = mode
  const id = courseId.value
  if (!id || mode === '目录') return
  try {
    const result = await invoke<Line[]>('lesson_notes', { courseId: id })
    if (id === courseId.value) collected.value = result
  } catch (e) { failure.value = String(e) }
}
const player = ref<InstanceType<typeof VideoPlayer>>()
const dock = ref<InstanceType<typeof NativePlayerDock>>()
const native = ref(false)
const frameNote = ref<InstanceType<typeof FrameNote>>()
const caption = ref('')
const hasDraft = ref(false)
function screenshotPath(content:string) {
  return content.match(/!\[\]\((assets\/[a-f0-9]{12}(?:[a-f0-9]{52})?\.png)\)$/)?.[1]
}
const start = ref(0)
const seconds = ref(0)
const time = ref('')
const text = ref('')
const card = ref(false)
const answer = ref('')
const autoNext = ref(true)
const online = computed<OnlineVideo | undefined>(() => {
  const v = active.value
  if (v && v.platform !== 'local') return { platform: v.platform, id: v.external_id, part: v.part }
})
const nativeNotes = computed<VideoNote[]>(() => lines.value.flatMap(l => {
  const t = leadingTimestamp(l.content)
  return t ? [{ id: l.id, start: t.start, end: t.end, text: l.content.slice(t.markup.length).trim() }] : []
}))
function lessons(c: Course) {
  return c.lessons.map(item => ({ item, video: byKey.value.get(item.video_id + '/' + item.block_id) }))
}
const directory = computed(() => course.value ? lessons(course.value) : [])
function summary(c: Course) {
  const clips = lessons(c).flatMap(l => l.video ? [l.video] : [])
  const done = clips.filter(v => v.done).length
  const next = clips.filter(v => !v.done).sort((a,b) => (b.last ?? '').localeCompare(a.last ?? ''))[0] ?? clips[0]
  return { done, next, notes: clips.reduce((n,v) => n + v.notes, 0), cards: clips.reduce((n,v) => n + v.cards, 0),
    watched: clips.reduce((n,v) => n + (v.watched || 0), 0) }
}
const query = computed(() => filter.value.trim().toLowerCase())
const courses = computed(() => data.value.courses.filter(c => [c.name,...c.lessons.map(i=>i.title)].join(' ').toLowerCase().includes(query.value))
  .map(c => ({ course:c, ...summary(c) })))
const clips = computed(() => data.value.videos.filter(v => {
  if (tab.value === '稍后观看' && !v.later || tab.value === '已学完' && !v.done || tab.value === '学习记录' && !v.last) return false
  return [v.title,v.page,v.external_id,videoPlatformLabel(v.platform)].join(' ').toLowerCase().includes(query.value)
}))
const recent = computed(() => data.value.videos.find(v => v.last && !v.done))
const current = computed(() => directory.value.findIndex(l => l.video && active.value && matches(l.item, active.value)))
const next = computed(() => current.value < 0 ? undefined : directory.value.slice(current.value + 1).find(l => l.video)?.video)
const label = (v: Clip) => v.title || v.page
const stamp = (ms: number) => formatTimestamp(ms / 1000)
const detail = (v: Clip) => [videoPlatformLabel(v.platform), v.platform === 'bilibili' ? 'P' + v.part : '',
  v.progress ? '看到 ' + stamp(v.progress) : '', v.duration ? '共 ' + stamp(v.duration) : '',
  v.notes + ' 条笔记', v.cards + ' 张闪卡'].filter(Boolean).join(' · ')

async function refresh() {
  try {
    data.value = await invoke<Library>('study_library')
    today.value = localDay()
    goal.value = data.value.goal
    loaded.value = true
    if (!data.value.courses.length && data.value.videos.length && tab.value === '我的课程') tab.value = '全部视频'
  } catch (e) { failure.value = String(e) }
}
let dateTimer: ReturnType<typeof setInterval>
onMounted(() => {
  void refresh()
  dateTimer = setInterval(() => { today.value = localDay() }, 60000)
})
onUnmounted(() => clearInterval(dateTimer))
function edit(c?: Course) {
  editing.value = c
  editor.value = true
}
async function saved(id?: number) {
  editor.value = false
  await refresh()
  reset(id)
  filter.value = ''
  tab.value = '我的课程'
}
function reset(id?: number) {
  overview.value = '目录'
  collected.value = []
  active.value = undefined
  courseId.value = id
  native.value = false
  filter.value = failure.value = text.value = time.value = answer.value = ''
  card.value = false
  lines.value = []
  document.querySelector('.content-scroll')?.scrollTo(0,0)
}
async function update(action: string, v?: Clip) {
  failure.value = ''
  try {
    today.value = localDay()
    await invoke('set_study', { videoId:v?.id, action, day:today.value, goal:v ? null : goal.value })
    if (!v) { data.value.goal = goal.value; goalOpen.value = false; return true }
    for (const clip of data.value.videos.filter(c => c.id === v.id)) {
      if (action === 'later') clip.later = !clip.later
      if (action === 'complete') { clip.done ||= today.value; clip.later = false }
      if (action === 'undo') clip.done = null
    }
    return true
  } catch (e) { failure.value = String(e); return false }
}
async function readNotes(v: Clip) {
  const result = await invoke<Line[]>('lesson_notes', { blockId: v.block_id })
  if (active.value === v) lines.value = result
  v.notes = result.filter(l => l.start !== null).length
  v.cards = result.filter(l => l.card).length
}
async function play(v: Clip, c?: Course, at?: number) {
  if (working.value) return
  if (v === active.value) { if (v.platform === 'bilibili') native.value = true; return }
  reset(c?.id)
  active.value = v
  start.value = seconds.value = at ?? (v.done || (v.duration && v.progress >= v.duration) ? 0 : v.progress / 1000)
  native.value = v.platform === 'bilibili'
  try { await readNotes(v) } catch (e) { failure.value = String(e) }
}
function resume(v: Clip) {
  void play(v, data.value.courses.find(c => c.lessons.some(l => matches(l,v))))
}
function sample(value: number, duration?: number | null) {
  const v = active.value
  if (!v || !Number.isFinite(value)) return
  seconds.value = value
  if (duration && Number.isFinite(duration)) v.duration = Math.round(duration * 1000)
  if (value > 0) {
    v.progress = Math.round(value * 1000)
    v.last = new Date().toISOString().slice(0,19).replace('T',' ')
  }
}
async function seek(value: number) {
  if (!active.value) return
  try {
    if (dock.value) await dock.value.seek(value)
    else if (active.value.platform === 'bilibili') { start.value = value; native.value = true }
    else player.value?.player?.seekTo(value,true)
  } catch (e) { failure.value = String(e) }
}
async function finish() {
  const v = active.value, following = next.value
  if (v && await update('complete', v) && active.value === v && autoNext.value && following && !text.value && !answer.value && !hasDraft.value)
    void play(following, course.value)
}
async function saveNote(at?: number, body = text.value, fromDock = false) {
  const v = active.value
  if (!v || working.value || !body.trim()) return
  if (at === undefined) { failure.value = '请填写有效的时间点，例如 03:15'; return }
  if (!fromDock && v.duration && at * 1000 > v.duration) { failure.value = '时间点超过视频时长'; return }
  const note = anchorMarkup({start:at}) + body.trim()
  if (fromDock && lines.value.some(line=>line.content===note)) { failure.value='该时间点已有相同笔记';return }
  working.value = true
  failure.value = ''
  try {
    await invoke('add_lesson_note', { blockId:v.block_id,content:note,
      answer: !fromDock && card.value ? answer.value.trim() : null, day:localDay() })
    if (!fromDock) { text.value = time.value = answer.value = ''; card.value = false }
    emit('cards')
    await readNotes(v)
  } catch (e) { failure.value = String(e); if (fromDock) { text.value = body; time.value = formatTimestamp(at); native.value = false } }
  finally { working.value = false }
}
</script>

<template>
  <section class="study" aria-label="学习中心">
    <header class="row">
      <button v-if="course || active" @click="reset(); refresh()">← 学习中心</button>
      <h1>{{ course?.name || (active ? label(active) : '学习中心') }}</h1>
      <div class="row push">
        <button v-if="!goalOpen" @click="goalOpen = true">今日已学完 {{ completed }} / {{ data.goal }} 课</button>
        <form v-else class="row" @submit.prevent="update('goal')">
          <label>每日目标 <input v-model.number="goal" type="number" min="1" max="100" required /> 课</label>
          <button>保存</button>
        </form>
        <button v-if="!active" class="primary" @click="edit(course)">{{ course ? '编辑课程' : '＋ 新建课程' }}</button>
        <button v-else-if="course" @click="reset(course.id); refresh()">课程概览</button>
      </div>
    </header>
    <p v-if="failure" role="alert">{{ failure }}</p>
    <p v-if="!loaded && !failure">正在读取课程…</p>
    <template v-if="loaded && !course && !active">
      <div v-if="recent" class="resume row">
        <div><small>继续学习</small><h2>{{ label(recent) }}</h2><span>{{ detail(recent) }}</span></div>
        <button class="primary push" @click="resume(recent)">从 {{ stamp(recent.progress) }} 继续</button>
      </div>
      <nav class="row">
        <button v-for="t in tabs" :key="t" :aria-pressed="tab===t" @click="tab=t; filter=''">{{ t }}</button>
        <input v-model="filter" class="push" type="search" aria-label="查找课程或视频" placeholder="搜索课程、课时或视频" />
      </nav>
      <template v-if="tab==='我的课程'">
        <div v-if="!courses.length" class="empty">
          <h2>{{ filter ? '没有匹配的课程' : '把视频整理成一门课' }}</h2>
          <p v-if="!filter">粘贴视频链接、选择本地文件夹，或从已有笔记中挑选视频。</p>
          <button v-if="!filter" class="primary" @click="edit()">新建课程</button>
        </div>
        <div v-for="row in courses" :key="row.course.id" class="entry row">
          <button class="title" @click="reset(row.course.id)">
            <strong>{{ row.course.name }}</strong>
            <small>累计学习 {{ stamp(row.watched) }} · {{ row.notes }} 条笔记 · {{ row.cards }} 张闪卡</small>
          </button>
          <div class="meter"><small>已完成 {{ row.done }} / {{ row.course.lessons.length }} 课</small>
            <progress :value="row.done" :max="row.course.lessons.length"></progress></div>
          <button @click="reset(row.course.id)">目录</button>
          <button v-if="row.next" @click="play(row.next,row.course)">{{ row.done === row.course.lessons.length ? '重新学习' : row.next.last || row.done ? '继续学习' : '开始学习' }}</button>
        </div>
      </template>
      <template v-else>
        <p v-if="!clips.length" class="empty">这里还没有符合条件的视频。</p>
        <div v-for="v in clips" :key="keyOf(v)" class="entry row">
          <button class="title" @click="resume(v)"><strong>{{ label(v) }}</strong>
            <small>{{ detail(v) }} · {{ v.external_id }}</small>
            <small v-if="tab==='学习记录' && v.last">{{ new Date(v.last.replace(' ','T') + 'Z').toLocaleString('zh-CN') }}</small>
          </button>
          <button @click="emit('locate',v.page_id,v.block_id)">原笔记</button>
          <button @click="update('later',v)">{{ v.later ? '取消稍后观看' : '稍后观看' }}</button>
          <button @click="update(v.done ? 'undo' : 'complete',v)">{{ v.done ? '撤销完成' : '标为学完' }}</button>
        </div>
      </template>
    </template>
    <div v-else-if="loaded" :class="{ split: active && course }">
      <div v-if="active" class="lesson">
        <h2>{{ directory[current]?.item.title || label(active) }}</h2>
        <VideoPlayer v-if="active.platform !== 'bilibili' && (online || assetSource(active.external_id))"
          :key="keyOf(active)" ref="player" class="screen" :online="online" :start="start"
          :src="online ? undefined : assetSource(active.external_id)" :graph-id="graphId" :video-id="active.id"
          @error="failure = $event" @sample="sample" @ended="finish" />
        <p v-if="caption && !native" class="caption">{{ caption }}</p>
        <FrameNote ref="frameNote" :key="'frame'+keyOf(active)" @note="(at,body)=>saveNote(at,body,true)" @error="failure=$event" />
        <Teleport to="body">
        <NativePlayerDock v-if="native && online" ref="dock" :key="keyOf(active)" :graph-id="graphId"
          :video-id="active.id" :online="online" :start="start" :notes="nativeNotes" :saving="working" :caption="caption" inline-note
          @close="native=false; start=seconds" @error="failure=$event; native=false" @sample="sample"
          @note="(s,body)=>saveNote(s,body,true)" />
        </Teleport>
        <div class="row controls">
          <button v-if="active.platform==='bilibili'" class="primary" @click="native=true">播放 · {{ formatTimestamp(start) }}</button>
          <button v-if="active.platform==='local'" :disabled="working" @click="frameNote?.capture(seconds,player?.player?.element)">截图笔记</button>
          <button v-if="active.platform==='youtube'" @click="player?.player?.pause();start=seconds;native=true">打开应用内播放器截图</button>
          <button @click="emit('locate',active.page_id,active.block_id)">原笔记</button>
          <button @click="update('later',active)">{{ active.later ? '取消稍后观看' : '稍后观看' }}</button>
          <button @click="update(active.done ? 'undo' : 'complete',active)">{{ active.done ? '已学完 · 撤销' : '标为学完' }}</button>
          <button v-if="next" @click="play(next,course)">下一课 →</button>
          <label v-if="next && active.platform==='local'"><input v-model="autoNext" type="checkbox" /> 播完自动下一课</label>
        </div>
        <div v-if="active.duration && active.notes" class="timeline" aria-label="笔记时间轴">
          <template v-for="l in lines" :key="l.id">
            <button v-if="l.start!==null" :style="{left:Math.min(100,l.start/active.duration*100)+'%'}"
              :title="l.content" :aria-label="l.content" @click="seek(l.start/1000)"></button>
          </template>
        </div>
        <form class="compose" @submit.prevent="saveNote(time ? parseTimestamp(time) : Math.floor(seconds))">
          <div class="row">
            <input v-model="time" class="time" aria-label="笔记时间" :placeholder="formatTimestamp(seconds)" />
            <input v-model="text" class="grow" required :placeholder="card ? '输入闪卡问题' : '记录这个时间点的想法'"
              @focus="time ||= formatTimestamp(seconds)" />
            <label><input v-model="card" type="checkbox" /> 闪卡</label>
            <button class="primary" :disabled="working || !text.trim() || (card && !answer.trim())">保存</button>
          </div>
          <input v-if="card" v-model="answer" class="answer" required placeholder="输入答案" />
        </form>
        <SubtitlePanel :key="'subs'+keyOf(active)" :graph-id="graphId" :video-id="active.id" :block-id="active.block_id"
          :seconds="seconds" @caption="caption=$event" @seek="seek" @settings="emit('settings')" @draft="hasDraft=$event"
          @note="(at,body)=>saveNote(at,body,true)" @changed="emit('cards');readNotes(active)" />
        <h3>时间点笔记与闪卡</h3>
        <p v-if="!lines.length">播放时输入笔记，或手动填写时间点。保存后可点击时间回看。</p>
        <div v-for="l in lines" :key="l.id" class="row line">
          <button v-if="l.start !== null" @click="seek(l.start/1000)">{{ stamp(l.start) }}</button>
          <button class="title" @click="emit('locate',active.page_id,l.id)">
            {{ l.card ? '闪卡 · ' : '' }}{{ l.content.replace(/^\[[\d:~-]+\]\s*/, '').replace(/!\[\]\(assets\/[a-f0-9]+\.png\)$/,'') }}
            <img v-if="screenshotPath(l.content)" :src="assetSource(screenshotPath(l.content)!)" loading="lazy" alt="视频截图" />
          </button>
        </div>
        <button v-if="active.cards" @click="player?.player?.pause(); emit('review')">打开复习队列</button>
      </div>
      <aside v-if="course">
        <h2 v-if="active">课时目录</h2>
        <nav v-else class="row">
          <button v-for="m in ['目录','时间点笔记','闪卡']" :key="m" :aria-pressed="overview===m" @click="showOverview(m)">{{ m }}</button>
        </nav>
        <p>{{ summary(course).done }} / {{ course.lessons.length }} 课已完成 · {{ summary(course).notes }} 条笔记 · {{ summary(course).cards }} 张闪卡</p>
        <template v-if="overview === '目录'">
        <div v-for="({item,video},i) in directory" :key="item.video_id" class="entry row">
          <span class="index">{{ video?.done ? '✓' : String(i+1).padStart(2,'0') }}</span>
          <button class="title" :aria-current="current===i ? 'step' : undefined" :disabled="!video" @click="video && play(video,course)">
            <strong>{{ item.title }}</strong><small>{{ video ? detail(video) : '视频块不可用，请检查回收站或编辑课程' }}</small>
          </button>
          <button v-if="video && !active" @click="update(video.done ? 'undo' : 'complete',video)">{{ video.done ? '撤销完成' : '标为学完' }}</button>
        </div>
        </template>
        <template v-else>
          <p v-if="!grouped.size">还没有{{ overview }}。</p>
          <template v-for="{item,video} in directory" :key="item.video_id">
            <div v-if="video && grouped.has(video.block_id)" class="entry">
              <strong>{{ item.title }}</strong>
              <div v-for="line in grouped.get(video.block_id)" :key="line.id" class="row line">
                <button v-if="line.start !== null" @click="play(video,course,line.start/1000)">{{ stamp(line.start) }}</button>
                <button class="title" @click="emit('locate',video.page_id,line.id)">{{ line.content.replace(/^\[[\d:~-]+\]\s*/, '') }}</button>
              </div>
            </div>
          </template>
        </template>
      </aside>
    </div>
    <CourseEditor v-if="editor" :course="editing" :videos="data.videos" :graph-id="props.graphId"
      :import-video="importVideo" :notice="notice" @busy="emit('busy',$event)" @close="editor=false" @saved="saved" />
  </section>
</template>

<style scoped>
.study { container-type: inline-size; font-size: 14px; }
.row { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
.push { margin-left: auto; }
h1,h2,h3 { margin: 0; font-weight: 600; line-height: 1.35; }
h1 { font-size: 26px; }
h2 { font-size: 19px; }
h3 { font-size: 16px; margin-top: 20px; }
header { margin-bottom: 24px; }
button,input { border: 1px solid var(--divider); padding: 6px 10px; border-radius: 6px; font: inherit; background: var(--content-bg); color: inherit; max-width: 100%; }
button { cursor: pointer; }
button:hover, button[aria-pressed=true], button[aria-current] { background: var(--hover); }
button:disabled { cursor: default; opacity: .65; }
button:focus-visible,input:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
.primary { background: var(--text); color: var(--content-bg); border-color: transparent; font-weight: 600; }
.primary:hover { background: var(--text); opacity: .9; }
input[type=number],.time { width: 72px; }
nav { border-bottom: 1px solid var(--divider); padding-bottom: 12px; }
nav button,.title { border-color: transparent; background: transparent; }
.title,.grow { flex: 1; min-width: 120px; text-align: left; overflow-wrap: anywhere; }
.title strong { font-size: 16px; font-weight: 600; }
small { font-size: 13px; display: block; margin-top: 4px; opacity: .84; }
.resume { padding: 20px; background: var(--left-bg); border-radius: 10px; margin-bottom: 24px; }
.resume h2 { margin: 6px 0; }
.entry { padding: 12px 0; border-bottom: 1px solid var(--divider); }
.empty { padding: 54px 12px; text-align: center; }
.meter { width: 160px; margin-right: 20px; }
progress { width: 100%; height: 7px; accent-color: var(--accent); }
.split { display: grid; grid-template-columns: minmax(0,1fr) minmax(260px,30%); gap: 24px; }
.split aside { max-height: 74vh; overflow-y: auto; }
.split .entry { padding: 4px 0; }
.index,.time { font-variant-numeric: tabular-nums; }
.lesson { min-width: 0; max-width: 900px; }
.screen { aspect-ratio: 16/9; height: auto; margin-top: 14px; overflow: hidden; border-radius: 8px; }
.controls { margin: 14px 0; }
.compose { padding: 12px; background: var(--left-bg); border-radius: 8px; }
.answer { width: 100%; box-sizing: border-box; margin-top: 8px; }
.line { padding-block: 6px; }
.line img { display:block; max-width:min(100%,260px); margin-top:6px; border-radius:4px; }
.caption { text-align:center; margin:8px 0; white-space:pre-wrap; }
.timeline { height: 5px; margin: 22px 8px; position: relative; background: var(--divider); border-radius: 5px; }
.timeline button { position: absolute; top: 50%; transform: translate(-50%,-50%); padding: 0; width: 14px; height: 14px; border-radius: 50%; background: var(--text); }
[role=alert] { color: var(--error-text,#ffc0ad); }
@container (max-width: 800px) {
  .split { grid-template-columns: minmax(0,1fr); }
  .meter { width: 100px; margin-right: 0; }
  nav input { width: 100%; }
}
</style>
