<script setup lang="ts">
import { Channel, invoke } from '@tauri-apps/api/core'
import { computed, onUnmounted, reactive, ref, watch } from 'vue'
import { localDay } from '../command/journal-date'
import {
  type AiMode, type AiProvider, claudeModels, estimateCost, formatCost, loadSettings, modelHints,
  modes, newProviderId, presets, providerReady, resultTitle, saveSettings,
} from '../command/ai/ai-settings'

// 手机 AI 助手：把当前页面发给用户自己配置的模型，整理、总结、出闪卡或回答问题，确认后写回本页。
// 模型调用和 Key 都在 Rust 里，页面拿不到 Key。
type Preview = { title: string; blocks: number; chars: number; private: boolean; tooLong: boolean }
type AiEvent = { type: 'delta'; text: string } | { type: 'reset' } | { type: 'thinking' }
type Outcome = { text: string; inputTokens: number; outputTokens: number; truncated: boolean; model: string }

const props = defineProps<{ pageId: number; title: string }>()
const emit = defineEmits<{ close: []; inserted: [blockId: number] }>()

const settings = reactive(loadSettings())
watch(settings, value => saveSettings(value), { deep: true })
const view = ref<'run' | 'settings'>('run')
const mode = ref<AiMode>('summary')
const question = ref('')
const preview = ref<Preview>()
const keys = ref<Record<string, boolean>>({})
const provider = computed(() => settings.providers.find(item => item.id === settings.activeId))
const result = ref('')
const phase = ref<'idle' | 'thinking' | 'writing' | 'done' | 'stopped'>('idle')
const error = ref('')
const message = ref('')
const outcome = ref<Outcome>()
const resultMode = ref<AiMode>('summary')
const busy = ref(false)
let runId = ''

/** 本机地址的服务可以不填 Key（手机上的本机指手机自己）。 */
const local = (item: AiProvider) => /^http:\/\/(localhost|127\.0\.0\.1)([:/]|$)/.test(item.baseUrl.trim())
const running = computed(() => phase.value === 'thinking' || phase.value === 'writing')
const host = computed(() => { try { return new URL(provider.value?.baseUrl ?? '').host } catch { return '' } })
const estimate = computed(() => {
  if (!preview.value) return ''
  const input = 600 + Math.ceil(preview.value.chars * 1.1)
  const output = Math.min(Math.ceil(input * .5) + 300, provider.value?.maxTokens ?? 8000)
  return formatCost(estimateCost(provider.value, input, output))
})
const blocker = computed(() => {
  const current = provider.value
  if (!providerReady(current)) return '先在设置里选择模型'
  if (!keys.value[current.id] && !local(current)) return '先在设置里保存 ' + current.name + ' 的 API Key'
  if (preview.value?.private) return '这一页带有 #' + settings.privateTag + ' 标签，不会发送'
  if (preview.value?.tooLong) return `这一页有 ${preview.value.chars} 字，超过上限 ${settings.maxChars} 字`
  if (preview.value && !preview.value.blocks) return '这一页还没有内容'
  if (mode.value === 'ask' && !question.value.trim()) return '写下要问的问题'
  return ''
})
const usage = computed(() => {
  const value = outcome.value
  if (!value) return ''
  const cost = formatCost(estimateCost(provider.value, value.inputTokens, value.outputTokens))
  return `${value.model} · 输入 ${value.inputTokens} / 输出 ${value.outputTokens} tokens${cost ? ' · ' + cost : ''}`
})

async function refreshKeys() {
  try { keys.value = await invoke<Record<string, boolean>>('ai_key_status', { providers: settings.providers }) }
  catch (cause) { error.value = String(cause) }
}
async function refreshPreview() {
  try {
    preview.value = await invoke<Preview>('ai_preview', {
      pageId: props.pageId, blockIds: [], privateTag: settings.privateTag, maxChars: settings.maxChars,
    })
  } catch (cause) { preview.value = undefined; error.value = String(cause) }
}
void refreshKeys()
watch([() => props.pageId, () => settings.privateTag, () => settings.maxChars], () => { void refreshPreview() }, { immediate: true })

async function start() {
  const chosen = provider.value
  if (!providerReady(chosen) || running.value) return
  await refreshPreview()
  if (blocker.value) return
  result.value = error.value = message.value = ''
  outcome.value = undefined
  resultMode.value = mode.value
  phase.value = 'thinking'
  runId = crypto.randomUUID()
  const channel = new Channel<AiEvent>()
  channel.onmessage = (event) => {
    if (event.type === 'delta') { result.value += event.text; phase.value = 'writing' }
    else if (event.type === 'reset') result.value = ''
  }
  try {
    outcome.value = await invoke<Outcome>('ai_organize', {
      runId, provider: chosen, pageId: props.pageId, blockIds: [], mode: mode.value,
      instruction: mode.value === 'ask' ? question.value : question.value.trim(),
      privateTag: settings.privateTag, maxChars: settings.maxChars, onEvent: channel,
    })
    result.value = outcome.value.text
    phase.value = 'done'
  } catch (cause) {
    const text = String(cause)
    phase.value = text === '已停止' ? 'stopped' : 'idle'
    if (text !== '已停止') error.value = text
  } finally { runId = '' }
}
function stop() {
  if (runId) void invoke('ai_cancel', { runId })
}
onUnmounted(stop)

async function insert() {
  if (!result.value.trim() || busy.value) return
  busy.value = true
  error.value = ''
  try {
    const day = localDay()
    const root = resultMode.value === 'ask' ? `AI 回答：${question.value.trim().slice(0, 80)} · ${day}` : resultTitle(resultMode.value, day)
    const inserted = await invoke<{ firstId: number; blocks: number }>('ai_insert_result', {
      pageId: props.pageId, afterId: null, root, text: result.value, day,
    })
    emit('inserted', inserted.firstId)
  } catch (cause) { error.value = String(cause) }
  finally { busy.value = false }
}
async function copy() {
  try { await navigator.clipboard.writeText(result.value); message.value = '已复制' }
  catch { message.value = '无法复制，可长按结果手动选择' }
}

// ---- 设置 ----
const editingId = ref(settings.activeId)
const editing = computed(() => settings.providers.find(item => item.id === editingId.value))
const keyInput = ref('')
const note = ref('')
const failure = ref('')
const testing = ref(false)
watch(editingId, () => { keyInput.value = note.value = failure.value = '' })
function chooseClaudeModel(target: AiProvider) {
  const known = claudeModels.find(item => item.id === target.model.trim())
  if (known) { target.inputPrice = known.input; target.outputPrice = known.output }
}
async function saveKey(clear = false) {
  const target = editing.value
  if (!target || (!clear && !keyInput.value.trim())) return
  failure.value = ''
  try {
    await invoke('ai_set_key', { providerId: target.id, key: clear ? '' : keyInput.value })
    keyInput.value = ''
    note.value = clear ? 'Key 已清除' : 'Key 已保存在本机'
    await refreshKeys()
  } catch (cause) { failure.value = String(cause) }
}
async function test() {
  const target = editing.value
  if (!target || testing.value) return
  testing.value = true
  failure.value = ''
  note.value = '正在测试…'
  try {
    const reply = await invoke<{ model: string; reply: string }>('ai_test_provider', { provider: target })
    note.value = `连接成功：${reply.model} 回复「${reply.reply.trim() || '（空）'}」`
  } catch (cause) { note.value = ''; failure.value = String(cause) }
  finally { testing.value = false }
}
function addProvider() {
  const id = newProviderId(settings.providers.map(item => item.id))
  settings.providers.push({ id, name: '其他模型', kind: 'openai', baseUrl: 'https://', model: '' })
  editingId.value = id
}
async function removeProvider() {
  const target = editing.value
  if (!target || presets.some(item => item.id === target.id)) return
  try { await invoke('ai_set_key', { providerId: target.id, key: '' }) } catch { /* 没有 Key 也可以删 */ }
  settings.providers.splice(settings.providers.indexOf(target), 1)
  if (settings.activeId === target.id) settings.activeId = 'claude'
  editingId.value = settings.activeId
  await refreshKeys()
}
function useProvider() {
  if (editing.value) settings.activeId = editing.value.id
  view.value = 'run'
}
/** 系统返回键：设置 → 助手 → 关闭。 */
function back() {
  if (view.value === 'settings') view.value = 'run'
  else if (running.value) stop()
  else emit('close')
}
defineExpose({ back })
</script>

<template>
  <section class="ai" role="dialog" aria-modal="true" :aria-label="view === 'run' ? 'AI 助手' : 'AI 设置'">
    <header>
      <button class="up" @click="back">‹ {{ view === 'run' ? '返回笔记' : 'AI 助手' }}</button>
      <button v-if="view === 'run'" class="link" :disabled="running" @click="view = 'settings'; editingId = settings.activeId">设置</button>
    </header>

    <template v-if="view === 'run'">
      <h2>AI 助手</h2>
      <p class="meta">整页「{{ title }}」<template v-if="preview"> · {{ preview.blocks }} 块 · {{ preview.chars }} 字<template v-if="estimate"> · 预计{{ estimate }}</template></template></p>
      <div class="modes" role="radiogroup" aria-label="做什么">
        <button v-for="item in modes" :key="item.id" role="radio" :aria-checked="mode === item.id" :disabled="running"
          @click="mode = item.id">{{ item.label }}</button>
      </div>
      <label class="field">
        <span>{{ mode === 'ask' ? '要问的问题（只根据这一页回答）' : '额外要求（可不填）' }}</span>
        <textarea v-model="question" rows="2" :disabled="running"
          :placeholder="mode === 'ask' ? '例如：这周还有哪些事没做完？' : '例如：只保留和考试有关的内容'" />
      </label>
      <label class="field">
        <span>模型</span>
        <select v-model="settings.activeId" :disabled="running">
          <option v-for="item in settings.providers" :key="item.id" :value="item.id">
            {{ item.name }}{{ item.model ? ' · ' + item.model : '（未选模型）' }}{{ keys[item.id] || local(item) ? '' : '（无 Key）' }}
          </option>
        </select>
      </label>
      <p v-if="host && !blocker" class="meta">这一页的文字会发送到 {{ host }}，图片和视频只发占位符。</p>
      <p v-if="blocker && !running" class="hint">{{ blocker }}<button v-if="/设置/.test(blocker)" class="link" @click="view = 'settings'; editingId = settings.activeId">去设置</button></p>
      <div class="actions">
        <button v-if="!running" class="primary" :disabled="Boolean(blocker)" @click="start">{{ result ? '重新生成' : mode === 'ask' ? '提问' : '开始' }}</button>
        <button v-else class="secondary" @click="stop">停止</button>
        <span v-if="phase === 'thinking'" class="meta" aria-live="polite">思考中…</span>
        <span v-else-if="phase === 'writing'" class="meta" aria-live="polite">生成中…</span>
        <span v-else-if="phase === 'stopped'" class="meta">已停止</span>
      </div>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <template v-if="result || running">
        <textarea v-model="result" class="result" :readonly="running" aria-label="AI 结果" spellcheck="false" />
        <p v-if="outcome?.truncated" class="error">输出达到长度上限被截断了，可在设置里调高「最大输出」后重新生成。</p>
        <p v-if="usage" class="meta small">{{ usage }}</p>
        <div v-if="!running && result.trim()" class="actions">
          <button class="primary" :disabled="busy" @click="insert">插入到本页末尾</button>
          <button class="secondary" @click="copy">复制</button>
          <span v-if="message" class="meta">{{ message }}</span>
        </div>
        <p v-if="!running && result.trim()" class="meta small">插入前可以直接修改上面的文字。</p>
      </template>
    </template>

    <template v-else>
      <h2>AI 设置</h2>
      <p class="meta">Key 只保存在这台手机上，不会同步到电脑；电脑上另外保存。</p>
      <label class="field">
        <span>提供方</span>
        <select v-model="editingId">
          <option v-for="item in settings.providers" :key="item.id" :value="item.id">{{ item.name }}{{ keys[item.id] ? ' · 已保存 Key' : '' }}</option>
        </select>
      </label>
      <template v-if="editing">
        <label class="field"><span>名称</span><input v-model="editing.name" /></label>
        <label class="field"><span>接口类型</span>
          <select v-model="editing.kind">
            <option value="anthropic">Claude（Anthropic）</option>
            <option value="openai">OpenAI 兼容</option>
          </select>
        </label>
        <label class="field"><span>Base URL</span><input v-model="editing.baseUrl" inputmode="url" autocapitalize="off" spellcheck="false" /></label>
        <label class="field"><span>模型</span>
          <input v-model="editing.model" :list="editing.kind === 'anthropic' ? 'claude-models' : undefined" autocapitalize="off" spellcheck="false"
            :placeholder="modelHints[editing.id] ?? '填写模型名'" @change="chooseClaudeModel(editing)" />
          <datalist id="claude-models"><option v-for="m in claudeModels" :key="m.id" :value="m.id">{{ m.label }}</option></datalist>
        </label>
        <label class="field"><span>API Key{{ keys[editing.id] ? '（已保存，填写新的会替换）' : '' }}</span>
          <input v-model="keyInput" type="password" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="粘贴 Key" />
        </label>
        <div class="actions">
          <button class="primary" :disabled="!keyInput.trim()" @click="saveKey()">保存 Key</button>
          <button v-if="keys[editing.id]" class="secondary" @click="saveKey(true)">清除 Key</button>
          <button class="secondary" :disabled="testing || !providerReady(editing)" @click="test">测试连接</button>
        </div>
        <p v-if="note" class="meta" aria-live="polite">{{ note }}</p>
        <p v-if="failure" class="error" role="alert">{{ failure }}</p>
        <div class="actions">
          <button class="primary" :disabled="!providerReady(editing)" @click="useProvider">使用这个模型</button>
          <button class="secondary" @click="addProvider">添加提供方</button>
          <button v-if="!presets.some(p => p.id === editing!.id)" class="danger" @click="removeProvider">删除</button>
        </div>
      </template>
      <label class="field"><span>私密标签（带这个标签的页面不发送）</span>
        <input v-model.lazy="settings.privateTag" autocapitalize="off" @change="settings.privateTag = settings.privateTag.trim().replace(/^#/, '') || '私密'" />
      </label>
    </template>
  </section>
</template>

<style scoped>
.ai { position: fixed; inset: 0; z-index: 20; overflow-y: auto; overscroll-behavior: contain; padding: 12px 16px 28px;
  background: #fafbf9; overflow-wrap: anywhere; }
header { display: flex; justify-content: space-between; align-items: center; }
h2 { font-size: 24px; margin: 6px 0 4px; }
button { border: 0; background: transparent; color: inherit; font: inherit; min-height: 44px; }
button:active { opacity: .65; }
button:disabled { opacity: .45; }
.up, .link { color: var(--accent); padding: 0; }
.link { margin-left: 8px; font-weight: 650; }
.meta { color: var(--muted); font-size: 13px; margin: 6px 0; }
.small { font-size: 12px; }
.modes { display: flex; flex-wrap: wrap; gap: 6px; margin: 12px 0 4px; }
.modes button { padding: 0 14px; border-radius: 22px; background: #eaf0ed; color: var(--muted); }
.modes [aria-checked=true] { background: var(--accent); color: white; font-weight: 650; }
.field { display: grid; gap: 4px; margin-top: 12px; color: var(--muted); font-size: 13px; }
.field :is(input, select, textarea) { width: 100%; min-height: 44px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 10px;
  background: white; color: inherit; font: inherit; font-size: 16px; }
.actions { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin-top: 12px; }
.primary { background: var(--accent); color: white; font-weight: 650; border-radius: 10px; padding: 0 16px; }
.secondary { background: #eaf0ed; color: var(--accent); border-radius: 10px; padding: 0 14px; }
.danger { color: #b3261e; padding: 0 10px; }
.hint { margin: 10px 0 0; padding: 10px 12px; border-radius: 12px; background: #fff4dc; color: #6b4e00; font-size: 14px; }
.hint .link { min-height: 28px; }
.error { color: #b3261e; margin: 10px 0 0; }
.result { display: block; width: 100%; min-height: 240px; margin-top: 12px; padding: 10px 12px; border: 1px solid var(--line); border-radius: 12px;
  background: white; color: inherit; font: inherit; font-size: 15px; line-height: 1.6; resize: vertical; }
</style>
