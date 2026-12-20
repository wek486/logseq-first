<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { formatJournalTitle } from './journal-date'
import { downloadText } from './note-transfer'
import RecoveryPanel from './recovery-panel.vue'
import { defaults, readPreferences, type Preferences } from './workspace-preferences'

type Page = { id: number; title: string; journal_day: string | null }
const props = defineProps<{
  action?: string; page?: Page; favorite: boolean; trash: Page[]
  preferences: Preferences; busy: boolean; message: string; failure: string
  graphs: { id: number; name: string }[]; graphId: number
}>()
const emit = defineEmits<{
  close: []; confirm: []; restore: [id: number]; change: [values: Partial<Preferences>]; import: [file: File]
  createGraph: [name: string, files: File[]]; switchGraph: [id: number]
  versionRestored: [id: number]
}>()
const dialog = ref<HTMLDialogElement>()
const recovering = ref(false)
const recovery = computed(() => props.action === '页面历史' || props.action === '备份与恢复')
const tab = ref('常规')
const selectedFile = ref<File>()
const graphFiles = ref<File[]>([])
const graphName = ref('')
const prefsError = ref('')
const css = ref('')
const profile = ref('')
const categories = ['常规', '编辑器', '快捷键', '高级', '更多功能']
const title = computed(() => props.action === '删除本页' ? '移入回收站'
  : props.action === '添加收藏' && props.favorite ? '取消收藏' : props.action)
const settings = computed(() => props.action === '设置' || props.action === '外观' || props.action === '插件')
const pageTitle = (page: Page) => page.journal_day ? formatJournalTitle(page.journal_day) : page.title

watch(() => props.action, async (action) => {
  if (!action) {
    dialog.value?.close()
    return
  }
  tab.value = action === '插件' ? '更多功能' : '常规'
  selectedFile.value = undefined
  graphFiles.value = []
  graphName.value = ''
  prefsError.value = ''
  css.value = props.preferences.customCss
  profile.value = props.preferences.profile
  await nextTick()
  if (!dialog.value?.open) dialog.value?.showModal()
})

function close() {
  if (!props.busy && !recovering.value) emit('close')
}

function chooseFile(event: Event) {
  selectedFile.value = (event.target as HTMLInputElement).files?.[0]
}

function chooseGraphFiles(event: Event) {
  graphFiles.value = Array.from((event.target as HTMLInputElement).files ?? [])
  if (!graphName.value && graphFiles.value.length === 1) {
    graphName.value = graphFiles.value[0].name.replace(/\.[^.]+$/, '').slice(0, 60)
  }
}

async function importSettings(event: Event) {
  const file = (event.target as HTMLInputElement).files?.[0]
  if (!file) return
  prefsError.value = ''
  try {
    const data = JSON.parse(await file.text()) as { format?: string; preferences?: unknown }
    if (data?.format !== 'logseq-first-preferences-v1') throw new Error('请选择由本应用导出的设置文件。')
    const values = readPreferences(data.preferences)
    emit('change', { ...values, customCss: props.preferences.customCss })
  } catch (cause) {
    prefsError.value = cause instanceof Error ? cause.message : String(cause)
  }
}

function exportSettings() {
  const { customCss: _css, ...preferences } = props.preferences
  downloadText('logseq-first-settings.json', JSON.stringify({ format: 'logseq-first-preferences-v1', preferences }, null, 2), 'application/json')
}
</script>

<template>
  <dialog ref="dialog" class="workspace-dialog" :class="{ 'settings-dialog': settings, 'recovery-dialog': recovery }"
    aria-labelledby="workspace-dialog-title" @cancel.prevent="close">
    <template v-if="action">
      <header class="dialog-bar">
        <h2 id="workspace-dialog-title">{{ title }}</h2>
        <button type="button" aria-label="关闭对话框" :disabled="busy || recovering" @click="close">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 4 8 8m0-8-8 8"/></svg>
        </button>
      </header>
      <div v-if="settings" class="settings-grid">
        <nav v-if="action === '设置'" aria-label="设置分类">
          <button v-for="category in categories" :key="category" type="button"
            :aria-pressed="tab === category" @click="tab = category">{{ category }}</button>
        </nav>
        <section class="settings-body">
          <h3 v-if="action === '设置'">{{ tab }}</h3>
          <template v-if="tab === '常规'">
            <div v-if="action === '设置'" class="setting"><span>应用版本</span><span>0.1.0</span></div>
            <div v-if="action === '设置'" class="setting"><span>界面语言</span><span>简体中文</span></div>
            <div class="setting">
              <span>显示主题</span>
              <div class="choices" aria-label="显示主题">
                <button v-for="[value, label] in ([['light','浅色'],['dark','深色'],['system','跟随系统']] as const)"
                  :key="value" type="button" :aria-pressed="preferences.theme === value" @click="emit('change', { theme: value })">{{ label }}</button>
              </div>
            </div>
            <label class="setting">高亮色
              <span class="choices">
                <input type="color" :value="preferences.accent" @input="emit('change', { accent: ($event.target as HTMLInputElement).value })" />
                <button type="button" @click="emit('change', { accent: defaults.accent })">恢复默认</button>
              </span>
            </label>
          </template>
          <template v-else-if="tab === '编辑器'">
            <div class="setting">
              <span>字体</span>
              <div class="choices" aria-label="编辑器字体">
                <button v-for="[value, label] in ([['default','默认'],['serif','衬线'],['mono','等宽']] as const)"
                  :key="value" type="button" :aria-pressed="preferences.font === value" @click="emit('change', { font: value })">{{ label }}</button>
              </div>
            </div>
            <label class="setting">正文字号
              <input type="number" min="12" max="24" :value="preferences.fontSize"
                @change="emit('change', { fontSize: Number(($event.target as HTMLInputElement).value) })" />
            </label>
            <label class="setting"><span>全局应用字体</span>
              <input type="checkbox" :checked="preferences.globalFont"
                @change="emit('change', { globalFont: ($event.target as HTMLInputElement).checked })" />
            </label>
          </template>
          <dl v-else-if="tab === '快捷键'" class="key-list">
            <dt>返回日志</dt><dd><kbd>Ctrl + J</kbd></dd>
            <dt>搜索页面</dt><dd><kbd>Ctrl + K</kbd></dd>
            <dt>打开任务</dt><dd><kbd>Ctrl + Shift + T</kbd></dd>
            <dt>切换任务状态</dt><dd><kbd>Ctrl + Enter</kbd></dd>
            <dt>关闭弹窗</dt><dd><kbd>Esc</kbd></dd>
          </dl>
          <template v-else-if="tab === '高级'">
            <div class="choices">
              <button type="button" @click="exportSettings">导出设置</button>
              <label class="file-button">导入设置<input type="file" accept=".json" @change="importSettings" /></label>
            </div>
            <p v-if="prefsError" role="alert">{{ prefsError }}</p>
            <form class="css-editor" @submit.prevent="emit('change', { customCss: css })">
              <label>自定义 CSS <textarea v-model="css" rows="7" spellcheck="false"></textarea></label>
              <button type="submit">应用自定义样式</button>
            </form>
          </template>
          <template v-if="tab === '更多功能'">
            <p v-if="action === '插件'">管理工作区的内置扩展。</p>
            <label class="setting">任务提醒弹窗
              <input type="checkbox" :checked="preferences.taskReminders"
                @change="emit('change', { taskReminders: ($event.target as HTMLInputElement).checked })" />
            </label>
            <label class="setting">记忆卡片待复习数量
              <input type="checkbox" :checked="preferences.cardBadge"
                @change="emit('change', { cardBadge: ($event.target as HTMLInputElement).checked })" />
            </label>
          </template>
        </section>
      </div>
      <div v-else class="dialog-body">
        <RecoveryPanel v-if="recovery" :graph-id="graphId" :page="action === '页面历史' ? page : undefined"
          :graph-name="graphs.find(g => g.id === graphId)?.name ?? ''"
          @busy="recovering = $event" @restored="emit('versionRestored', $event)" @switch="emit('switchGraph', $event)" />
        <template v-else-if="action === '所有图谱'">
          <ul class="trash-items" aria-label="图谱列表">
            <li v-for="graph in graphs" :key="graph.id">
              <span>{{ graph.name }}</span>
              <span v-if="graph.id === graphId" aria-current="true">当前图谱</span>
              <button v-else type="button" :aria-label="'切换到 ' + graph.name" :disabled="busy"
                @click="emit('switchGraph', graph.id)">切换</button>
            </li>
          </ul>
        </template>
        <form v-else-if="action === '创建 DB 图谱' || action === '导入已有笔记'" class="graph-form"
          @submit.prevent="emit('createGraph', graphName, graphFiles)">
          <label v-if="action === '导入已有笔记'">笔记文件
            <input type="file" multiple accept=".md,.markdown,.txt,.json" :disabled="busy" @change="chooseGraphFiles" />
          </label>
          <p v-if="action === '导入已有笔记'">选择 Markdown、纯文本或本应用导出的笔记图谱，导入到新图谱。</p>
          <label>图谱名称 <input v-model="graphName" required maxlength="60" :disabled="busy" /></label>
          <footer>
            <button type="button" :disabled="busy" @click="close">取消</button>
            <button type="submit" :disabled="busy || !graphName.trim() || (action === '导入已有笔记' && !graphFiles.length)">
              {{ action === '导入已有笔记' ? '导入并打开' : '创建并打开' }}
            </button>
          </footer>
        </form>
        <template v-else-if="action === '回收站'">
          <p v-if="!trash.length">回收站为空</p>
          <ul v-else class="trash-items">
            <li v-for="item in trash" :key="item.id"><span>{{ pageTitle(item) }}</span>
              <button type="button" :disabled="busy" @click="emit('restore', item.id)">恢复</button></li>
          </ul>
        </template>
        <template v-else-if="action === '登录'">
          <p>此工作区使用本地数据。连接账号服务后才可在线登录。</p>
          <form class="profile-form" @submit.prevent="emit('change', { profile: profile.trim() })">
            <label>本地显示名称 <input v-model="profile" maxlength="40" /></label>
            <button type="submit">保存显示名称</button>
          </form>
        </template>
        <template v-else-if="action === '导入'">
          <p>支持 Markdown、纯文本和本应用导出的图谱 JSON。同名页面会追加内容。</p>
          <label>选择笔记文件 <input type="file" accept=".md,.markdown,.txt,.json" :disabled="busy" @change="chooseFile" /></label>
          <footer><button type="button" :disabled="busy || !selectedFile"
            @click="selectedFile && emit('import', selectedFile)">导入笔记</button></footer>
        </template>
        <template v-else>
          <p v-if="page && action !== '导出图谱'">「{{ pageTitle(page) }}」</p>
          <p v-if="action === '删除本页'">页面将移入回收站，可在回收站中恢复。</p>
          <p v-if="action === '导出页面'">下载当前页面的 Markdown 文件。</p>
          <p v-if="action === '发布页面'">生成可在浏览器打开的 HTML 文件，可自行分享或托管。</p>
          <p v-if="action === '导出图谱'">导出所有可见页面及其块层级。文件包含笔记文本和引用路径。</p>
          <footer><button type="button" :disabled="busy" @click="close">取消</button>
            <button type="button" :disabled="busy" class="primary" @click="emit('confirm')">
              {{ action === '发布页面' ? '下载 HTML' : title }}
            </button>
          </footer>
        </template>
      </div>
      <p v-if="failure" class="status failure" role="alert">{{ failure }}</p>
      <p v-else-if="message" class="status" role="status">{{ message }}</p>
    </template>
  </dialog>
</template>

<style scoped>
.workspace-dialog { box-sizing:border-box; width:min(480px,calc(100% - 32px)); max-height:calc(100% - 40px); padding:0;
  border:1px solid var(--divider); border-radius:12px; color:var(--text); background:var(--content-bg); box-shadow:0 18px 50px #0012178f; }
.workspace-dialog::backdrop { background:#071c24b5; }
.recovery-dialog { width:min(760px,calc(100% - 32px)); }
.settings-dialog { width:min(880px,calc(100% - 32px)); min-height:min(450px,calc(100% - 40px)); }
.settings-dialog[open] { display:flex; flex-direction:column; }
.dialog-bar { display:flex; justify-content:space-between; align-items:center; padding:14px 20px; border-bottom:1px solid var(--divider); }
h2,h3 { margin:0; color:inherit; }
h2 { font-size:18px; } h3 { font-size:17px; margin-bottom:14px; }
svg { width:16px; height:16px; display:block; fill:none; stroke:currentColor; stroke-width:1.5; }
button,input,textarea,.file-button { font:inherit; color:inherit; border:1px solid var(--divider); border-radius:5px; background:var(--content-bg); padding:5px 8px; }
button,.file-button { cursor:pointer; } button:hover,button[aria-pressed=true],.primary,.file-button:hover { background:var(--hover); }
button:disabled { opacity:.55; cursor:default; }
:is(button,input,textarea,.file-button):focus-visible { outline:2px solid var(--accent); outline-offset:2px; }
.settings-grid { display:flex; min-width:0; flex:1; }
nav { display:grid; align-content:start; gap:4px; flex:0 0 150px; border-inline-end:1px solid var(--divider); padding:12px; background:var(--left-bg); }
nav button { text-align:left; border-color:transparent; background:transparent; }
.settings-body,.dialog-body { padding:16px 20px; min-width:0; flex:1; }
.setting,.key-list { display:grid; grid-template-columns:minmax(100px, 32%) 1fr; align-items:center; gap:8px; padding:9px 0; }
.setting :is(input[type=checkbox],input[type=color],input[type=number]) { justify-self:start; }
.setting input[type=number] { width:65px; }
.choices,footer,.profile-form { display:flex; flex-wrap:wrap; align-items:center; gap:7px; }
footer { justify-content:flex-end; margin-top:14px; }
.trash-items { padding:0; margin:0; list-style:none; }
.trash-items li { display:flex; align-items:center; justify-content:space-between; gap:8px; padding:6px 0; border-bottom:1px solid var(--divider); }
.trash-items li > span:first-child { min-width:0; overflow-wrap:anywhere; }
.graph-form { display:grid; gap:10px; }
.graph-form label { display:grid; gap:4px; }
.graph-form :is(p,footer) { margin:0; }
.key-list dd { margin:0; } .key-list kbd { font:inherit; }
.css-editor { margin-top:14px; }
.css-editor textarea { box-sizing:border-box; display:block; width:100%; margin-block:5px; resize:vertical; }
.file-button input { position:absolute; width:1px; height:1px; opacity:0; padding:0; }
.file-button:focus-within { outline:2px solid var(--accent); }
.status { margin:0; padding:0 20px 14px; }
.failure { color:var(--error-text,#ffc0ad); }
@media(max-width:580px) { .settings-grid { display:block; } nav { display:flex; flex-wrap:wrap; border-inline-end:0; border-bottom:1px solid var(--divider); } }
</style>
