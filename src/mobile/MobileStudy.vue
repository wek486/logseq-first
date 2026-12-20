<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import { localDay } from '../command/journal-date'
import VideoPlayer from '../command/video/video-player.vue'
import { anchorMarkup, formatTimestamp, leadingTimestamp, parseTimestamp } from '../command/video/timestamp'
import { onlineVideoPage, videoPlatformLabel, type OnlineVideo } from '../command/video/video-source'
import { keyOf, matches, type Clip, type Course, type Library, type Line } from '../command/video/study'
import { openExternal } from './native'
import { requestVideo, requestedVideos, syncState, videoArrived } from './sync'

// 手机学习中心：看课程进度、继续上次的课时、标记完成、记时间点笔记。课程本身在电脑上编排。
const props = defineProps<{ graph?: number; version: number }>()
const emit = defineEmits<{ open: [pageId: number, blockId: number] }>()
const data = ref<Library>({ courses: [], videos: [], goal: 1 })
const loaded = ref(false)
const failure = ref('')
const working = ref(false)
const today = ref(localDay())
const filters = ['课程', '全部视频', '稍后看', '已学完'] as const
const filter = ref<(typeof filters)[number]>('课程')
const courseId = ref<number>()
const active = ref<Clip>()
const lines = ref<Line[]>([])
const player = ref<InstanceType<typeof VideoPlayer>>()
const start = ref(0)
const seconds = ref(0)
const source = ref('')
const missing = ref(false)
const asked = ref(false)
const goalOpen = ref(false)
const goal = ref(1)
const time = ref('')
const text = ref('')
const card = ref(false)
const answer = ref('')

const byKey = computed(() => new Map(data.value.videos.map(v => [keyOf(v), v])))
const course = computed(() => data.value.courses.find(c => c.id === courseId.value))
const completed = computed(() => new Set(data.value.videos.filter(v => v.done === today.value).map(v => v.id)).size)
const recent = computed(() => data.value.videos.find(v => v.last && !v.done))
const lessons = (c: Course) => c.lessons.map(item => ({ item, video: byKey.value.get(item.video_id + '/' + item.block_id) }))
const directory = computed(() => course.value ? lessons(course.value) : [])
const courses = computed(() => data.value.courses.map(c => {
  const clips = lessons(c).flatMap(l => l.video ? [l.video] : [])
  const done = clips.filter(v => v.done).length
  const next = clips.find(v => !v.done && v.last) ?? clips.find(v => !v.done) ?? clips[0]
  return { course: c, done, next, total: c.lessons.length, watched: clips.reduce((n, v) => n + (v.watched || 0), 0) }
}))
const clips = computed(() => data.value.videos.filter(v =>
  filter.value === '稍后看' ? v.later : filter.value === '已学完' ? !!v.done : true))
const current = computed(() => directory.value.findIndex(l => l.video && active.value && matches(l.item, active.value)))
const next = computed(() => current.value < 0 ? undefined : directory.value.slice(current.value + 1).find(l => l.video)?.video)
const online = computed<OnlineVideo | undefined>(() => {
  const v = active.value
  return v && v.platform !== 'local' ? { platform: v.platform, id: v.external_id, part: v.part } : undefined
})
const notes = computed(() => lines.value.flatMap(l => {
  const t = leadingTimestamp(l.content)
  return [{ line: l, start: t?.start, text: (t ? l.content.slice(t.markup.length) : l.content).replace(/\s*#card\b/i, '').trim() }]
}))
const label = (v: Clip) => v.title || v.page
const stamp = (ms: number) => formatTimestamp(ms / 1000)
const percent = (v: Clip) => v.done ? 100 : v.duration ? Math.min(99, Math.round(v.progress / v.duration * 100)) : 0
const detail = (v: Clip) => [videoPlatformLabel(v.platform), v.platform === 'bilibili' ? 'P' + v.part : '',
  v.done ? '已学完' : v.progress ? '看到 ' + stamp(v.progress) : '', v.duration ? '共 ' + stamp(v.duration) : '',
  v.notes ? v.notes + ' 条笔记' : ''].filter(Boolean).join(' · ')

async function refresh() {
  try {
    const result = await invoke<Library>('study_library')
    data.value = result
    today.value = localDay()
    goal.value = result.goal
    loaded.value = true
    if (courseId.value && !course.value) courseId.value = undefined
    // 课时块被同步删掉时退出播放，否则保留正在看的视频和播放器。
    const v = active.value && result.videos.find(c => keyOf(c) === keyOf(active.value!))
    if (active.value && !v) close()
    else if (v) active.value = Object.assign(v, { progress: Math.max(v.progress, Math.round(seconds.value * 1000)) })
    if (!result.courses.length && result.videos.length && filter.value === '课程') filter.value = '全部视频'
  } catch (e) { failure.value = String(e) }
}
function close() {
  active.value = undefined
  lines.value = []
  source.value = ''
  failure.value = text.value = time.value = answer.value = ''
  card.value = false
}
function openCourse(id?: number) {
  close()
  courseId.value = id
  document.querySelector('.mobile-app > main')?.scrollTo(0, 0)
}
async function readNotes(v: Clip) {
  const result = await invoke<Line[]>('lesson_notes', { blockId: v.block_id })
  if (active.value === v) lines.value = result
  v.notes = result.filter(l => l.start !== null).length
  v.cards = result.filter(l => l.card).length
}
function loadSource(v: Clip) {
  source.value = ''
  missing.value = false
  if (v.platform !== 'local') return
  invoke<string>('video_file', { path: v.external_id }).then(file => {
    if (active.value !== v) return
    source.value = convertFileSrc(file)
    videoArrived(v.external_id)
  }).catch(() => {
    if (active.value !== v) return
    missing.value = true
    asked.value = props.graph !== undefined && requestedVideos(props.graph).includes(v.external_id)
  })
}
async function play(v: Clip, c?: Course) {
  if (active.value && keyOf(active.value) === keyOf(v)) return
  close()
  if (c) courseId.value = c.id
  active.value = v
  start.value = seconds.value = v.done || (v.duration && v.progress >= v.duration) ? 0 : v.progress / 1000
  loadSource(v)
  document.querySelector('.mobile-app > main')?.scrollTo(0, 0)
  try { await readNotes(v) } catch (e) { failure.value = String(e) }
}
function resume(v: Clip) {
  void play(v, data.value.courses.find(c => c.lessons.some(l => matches(l, v))))
}
function sample(value: number, duration?: number) {
  const v = active.value
  if (!v || !Number.isFinite(value)) return
  seconds.value = value
  if (duration && Number.isFinite(duration)) v.duration = Math.round(duration * 1000)
  if (value > 0) {
    v.progress = Math.round(value * 1000)
    v.last = new Date().toISOString().slice(0, 19).replace('T', ' ')
  }
}
function download() {
  if (!active.value) return
  asked.value = true
  void requestVideo(active.value.external_id)?.catch(() => {})
}
function seek(at: number) {
  try {
    const p = player.value?.player
    if (!p) return
    p.seekTo(at, true)
    p.element.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
  } catch (e) { failure.value = String(e) }
}
async function update(action: 'later' | 'complete' | 'undo' | 'goal', v?: Clip) {
  if (working.value) return false
  working.value = true
  failure.value = ''
  try {
    today.value = localDay()
    await invoke('set_study', { videoId: v?.id ?? null, action, day: today.value, goal: v ? null : goal.value })
    if (!v) { data.value.goal = goal.value; goalOpen.value = false; return true }
    for (const clip of data.value.videos.filter(c => c.id === v.id)) {
      if (action === 'later') clip.later = !clip.later
      if (action === 'complete') { clip.done ||= today.value; clip.later = false }
      if (action === 'undo') clip.done = null
    }
    return true
  } catch (e) { failure.value = String(e); return false }
  finally { working.value = false }
}
async function complete() {
  const v = active.value
  if (v && await update('complete', v) && next.value && !text.value.trim()) void play(next.value, course.value)
}
function now() {
  time.value = formatTimestamp(player.value?.player?.getCurrentTime() ?? seconds.value)
}
async function saveNote() {
  const v = active.value
  if (!v || working.value || !text.value.trim()) return
  const at = time.value.trim() ? parseTimestamp(time.value) : player.value?.player?.getCurrentTime() ?? seconds.value
  if (at === undefined || !Number.isFinite(at)) { failure.value = '请填写有效的时间点，例如 03:15'; return }
  if (v.duration && at * 1000 > v.duration) { failure.value = '时间点超过视频时长'; return }
  if (card.value && !answer.value.trim()) { failure.value = '请填写闪卡答案'; return }
  working.value = true
  failure.value = ''
  try {
    await invoke('add_lesson_note', { blockId: v.block_id, content: anchorMarkup({ start: at }) + text.value.trim(),
      answer: card.value ? answer.value.trim() : null, day: localDay() })
    text.value = time.value = answer.value = ''
    card.value = false
    await readNotes(v)
  } catch (e) { failure.value = String(e) }
  finally { working.value = false }
}
function openSite() {
  if (online.value) void openExternal(onlineVideoPage(online.value, seconds.value || undefined))
}
/** 系统返回键：课时 → 课程目录 → 学习首页。已经在首页时返回 false。 */
function back() {
  if (active.value) {
    const id = courseId.value
    close()
    courseId.value = id
    void refresh()
    return true
  }
  if (courseId.value) { openCourse(); return true }
  return false
}
defineExpose({ back })

let timer: ReturnType<typeof setInterval>
onMounted(() => {
  void refresh()
  timer = setInterval(() => { today.value = localDay() }, 60000)
})
onUnmounted(() => clearInterval(timer))
watch(() => props.version, () => {
  void refresh()
  if (active.value?.platform === 'local' && missing.value) loadSource(active.value)
})
</script>

<template>
  <section class="study" aria-label="学习">
    <header>
      <button v-if="active || course" class="up" @click="back()">‹ {{ active && course ? course.name : '学习' }}</button>
      <h1 v-else>学习</h1>
      <button v-if="!goalOpen" class="goal" @click="goalOpen = true">今日 {{ completed }} / {{ data.goal }} 课</button>
    </header>
    <form v-if="goalOpen" class="goal-form" @submit.prevent="update('goal')">
      <label>每日目标 <input v-model.number="goal" type="number" inputmode="numeric" min="1" max="100" required /> 课</label>
      <button type="button" @click="goalOpen = false; goal = data.goal">取消</button>
      <button class="primary" :disabled="working">保存</button>
    </form>
    <p v-if="failure" role="alert" class="failure">{{ failure }}</p>
    <p v-if="!loaded && !failure" class="empty">正在读取课程…</p>

    <template v-if="active">
      <h2 class="lesson-title">{{ label(active) }}</h2>
      <div class="screen">
        <VideoPlayer v-if="online || source" ref="player" :key="keyOf(active)" plain :src="source || undefined" :online="online"
          :graph-id="graph" :video-id="active.id" :start="start || undefined" @sample="sample" @error="failure = $event" @ended="complete" />
        <div v-else-if="missing" class="missing">
          <template v-if="asked">{{ syncState.state === 'syncing' ? '视频下载中，可在底部查看进度' : '已加入下载，下次与电脑同步时传到本机' }}</template>
          <template v-else>这段视频还不在手机上<button class="primary" @click="download">下载到本机</button></template>
        </div>
      </div>
      <p class="meta">{{ detail(active) }}</p>
      <p v-if="active.platform === 'bilibili'" class="hint">B 站播放器不提供播放进度，看完请点「标为学完」。</p>
      <div class="actions">
        <button v-if="!active.done" class="primary" :disabled="working" @click="complete">标为学完</button>
        <button v-else :disabled="working" @click="update('undo', active)">取消学完</button>
        <button :aria-pressed="active.later" :disabled="working" @click="update('later', active)">{{ active.later ? '已在稍后看' : '稍后看' }}</button>
        <button v-if="next" @click="play(next, course)">下一课 ›</button>
        <button v-if="online" @click="openSite">在{{ active.platform === 'bilibili' ? ' B 站' : ' YouTube' }}打开</button>
        <button @click="emit('open', active.page_id, active.block_id)">笔记页</button>
      </div>
      <h3>时间点笔记</h3>
      <ul v-if="notes.length" class="notes">
        <li v-for="n in notes" :key="n.line.id">
          <button class="at" :disabled="n.start === undefined" @click="n.start !== undefined && seek(n.start)">{{ n.start === undefined ? '闪卡' : formatTimestamp(n.start) }}</button>
          <span>{{ n.text }}<small v-if="n.line.card"> · 闪卡</small></span>
        </li>
      </ul>
      <p v-else class="none">还没有笔记。看到要点时在下面记一笔。</p>
      <form class="note" @submit.prevent="saveNote">
        <div class="row">
          <input v-model="time" aria-label="时间点" placeholder="当前时间" inputmode="numeric" />
          <button type="button" @click="now">取当前时间</button>
        </div>
        <textarea v-model="text" rows="2" :placeholder="card ? '问题' : '这一刻的要点'" aria-label="笔记内容" />
        <label class="check"><input v-model="card" type="checkbox" /> 做成闪卡</label>
        <textarea v-if="card" v-model="answer" rows="2" placeholder="答案" aria-label="闪卡答案" />
        <button class="primary" :disabled="working || !text.trim()">记下来</button>
      </form>
    </template>

    <template v-else-if="course">
      <h2>{{ course.name }}</h2>
      <p class="meta">已完成 {{ directory.filter(l => l.video?.done).length }} / {{ course.lessons.length }} 课</p>
      <ol class="list">
        <li v-for="(l, i) in directory" :key="l.item.video_id + '/' + l.item.block_id">
          <button :disabled="!l.video" @click="l.video && play(l.video, course)">
            <span class="num" :class="{ done: l.video?.done }">{{ l.video?.done ? '✓' : i + 1 }}</span>
            <span class="body"><strong>{{ l.item.title }}</strong>
              <small>{{ l.video ? detail(l.video) : '课时所在页面已删除' }}</small>
              <progress v-if="l.video && !l.video.done && l.video.progress" :value="percent(l.video)" max="100"></progress>
            </span>
          </button>
        </li>
      </ol>
    </template>

    <template v-else-if="loaded">
      <button v-if="recent" class="resume" @click="resume(recent)">
        <small>继续学习</small><strong>{{ label(recent) }}</strong>
        <span>从 {{ stamp(recent.progress) }} 继续 · {{ videoPlatformLabel(recent.platform) }}</span>
      </button>
      <div class="filters" role="group" aria-label="筛选">
        <button v-for="f in filters" :key="f" :aria-pressed="filter === f" @click="filter = f">{{ f }}</button>
      </div>
      <template v-if="filter === '课程'">
        <p v-if="!courses.length" class="empty">还没有课程。在电脑上的学习中心新建课程，同步后会出现在这里。</p>
        <ul class="list">
          <li v-for="row in courses" :key="row.course.id">
            <button @click="openCourse(row.course.id)">
              <span class="body"><strong>{{ row.course.name }}</strong>
                <small>已完成 {{ row.done }} / {{ row.total }} 课<template v-if="row.watched"> · 累计 {{ stamp(row.watched) }}</template></small>
                <progress :value="row.done" :max="row.total || 1"></progress>
              </span>
            </button>
            <button v-if="row.next" class="go" @click="play(row.next, row.course)">{{ row.done === row.total ? '重学' : row.next.last || row.done ? '继续' : '开始' }}</button>
          </li>
        </ul>
      </template>
      <template v-else>
        <p v-if="!clips.length" class="empty">{{ filter === '全部视频' ? '笔记里还没有视频。' : '这里还是空的。' }}</p>
        <ul class="list">
          <li v-for="v in clips" :key="keyOf(v)">
            <button @click="resume(v)">
              <span class="body"><strong>{{ label(v) }}</strong><small>{{ detail(v) }}</small>
                <progress v-if="!v.done && v.progress" :value="percent(v)" max="100"></progress>
              </span>
            </button>
          </li>
        </ul>
      </template>
    </template>
  </section>
</template>

<style scoped>
.study { overflow-wrap: anywhere; }
header { display: flex; align-items: center; justify-content: space-between; gap: 10px; margin-bottom: 14px; }
h1 { font-size: 26px; margin: 0; }
h2 { font-size: 20px; margin: 4px 0 6px; line-height: 1.4; }
h3 { font-size: 16px; margin: 22px 0 6px; }
button { border: 0; background: transparent; color: inherit; font: inherit; min-height: 44px; }
button:active { opacity: .65; }
button:disabled { opacity: .45; }
.primary { background: var(--accent); color: white; font-weight: 650; border-radius: 10px; padding: 0 14px; }
.up { color: var(--accent); padding: 0; text-align: left; font-size: 16px; }
.goal { color: var(--accent); font-size: 14px; padding: 0 12px; border-radius: 22px; background: #eaf0ed; white-space: nowrap; }
.goal-form { display: flex; align-items: center; gap: 6px; margin-bottom: 12px; }
.goal-form label { flex: 1; color: var(--muted); }
.goal-form input { width: 64px; min-height: 40px; font-size: 16px; text-align: center; border: 1px solid var(--line); border-radius: 10px; }
.failure { color: #b3261e; margin: 8px 0; }
.empty, .none { color: var(--muted); text-align: center; margin: 32px 0; line-height: 1.7; }
.none { margin: 8px 0; text-align: left; font-size: 14px; }
.resume { display: grid; gap: 3px; width: 100%; padding: 14px 16px; margin-bottom: 14px; border-radius: 16px; text-align: left;
  background: linear-gradient(135deg, #1d6f5a, #2f8f74); color: white; }
.resume small, .resume span { opacity: .85; font-size: 13px; }
.resume strong { font-size: 17px; }
.filters { display: flex; padding: 3px; border-radius: 14px; background: #eaf0ed; }
.filters button { flex: 1; color: var(--muted); font-size: 15px; }
.filters [aria-pressed=true] { background: white; color: var(--accent); font-weight: 650; border-radius: 11px; box-shadow: 0 1px 3px #23453715; }
.list { list-style: none; padding: 0; margin: 10px 0 0; }
.list li { display: flex; align-items: center; border-bottom: 1px solid var(--line); }
.list li > button:first-child { flex: 1; min-width: 0; display: flex; align-items: flex-start; gap: 12px; padding: 13px 0; text-align: left; }
.body { flex: 1; min-width: 0; display: grid; gap: 4px; }
.body small, .meta { color: var(--muted); font-size: 13px; }
progress { width: 100%; height: 5px; appearance: none; border: 0; border-radius: 3px; background: #e5ece8; overflow: hidden; }
progress::-webkit-progress-bar { background: #e5ece8; }
progress::-webkit-progress-value { background: var(--accent); }
.num { flex: none; display: grid; place-items: center; width: 28px; height: 28px; border-radius: 50%; background: #eaf0ed; color: var(--muted); font-size: 13px; }
.num.done { background: var(--accent); color: white; }
.go { color: var(--accent); font-weight: 650; padding: 0 4px 0 12px; }
.lesson-title { margin-top: 0; }
.screen { margin: 0 -16px; aspect-ratio: 16 / 9; background: #041519; }
.missing { height: 100%; display: grid; place-content: center; gap: 12px; padding: 16px; color: #d8e6e1; text-align: center; }
.meta { margin: 8px 0 0; }
.hint { margin: 6px 0 0; color: #6b4e00; font-size: 13px; }
.actions { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 10px; }
.actions button:not(.primary) { color: var(--accent); padding: 0 12px; border-radius: 10px; background: #eaf0ed; }
.actions [aria-pressed=true] { font-weight: 650; }
.notes { list-style: none; padding: 0; margin: 0; }
.notes li { display: flex; align-items: baseline; gap: 10px; padding: 4px 0; border-bottom: 1px solid var(--line); line-height: 1.5; }
.at { flex: none; min-width: 58px; color: var(--accent); font-variant-numeric: tabular-nums; font-weight: 650; text-align: left; }
.notes small { color: var(--muted); }
.note { display: grid; gap: 8px; margin-top: 12px; }
.note .row { display: flex; gap: 8px; }
.note input:not([type=checkbox]), .note textarea { flex: 1; min-height: 44px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 10px;
  background: white; color: inherit; font: inherit; font-size: 16px; }
.note .row button { color: var(--accent); padding: 0 10px; }
.check { display: flex; align-items: center; gap: 8px; color: var(--muted); font-size: 14px; }
.check input { width: 20px; height: 20px; }
</style>
