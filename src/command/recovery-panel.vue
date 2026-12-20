<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { flattenPage } from './note-transfer'
import { localDay } from './journal-date'
import LanPanel from './lan-panel.vue'

type Page = { id: number; title: string; journal_day: string | null }
type Block = { id: number; content: string; parent_id: number | null; position: number }
type Version = { id: number; saved_at: number; before_restore: boolean; count: number }
type History = { versions: Version[]; blocks: Block[] }
type Entry = { name: string; stamp: number; size: number; kind: 'auto' | 'manual' | 'safety' | 'sync' }
type Status = { hours: number; keep: number; directory: string; failure: string | null; entries: Entry[] }

const props = defineProps<{ graphId: number; graphName: string; page?: Page; mobile?: boolean }>()
const mode = ref('本机备份')
const syncing = ref(false)
const importName = ref('')
const emit = defineEmits<{ busy: [value: boolean]; restored: [id: number]; switch: [id: number] }>()
const status = ref<Status>()
const history = ref<History>()
const selected = ref<Version>()
const current = ref<Block[]>([])
const backup = ref<Entry>()
const newName = ref('')
const confirm = ref(false)
const working = ref('')
const message = ref('')
const failure = ref('')
const labels = { auto: '自动', manual: '手动', safety: '页面恢复前', sync: '同步前' }
const date = (ms: number) => new Date(ms).toLocaleString('zh-CN', { hour12: false })
const graph = { graphId: props.graphId }
const original = ref(false)
const preview = computed(() => props.page && history.value
  ? flattenPage({ page: props.page, blocks: original.value ? current.value : history.value.blocks }).blocks : [])
const changes = computed(() => {
  const old = new Map(history.value?.blocks.map(b => [b.id, b]))
  let edited = 0, removed = 0
  for (const block of current.value) {
    const before = old.get(block.id)
    if (!before) removed++
    else if (before.content !== block.content || before.parent_id !== block.parent_id || before.position !== block.position) edited++
    old.delete(block.id)
  }
  return '恢复后将新增 ' + old.size + ' 块，修改或移动 ' + edited + ' 块，移除 ' + removed + ' 块。'
})

async function run(label: string, action: () => Promise<void>) {
  if (working.value) return
  working.value = label
  emit('busy', true)
  message.value = failure.value = ''
  try { await action() }
  catch (e) { failure.value = String(e) }
  finally { working.value = ''; emit('busy', false) }
}
async function refresh() {
  status.value = await invoke<Status>('backup_status', graph)
}
function load(version?: number) {
  return run('正在读取…', async () => {
    if (!props.page) return refresh()
    const pageId = props.page.id
    const data = await invoke<History>('page_history', { pageId, version: version ?? null })
    current.value = (await invoke<{ blocks: Block[] }>('load_page', { pageId })).blocks
    selected.value = version ? data.versions.find(v => v.id === version) : data.versions[0]
    history.value = data
    original.value = confirm.value = false
  })
}
function saveSettings() {
  return run('正在保存…', async () => {
    if (!status.value) return
    const { hours, keep } = status.value
    await invoke('backup_settings', { ...graph, hours, keep })
    message.value = '设置已保存，下次自动备份成功后按新数量保留。'
  })
}
function save() {
  return run('正在备份图谱并检查附件…', async () => {
    await invoke('backup_now', graph)
    await refresh()
    message.value = '手动备份已完成。'
  })
}
function restore() {
  return run('正在校验并恢复，请勿退出应用…', async () => {
    if (props.page && selected.value) {
      await invoke('restore_version', { ...graph, pageId: props.page.id, version: selected.value.id, day: localDay() })
      emit('restored', props.page.id)
    } else if (backup.value) {
      const id = await invoke<number>('restore_backup', { ...graph, name: backup.value.name, newName: newName.value.trim() })
      backup.value = undefined
      emit('switch', id)
    }
  })
}
type Documents = { onmessage: ((event: MessageEvent<string>) => void) | null; postMessage: (action: string) => void }
function portable(action: 'import' | 'export') {
  return run('正在处理便携备份，请勿退出…', async () => {
    const port = (window as Window & { NoteDocuments?: Documents }).NoteDocuments
    if (!port) throw new Error('文件选择器不可用，请更新 Android System WebView 后重启应用。')
    if (action === 'export') await invoke('prepare_portable_export', graph)
    try {
      const result = await new Promise<string>(resolve => {
        port.onmessage = event => resolve(event.data)
        port.postMessage(action)
      })
      if (result === 'cancel') return
      if (result !== 'ok') throw new Error(result)
      if (action === 'import') {
        const id = await invoke<number>('import_portable_graph', { newName: importName.value.trim() })
        emit('switch', id)
      } else message.value = '便携备份已导出。'
    } finally { port.onmessage = null }
  })
}
function changeMode(value: string) {
  mode.value = value
  message.value = failure.value = ''
  backup.value = undefined
  if (value === '本机备份') void load()
}
onMounted(() => load())
</script>

<template>
  <section :aria-busy="!!working">
    <strong>{{ page?.title ?? '当前图谱 · ' + graphName }}</strong>
    <div v-if="!page" class="row modes">
      <button v-for="item in (mobile ? ['本机备份','便携文件','局域网同步'] : ['本机备份','局域网同步'])"
        :key="item" :disabled="!!working || syncing" :aria-pressed="mode === item" @click="changeMode(item)">{{ item }}</button>
    </div>
    <LanPanel v-if="mode === '局域网同步'" :mobile="mobile" :graph-id="graphId"
      @busy="syncing = $event; emit('busy', $event)" />
    <fieldset v-else :disabled="!!working">
      <template v-if="page && history">
        <p>保留最近 50 个编辑前版本，可恢复正文、顺序、层级与折叠状态。</p>
        <div v-if="selected" class="columns">
          <div class="versions" aria-label="历史版本">
            <button v-for="v in history.versions" :key="v.id" :aria-pressed="v.id === selected.id" @click="load(v.id)">
              {{ date(v.saved_at * 1000) }}
              <small>{{ v.before_restore ? '恢复前 · ' : '' }}{{ v.count }} 块 · #{{ v.id }}</small>
            </button>
          </div>
          <div>
            <div class="row">
              <button :aria-pressed="!original" @click="original = false">历史版本</button>
              <button :aria-pressed="original" @click="original = true">当前内容</button>
            </div>
            <div class="preview" :key="String(original) + selected.id">
              <p v-if="!preview.length">此版本没有笔记块。</p>
              <div v-for="(b, i) in preview" :key="i" :style="{ paddingLeft: Math.min(12, b.depth) + 'em' }">• {{ b.content || '（空块）' }}</div>
            </div>
            <p>{{ changes }}</p>
          </div>
        </div>
        <p v-else>暂无历史版本。下次修改正文或块结构后，编辑前的内容会出现在这里。</p>
        <div v-if="selected && !confirm" class="row end">
          <button class="primary" @click="confirm = true">恢复此版本</button>
        </div>
        <div v-if="selected && confirm" class="confirm">
          <strong>将本页恢复到 {{ date(selected.saved_at * 1000) }} 的版本？</strong>
          <p>会先备份整个图谱。页面历史不回滚评论、样式、提醒和复习记录，被移除块的关联数据也会移除。如需找回，请使用恢复前的图谱备份。</p>
          <div class="row end"><button @click="confirm = false">取消</button><button class="primary" @click="restore">确认恢复本页</button></div>
        </div>
      </template>
      <template v-else-if="mode === '便携文件'">
        <p>将笔记导出为明文 JSON 文件，最大 64 MiB，不含附件。卸载会清除本机备份，请将文件保存到应用外的安全位置。</p>
        <button class="primary" @click="portable('export')">导出便携备份</button>
        <form class="confirm" @submit.prevent="portable('import')">
          <strong>从便携文件恢复</strong>
          <p>选择本应用导出的 JSON，导入后会打开新图谱，原图谱保留。</p>
          <label>新图谱名称 <input v-model="importName" maxlength="60" required placeholder="输入新名称" /></label>
          <p><button :disabled="!importName.trim()">选择文件并导入</button></p>
        </form>
      </template>
      <template v-else-if="status">
        <form class="row" @submit.prevent="saveSettings">
          <label>自动备份
            <select v-model.number="status.hours">
              <option :value="0">关闭</option><option :value="1">每小时</option><option :value="6">每 6 小时</option>
              <option :value="24">每天</option><option :value="168">每周</option>
            </select>
          </label>
          <label>保留 <input v-model.number="status.keep" type="number" min="1" max="100" required /> 份自动备份</label>
          <button>保存设置</button>
        </form>
        <p>应用运行时每 5 分钟检查当前图谱。自动备份和同步前备份各自按上面的份数保留。手动和页面恢复前备份长期保留。</p>
        <p v-if="mobile">本机备份会随卸载清除。请定期导出便携文件，并另存附件。</p>
        <p v-else class="path">数据库目录 {{ status.directory }}<br />附件保存在上一级的 assets 目录。迁移时请复制整个 backups 文件夹。</p>
        <p v-if="status.failure" role="alert">最近自动备份失败，{{ status.failure }}</p>
        <div v-if="backup" class="confirm">
          <strong>将 {{ date(backup.stamp) }} 的备份恢复到新图谱</strong>
          <p>校验通过后将打开新图谱，原图谱仍可从{{ mobile ? '数据管理' : '图谱菜单' }}切回。</p>
          <form class="row" @submit.prevent="restore">
            <label>新图谱名称 <input v-model="newName" maxlength="60" required /></label>
            <button type="button" @click="backup = undefined">取消</button>
            <button class="primary" :disabled="!newName.trim()">恢复并打开</button>
          </form>
        </div>
        <template v-else>
          <div class="row"><strong>备份记录</strong><button @click="load()">刷新</button>
            <button v-if="!mobile" @click="run('正在打开…', () => invoke<void>('open_backup_folder', graph))">打开备份目录</button>
            <button class="primary right" @click="save">立即备份</button></div>
          <div class="entries">
            <p v-if="!status.entries.length">暂无备份，可点击「立即备份」创建第一份。</p>
            <div v-for="item in status.entries" :key="item.name" class="row entry">
              <span>{{ date(item.stamp) }}</span><small>{{ labels[item.kind] }}</small>
              <small>数据库 {{ (item.size / 1048576).toFixed(2) }} MB</small>
              <button class="right" @click="backup = item; newName = graphName.slice(0, 35) + ' 恢复 ' + item.stamp">恢复到新图谱</button>
            </div>
          </div>
        </template>
      </template>
    </fieldset>
    <p v-if="working || message" role="status">{{ working || message }}</p>
    <p v-if="failure" role="alert">{{ failure }} <button v-if="!history && !status && mode === '本机备份'" @click="load()">重试</button></p>
  </section>
</template>

<style scoped>
section { overflow-wrap: anywhere; font-size: 14px; line-height: 1.55; }
fieldset { border: 0; padding: 0; margin: 10px 0 0; min-width: 0; }
.row { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
.modes { margin:12px 0; padding-bottom:12px; border-bottom:1px solid var(--divider) }
.end { justify-content: flex-end; }
.right { margin-left: auto; }
p { margin: 10px 0; }
small, .path { font-size: 13px; opacity: .8; }
.path { user-select: text; }
button, input, select { font: inherit; color: inherit; border: 1px solid var(--divider); background: var(--content-bg); padding: 5px 9px; border-radius: 5px; max-width: 100%; }
input[type=number] { width: 4em; }
button { cursor: pointer; }
button:hover, [aria-pressed=true], .primary { background: var(--hover); }
.primary, [aria-pressed=true] { border-color: var(--accent); }
button:disabled { opacity: .55; cursor: default; }
.entry { padding: 8px 0; border-bottom: 1px solid var(--divider); }
.columns { display: grid; grid-template-columns: 195px minmax(0, 1fr); gap: 16px; }
.versions, .entries { max-height: 42vh; overflow: auto; }
.versions button { display: block; width: 100%; text-align: left; margin-bottom: 4px; }
.versions small { display: block; }
.preview, .confirm { background: var(--left-bg); border: 1px solid var(--divider); border-radius: 6px; padding: 12px; margin: 10px 0; }
.preview { height: 28vh; overflow: auto; white-space: pre-wrap; user-select: text; }
.preview div { margin: 4px 0; }
[role=alert] { color: var(--error-text, #ffc0ad); }
@media(max-width:600px) { .columns { grid-template-columns: 1fr; } .versions { max-height: 15vh; } }
</style>
