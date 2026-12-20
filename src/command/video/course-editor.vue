<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { parseLessons, type Clip, type Course, type Lesson } from './study'
import { onlineVideoFromUrl, onlineVideoPath, videoPlatformLabel } from './video-source'

const props = defineProps<{ graphId: number; course?: Course; videos: Clip[]; notice: string
  importVideo: (file: File, clipboard: boolean) => Promise<string> }>()
const emit = defineEmits<{ close: []; saved: [id?: number]; busy: [value: boolean] }>()
const dialog = ref<HTMLDialogElement>()
const name = ref(props.course?.name ?? '')
const items = ref<Lesson[]>(props.course?.lessons.map(l => ({ ...l })) ?? [])
const mode = ref('链接')
const links = ref('')
const end = ref<number>()
type Catalog = { title: string; pages: { part: number; title: string; duration: number }[]
  season: string; episodes: { id:string; title:string; part:number }[] }
const source = computed(() => {
  if (links.value.trim().includes('\n')) return
  const video = onlineVideoFromUrl(links.value)?.video
  return video?.platform === 'bilibili' ? video : undefined
})
const catalog = ref<Catalog>()
const fetching = ref(false)
const lookupError = ref('')
const retry = ref(0)
watch([source, retry], ([video], _, cleanup) => {
  catalog.value = undefined
  lookupError.value = ''
  fetching.value = !!video
  if (!video) return
  let stale = false
  const timer = setTimeout(async () => {
    try {
      const data = await invoke<Catalog>('bilibili_catalog', { id: video.id })
      if (stale) return
      catalog.value = data
      if (!name.value.trim()) name.value = (data.title || video.id).slice(0,100)
    } catch (e) { if (!stale) lookupError.value = String(e) }
    finally { if (!stale) fetching.value = false }
  }, 400)
  cleanup(() => { stale = true; clearTimeout(timer) })
})
const filter = ref('')
const working = ref(false)
const removing = ref(false)
const failure = ref('')
const available = computed(() => props.videos.filter(v =>
  [v.page, v.title, v.external_id].join(' ').toLowerCase().includes(filter.value.trim().toLowerCase())))
onMounted(() => dialog.value?.showModal())
function append() {
  try {
    const video = source.value
    if (catalog.value && video) {
      const range = catalog.value.pages.filter(p => p.part >= video.part && (!end.value || p.part <= end.value))
      if (!range.length || (end.value && range[range.length-1]?.part !== end.value)) throw new Error('分 P 范围超出目录，请检查链接和结束 P')
      if (range.length + items.value.length > 1000) throw new Error('单门课程最多 1000 课，请缩小范围')
      items.value.push(...range.map(p => ({ path: onlineVideoPath({ ...video, part:p.part }),
        title: p.title === 'P' + p.part ? p.title : 'P' + p.part + ' · ' + p.title })))
    } else items.value.push(...parseLessons(links.value, end.value || undefined))
    links.value = ''; end.value = undefined; failure.value = ''
  } catch (e) { failure.value = (e as Error).message }
}
function appendSeason() {
  const data = catalog.value
  if (!data?.episodes.length) return
  if (items.value.length + data.episodes.length > 1000) { failure.value = '单门课程最多 1000 课'; return }
  if (data.season && (!name.value.trim() || name.value===data.title.slice(0,100))) name.value=data.season.slice(0,100)
  items.value.push(...data.episodes.map((p,i)=>({
    path:onlineVideoPath({platform:'bilibili',id:p.id,part:p.part}), title:(i+1)+' · '+p.title,
  })))
  links.value=''; end.value=undefined; failure.value=''
}
function files(event: Event) {
  const input = event.target as HTMLInputElement
  const list = Array.from(input.files ?? []).filter(f => /\.(mp4|webm)$/i.test(f.name))
    .sort((a,b) => (a.webkitRelativePath || a.name).localeCompare(b.webkitRelativePath || b.name, 'zh-CN', { numeric: true }))
  failure.value = list.length ? '' : '没有找到 MP4 或 WebM 视频'
  for (const file of list) items.value.push({ title: file.name.replace(/\.[^.]+$/, ''), file })
  input.value = ''
}
function move(index: number, step: number) {
  const item = items.value.splice(index, 1)[0]
  if (item) items.value.splice(index + step, 0, item)
}
async function submit() {
  if (working.value || fetching.value) return
  if (!removing.value && links.value.trim()) {
    append()
    if (links.value.trim()) return
  }
  if (!removing.value && (!name.value.trim() || !items.value.length || items.value.length > 1000 || items.value.some(i => !i.title.trim()))) {
    failure.value = '请填写课程和课时名称，加入 1–1000 个课时'
    return
  }
  working.value = true
  emit('busy', true)
  failure.value = ''
  try {
    if (removing.value) {
      await invoke('remove_course', { id: props.course?.id })
      emit('saved')
      return
    }
    for (const item of items.value) {
      if (item.file && !item.path) item.path = await props.importVideo(item.file, false)
    }
    const id = await invoke<number>('save_course', { graphId: props.graphId, id: props.course?.id ?? null,
      name: name.value.trim(), items: items.value.map(({ title, block_id, video_id, path }) => ({ title, block_id, video_id, path })) })
    emit('saved', id)
  } catch (e) {
    failure.value = String(e).includes('UNIQUE constraint') ? '已有同名课程，请换一个名称' : String(e)
  } finally {
    working.value = false
    emit('busy', false)
  }
}
</script>

<template>
  <dialog ref="dialog" aria-labelledby="course-heading" @cancel.prevent="!working && emit('close')">
    <h2 id="course-heading">{{ removing ? '移除课程' : course ? '编辑课程' : '新建课程' }}</h2>
    <form @submit.prevent="submit">
      <fieldset :disabled="working">
        <p v-if="removing">移除「{{ course?.name }}」的课程编排？视频文件、笔记、闪卡和学习进度都会保留。</p>
        <template v-else>
          <label>课程名称 <input v-model="name" autofocus required maxlength="100" placeholder="例如 Spring 核心原理" /></label>
          <div class="bar">
            <button v-for="m in ['链接','本地视频','已有笔记']" :key="m" type="button" :aria-pressed="mode === m" @click="mode = m">{{ m }}</button>
          </div>
          <template v-if="mode === '链接'">
            <textarea v-model="links" rows="3" aria-label="视频链接" placeholder="粘贴 B 站或 YouTube 链接，每行一个"></textarea>
            <div class="bar">
              <label>B 站结束 P <input v-model.number="end" type="number" min="1" max="9999" placeholder="可选" /></label>
              <button type="button" :disabled="fetching" @click="append">{{ fetching ? '读取目录中…' : '加入目录' }}</button>
              <button v-if="lookupError" type="button" @click="retry++">重试</button>
            </div>
            <small v-if="catalog && source" role="status">已读取 {{ catalog.pages.length }} 个分 P，从 P{{ source.part }} 开始。结束 P 留空将添加到最后一集。</small>
            <small v-else-if="lookupError" role="alert">{{ lookupError }}</small>
            <small v-else>粘贴单个 B 站完整链接后自动获取分 P。多个链接按行单独添加。</small>
            <div v-if="catalog?.episodes?.length" class="bar">
              <span>合集「{{ catalog.season }}」</span>
              <button type="button" @click="appendSeason">加入合集目录（{{ catalog.episodes.length }} 集）</button>
            </div>
          </template>
          <template v-else-if="mode === '本地视频'">
            <p>支持 MP4 和 WebM，按文件名自然排序。保存时会复制到本地附件库。</p>
            <label>选择文件 <input type="file" accept=".mp4,.webm" multiple @change="files" /></label>
            <label>选择文件夹 <input type="file" webkitdirectory multiple @change="files" /></label>
          </template>
          <template v-else>
            <input v-model="filter" aria-label="查找已有视频" placeholder="搜索页面名或视频编号" />
            <div class="picker">
              <p v-if="!available.length">没有匹配的视频笔记</p>
              <button v-for="v in available" :key="v.id + '-' + v.block_id" type="button"
                :disabled="items.some(i => i.video_id === v.id)"
                @click="items.push({ block_id:v.block_id,video_id:v.id,title:v.title || v.page })">
                ＋ {{ v.page }} · {{ videoPlatformLabel(v.platform) }} · {{ v.external_id }} {{ v.platform === 'bilibili' ? 'P' + v.part : '' }}
              </button>
            </div>
          </template>
          <h3>课时目录 · {{ items.length }}</h3>
          <div class="items">
            <div v-for="(item,i) in items" :key="i" class="bar">
              <span>{{ i+1 }}</span>
              <input v-model="item.title" :aria-label="'第 ' + (i+1) + ' 课名称'" maxlength="300" required />
              <button type="button" title="上移" :disabled="!i" @click="move(i,-1)">↑</button>
              <button type="button" title="下移" :disabled="i === items.length - 1" @click="move(i,1)">↓</button>
              <button type="button" @click="items.splice(i,1)">移除</button>
            </div>
          </div>
        </template>
        <p v-if="failure" role="alert">{{ failure }}</p>
        <p v-if="working" role="status">{{ notice || '正在保存…' }}</p>
        <footer class="bar">
          <button v-if="course && !removing" type="button" @click="removing = true">移除课程</button>
          <button class="right" type="button" @click="removing ? removing = false : emit('close')">取消</button>
          <button class="primary" :disabled="fetching">{{ removing ? '确认移除' : '保存课程' }}</button>
        </footer>
      </fieldset>
    </form>
  </dialog>
</template>

<style scoped>
dialog { width: min(640px, calc(100% - 48px)); max-height: 85vh; padding: 22px; box-sizing: border-box; border: 1px solid var(--divider); background: var(--content-bg); color: var(--text); border-radius: 12px; overflow-wrap: anywhere; }
dialog::backdrop { background: #071c24b5; }
fieldset { padding: 0; margin: 0; border: 0; min-width: 0; }
h2 { margin: 0 0 18px; font-size: 20px; }
h3 { font-size: 15px; margin: 20px 0 4px; }
.bar, label { display: flex; align-items: center; gap: 8px; margin: 8px 0; flex-wrap: wrap; }
input, textarea, button { font: inherit; color: inherit; padding: 6px 9px; background: var(--content-bg); border: 1px solid var(--divider); border-radius: 5px; }
input { flex: 1; min-width: 80px; }
input[type=number] { width: 70px; }
textarea { width: 100%; box-sizing: border-box; resize: vertical; }
button { cursor: pointer; }
button:disabled { opacity: .45; cursor: default; }
button:hover, button[aria-pressed=true] { background: var(--hover); }
.primary { background: var(--text); color: var(--content-bg); }
.primary:hover { background: var(--text); opacity: .9; }
.right { margin-left: auto; }
.picker, .items { max-height: 28vh; overflow-y: auto; }
.picker button { border: 0; display: block; text-align: left; }
.items span { width: 2em; }
footer { padding-top: 14px; border-top: 1px solid var(--divider); }
[role=alert] { color: var(--error-text,#ffc0ad); }
small { font-size: 13px; opacity: .85; }
</style>
