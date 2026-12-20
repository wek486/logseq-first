<script setup lang="ts">
import { Channel, invoke } from '@tauri-apps/api/core'
import { computed, onUnmounted, reactive, ref, watch } from 'vue'
import { localDay } from '../journal-date'
import McpSettings from './mcp-settings.vue'
import {
  type AiMode, type AiProvider, claudeModels, estimateCost, formatCost, loadSettings, modelHints,
  modes, newProviderId, presets, providerReady, resultTitle, saveSettings,
} from './ai-settings'

export type AiScope = { pageId: number; pageTitle: string; blockIds: number[]; anchorId?: number }
type Preview = { title: string; blocks: number; chars: number; private: boolean; tooLong: boolean }
type AiEvent = { type: 'delta'; text: string } | { type: 'reset' } | { type: 'thinking' }
type Outcome = { text: string; inputTokens: number; outputTokens: number; truncated: boolean; model: string }

const props = defineProps<{
  scope?: AiScope
  currentPage?: { id: number; title: string }
  /** 每次加一就切到设置页。 */
  settingsRequest: number
}>()
const emit = defineEmits<{ inserted: [pageId: number, rootId: number, newPage: boolean] }>()

const settings = reactive(loadSettings())
watch(settings, value => saveSettings(value), { deep: true })

const view = ref<'run' | 'settings'>('run')
watch(() => props.settingsRequest, () => { view.value = 'settings' })

// ---- 梳理 ----
const wholePage = ref(false)
watch(() => props.scope, () => { wholePage.value = false; resetResult() })
const scope = computed<AiScope | undefined>(() => {
  if (props.scope) return wholePage.value ? { pageId: props.scope.pageId, pageTitle: props.scope.pageTitle, blockIds: [] } : props.scope
  return props.currentPage ? { pageId: props.currentPage.id, pageTitle: props.currentPage.title, blockIds: [] } : undefined
})
const mode = ref<AiMode>('outline')
const instruction = ref('')
const preview = ref<Preview>()
const previewError = ref('')
const keys = ref<Record<string, boolean>>({})
const provider = computed(() => settings.providers.find(item => item.id === settings.activeId))
const result = ref('')
const phase = ref<'idle' | 'thinking' | 'writing' | 'done' | 'stopped'>('idle')
const error = ref('')
const outcome = ref<Outcome>()
const resultMode = ref<AiMode>('outline')
const message = ref('')
const busy = ref(false)
let runId = ''

const running = computed(() => phase.value === 'thinking' || phase.value === 'writing')
const estimate = computed(() => {
  if (!preview.value) return
  // 只有字数时按每字约 1.1 个 token 粗估，再加提示词开销。
  const input = 600 + Math.ceil(preview.value.chars * 1.1)
  const output = Math.min(Math.ceil(input * .5) + 300, provider.value?.maxTokens ?? 8000)
  return { input, cost: formatCost(estimateCost(provider.value, input, output)) }
})
const blocker = computed(() => {
  const current = provider.value
  if (!scope.value) return '先打开一个页面，或选中要梳理的块'
  if (!providerReady(current)) return '请先在设置里填写模型'
  if (!keys.value[current.id] && !/^http:\/\/(localhost|127\.0\.0\.1)/.test(current.baseUrl)) return '请先在设置里保存 ' + current.name + ' 的 API Key'
  if (preview.value?.private) return '内容带有 #' + settings.privateTag + ' 标签，不会发送'
  if (preview.value?.tooLong) return `内容有 ${preview.value.chars} 字，超过上限 ${settings.maxChars} 字`
  if (preview.value && !preview.value.blocks) return '没有可以梳理的内容'
  if (mode.value === 'ask' && !instruction.value.trim()) return '写下要问的问题'
  return ''
})

async function refreshKeys() {
  try { keys.value = await invoke<Record<string, boolean>>('ai_key_status', { providers: settings.providers }) }
  catch (cause) { error.value = String(cause) }
}
void refreshKeys()

async function refreshPreview() {
  const current = scope.value
  previewError.value = ''
  if (!current) { preview.value = undefined; return }
  try {
    preview.value = await invoke<Preview>('ai_preview', {
      pageId: current.pageId, blockIds: current.blockIds, privateTag: settings.privateTag, maxChars: settings.maxChars,
    })
  } catch (cause) {
    preview.value = undefined
    previewError.value = String(cause)
  }
}
watch([scope, () => settings.privateTag, () => settings.maxChars, view], () => {
  if (view.value === 'run' && !running.value) void refreshPreview()
}, { immediate: true })

function resetResult() {
  if (running.value) return
  result.value = ''
  outcome.value = undefined
  error.value = ''
  message.value = ''
  phase.value = 'idle'
}

async function start() {
  const current = scope.value
  const chosen = provider.value
  if (!current || !providerReady(chosen) || running.value) return
  await refreshPreview()
  if (blocker.value) return
  resetResult()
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
      runId, provider: chosen, pageId: current.pageId, blockIds: current.blockIds, mode: mode.value,
      instruction: instruction.value, privateTag: settings.privateTag, maxChars: settings.maxChars, onEvent: channel,
    })
    result.value = outcome.value.text
    phase.value = 'done'
  } catch (cause) {
    const text = String(cause)
    phase.value = text === '已停止' ? 'stopped' : 'idle'
    if (text !== '已停止') error.value = text
  } finally {
    runId = ''
  }
}

function stop() {
  if (runId) void invoke('ai_cancel', { runId })
}
onUnmounted(stop)

const usage = computed(() => {
  const value = outcome.value
  if (!value) return ''
  const chosen = settings.providers.find(item => item.id === settings.activeId)
  const cost = formatCost(estimateCost(chosen, value.inputTokens, value.outputTokens))
  return `${value.model} · 输入 ${value.inputTokens} / 输出 ${value.outputTokens} tokens${cost ? ' · ' + cost : ''}`
})

async function insert(newPage: boolean) {
  const current = scope.value
  if (!current || !result.value.trim() || busy.value) return
  busy.value = true
  error.value = ''
  message.value = ''
  try {
    const day = localDay()
    let pageId = current.pageId
    let afterId = current.blockIds.length ? current.anchorId ?? null : null
    let root = resultTitle(resultMode.value, day)
    if (newPage) {
      const page = await invoke<{ id: number }>('open_page', { title: current.pageTitle + ' · AI 梳理' })
      pageId = page.id
      afterId = null
      root = resultTitle(resultMode.value, day, current.pageTitle)
    }
    const inserted = await invoke<{ firstId: number; blocks: number }>('ai_insert_result', {
      pageId, afterId, root, text: result.value, day,
    })
    message.value = `已写入 ${inserted.blocks} 个块`
    emit('inserted', pageId, inserted.firstId, newPage)
  } catch (cause) {
    error.value = String(cause)
  } finally {
    busy.value = false
  }
}

async function copyResult() {
  await navigator.clipboard.writeText(result.value)
  message.value = '已复制'
}

// ---- 设置 ----
const editingId = ref(settings.activeId)
const editing = computed(() => settings.providers.find(item => item.id === editingId.value))
const keyInput = ref('')
const settingsMessage = ref('')
const settingsError = ref('')
const testing = ref(false)
watch(editingId, () => { keyInput.value = ''; settingsMessage.value = ''; settingsError.value = '' })

function chooseClaudeModel(target: AiProvider) {
  const known = claudeModels.find(item => item.id === target.model.trim())
  if (known) { target.inputPrice = known.input; target.outputPrice = known.output }
}

function numberField(target: AiProvider, key: 'maxTokens' | 'inputPrice' | 'outputPrice', value: string) {
  const parsed = Number(value)
  target[key] = value.trim() === '' || !Number.isFinite(parsed) || parsed < 0 ? undefined : parsed
}

async function saveKey(clear = false) {
  const target = editing.value
  if (!target) return
  settingsError.value = ''
  try {
    await invoke('ai_set_key', { providerId: target.id, key: clear ? '' : keyInput.value })
    keyInput.value = ''
    settingsMessage.value = clear ? 'Key 已清除' : 'Key 已保存到系统凭据管理器'
    await refreshKeys()
  } catch (cause) { settingsError.value = String(cause) }
}

async function testProvider() {
  const target = editing.value
  if (!target || testing.value) return
  testing.value = true
  settingsError.value = ''
  settingsMessage.value = '正在测试…'
  try {
    const reply = await invoke<{ model: string; reply: string }>('ai_test_provider', { provider: target })
    settingsMessage.value = `连接成功：${reply.model} 回复「${reply.reply.trim() || '（空）'}」`
  } catch (cause) {
    settingsMessage.value = ''
    settingsError.value = String(cause)
  } finally { testing.value = false }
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
</script>

<template>
  <section class="ai-panel" aria-label="AI 梳理">
    <header>
      <strong>{{ view === 'run' ? 'AI 梳理' : 'AI 设置' }}</strong>
      <button type="button" @click="view = view === 'run' ? 'settings' : 'run'">{{ view === 'run' ? '设置' : '返回' }}</button>
    </header>

    <template v-if="view === 'run'">
      <div class="scope">
        <template v-if="scope">
          <span>{{ scope.blockIds.length ? `「${scope.pageTitle}」中选中的块` : `整页「${scope.pageTitle}」` }}</span>
          <button v-if="props.scope?.blockIds.length && !running" type="button" class="link"
            @click="wholePage = !wholePage">{{ wholePage ? '只梳理选中块' : '改为整页' }}</button>
          <span v-if="preview" class="muted">{{ preview.blocks }} 块 · {{ preview.chars }} 字<template v-if="estimate">
            · 约 {{ estimate.input }} tokens<template v-if="estimate.cost"> · 预计{{ estimate.cost }}</template></template></span>
        </template>
        <span v-else class="muted">先打开一个页面，或选中块后右键选「AI 梳理」</span>
        <span v-if="previewError" class="error">{{ previewError }}</span>
      </div>

      <div class="modes" role="radiogroup" aria-label="梳理模式">
        <button v-for="item in modes" :key="item.id" type="button" role="radio" :aria-checked="mode === item.id"
          :class="{ chosen: mode === item.id }" :disabled="running" @click="mode = item.id">{{ item.label }}</button>
      </div>

      <label class="field">
        <span>模型</span>
        <select v-model="settings.activeId" :disabled="running">
          <option v-for="item in settings.providers" :key="item.id" :value="item.id">
            {{ item.name }}{{ item.model ? ' · ' + item.model : '（未填写模型）' }}{{ keys[item.id] ? '' : '（无 Key）' }}
          </option>
        </select>
      </label>
      <label class="field">
        <span>{{ mode === 'ask' ? '要问的问题（只根据这些笔记回答）' : '额外要求（可不填）' }}</span>
        <textarea v-model="instruction" rows="2" :disabled="running"
          :placeholder="mode === 'ask' ? '例如：借用和所有权有什么区别？' : '例如：只保留和所有权有关的内容'"></textarea>
      </label>

      <div class="actions">
        <button v-if="!running" type="button" class="primary" :disabled="Boolean(blocker)" :title="blocker" @click="start">
          {{ result ? '重新生成' : '开始梳理' }}
        </button>
        <button v-else type="button" @click="stop">停止</button>
        <span v-if="phase === 'thinking'" class="muted" aria-live="polite">思考中…</span>
        <span v-else-if="phase === 'writing'" class="muted" aria-live="polite">生成中…</span>
        <span v-else-if="phase === 'stopped'" class="muted">已停止</span>
      </div>
      <p v-if="blocker && !running" class="muted hint">{{ blocker }}</p>
      <p v-if="error" class="error" role="alert">{{ error }}</p>

      <template v-if="result || running">
        <textarea v-model="result" class="result" :readonly="running" aria-label="梳理结果" spellcheck="false"></textarea>
        <p v-if="outcome?.truncated" class="error">输出达到长度上限被截断了，可以在设置里调高「最大输出」后重新生成。</p>
        <p v-if="usage" class="muted small">{{ usage }}</p>
        <div v-if="!running && result.trim()" class="actions">
          <button type="button" class="primary" :disabled="busy" @click="insert(false)">
            {{ scope?.blockIds.length ? '插入到选中块下方' : '插入到本页末尾' }}
          </button>
          <button type="button" :disabled="busy" @click="insert(true)">存为新页面</button>
          <button type="button" :disabled="busy" @click="copyResult">复制</button>
        </div>
        <p v-if="message" class="muted" aria-live="polite">{{ message }}</p>
      </template>
      <p class="muted small">原文不会被改动，结果写成新块。可以先在上面直接修改结果再插入。</p>
    </template>

    <template v-else>
      <div class="providers" role="listbox" aria-label="模型提供方">
        <button v-for="item in settings.providers" :key="item.id" type="button" role="option"
          :aria-selected="editingId === item.id" :class="{ chosen: editingId === item.id }" @click="editingId = item.id">
          {{ item.name }}
          <span class="badge" :class="{ ok: keys[item.id] }">{{ keys[item.id] ? '已存 Key' : '无 Key' }}</span>
          <span v-if="settings.activeId === item.id" class="badge">默认</span>
        </button>
        <button type="button" class="link" @click="addProvider">+ 添加其他模型（OpenAI 兼容）</button>
      </div>

      <form v-if="editing" class="editor" @submit.prevent="saveKey()">
        <label class="field"><span>名称</span><input v-model.trim="editing.name" /></label>
        <label class="field">
          <span>接口</span>
          <select v-model="editing.kind" :disabled="presets.some(item => item.id === editing!.id)">
            <option value="anthropic">Claude（官方 SDK）</option>
            <option value="openai">OpenAI 兼容（Chat Completions）</option>
          </select>
        </label>
        <label class="field"><span>Base URL</span><input v-model.trim="editing.baseUrl" spellcheck="false" /></label>
        <label class="field">
          <span>模型</span>
          <input v-model.trim="editing.model" :list="editing.kind === 'anthropic' ? 'ai-claude-models' : undefined"
            :placeholder="modelHints[editing.id] ?? '模型名称'" spellcheck="false"
            @change="editing.kind === 'anthropic' && chooseClaudeModel(editing)" />
          <datalist id="ai-claude-models">
            <option v-for="item in claudeModels" :key="item.id" :value="item.id">{{ item.label }}</option>
          </datalist>
        </label>
        <label v-if="editing.kind === 'anthropic'" class="field">
          <span>思考强度</span>
          <select v-model="editing.effort">
            <option :value="undefined">模型默认</option>
            <option value="low">低（快、省）</option>
            <option value="medium">中</option>
            <option value="high">高</option>
          </select>
        </label>
        <div class="row">
          <label class="field"><span>最大输出 tokens</span>
            <input :value="editing.maxTokens ?? ''" inputmode="numeric" placeholder="默认"
              @change="numberField(editing!, 'maxTokens', ($event.target as HTMLInputElement).value)" /></label>
        </div>
        <div class="row">
          <label class="field"><span>输入 $/百万</span>
            <input :value="editing.inputPrice ?? ''" inputmode="decimal" placeholder="可不填"
              @change="numberField(editing!, 'inputPrice', ($event.target as HTMLInputElement).value)" /></label>
          <label class="field"><span>输出 $/百万</span>
            <input :value="editing.outputPrice ?? ''" inputmode="decimal" placeholder="可不填"
              @change="numberField(editing!, 'outputPrice', ($event.target as HTMLInputElement).value)" /></label>
        </div>
        <label class="field">
          <span>API Key</span>
          <input v-model="keyInput" type="password" autocomplete="off" spellcheck="false"
            :placeholder="keys[editing.id] ? '已保存，输入新 Key 可替换' : '粘贴 API Key'" />
        </label>
        <div class="actions">
          <button type="submit" class="primary" :disabled="!keyInput.trim()">保存 Key</button>
          <button v-if="keys[editing.id]" type="button" @click="saveKey(true)">清除 Key</button>
          <button type="button" :disabled="testing || !providerReady(editing)" @click="testProvider">测试连接</button>
          <button v-if="settings.activeId !== editing.id" type="button" @click="settings.activeId = editing.id">设为默认</button>
          <button v-if="!presets.some(item => item.id === editing!.id)" type="button" @click="removeProvider">删除</button>
        </div>
        <p v-if="settingsMessage" class="muted" aria-live="polite">{{ settingsMessage }}</p>
        <p v-if="settingsError" class="error" role="alert">{{ settingsError }}</p>
      </form>

      <div class="global">
        <label class="field"><span>私密标签（带这个标签的内容不发送）</span>
          <input :value="settings.privateTag" @change="settings.privateTag = ($event.target as HTMLInputElement).value.trim().replace(/^#/, '')" /></label>
        <label class="field"><span>单次最多发送字数</span>
          <input :value="settings.maxChars" inputmode="numeric"
            @change="settings.maxChars = Math.min(400000, Math.max(1000, Number(($event.target as HTMLInputElement).value) || 60000))" /></label>
      </div>
      <McpSettings :private-tag="settings.privateTag" />
      <p class="muted small">Key 存在系统凭据管理器里，界面读不回来。只有点「开始梳理」时，才会把所选范围的内容发给所选服务；本机图片和视频的路径会换成占位符。</p>
    </template>
  </section>
</template>

<style scoped>
.ai-panel { margin: 8px; display: grid; gap: 8px; font-size: 13px; overflow-wrap: anywhere; }
header { display: flex; align-items: center; justify-content: space-between; }
header strong { font-size: 14px; }
button { padding: 4px 8px; border: 1px solid var(--divider); border-radius: 5px; background: transparent; color: inherit;
  font: inherit; cursor: pointer; }
button:hover, button.chosen { background: var(--hover); }
button:disabled { opacity: .6; cursor: default; }
button.primary { border-color: var(--accent); }
button.link { border: 0; padding: 0 2px; color: var(--accent); }
.scope { display: flex; flex-wrap: wrap; gap: 4px 8px; align-items: baseline; }
.modes { display: flex; gap: 6px; flex-wrap: wrap; }
.field { display: grid; gap: 3px; min-width: 0; }
.field > span { color: color-mix(in srgb, var(--text) 75%, transparent); font-size: 12px; }
input, select, textarea { box-sizing: border-box; width: 100%; padding: 5px 7px; border: 1px solid var(--divider);
  border-radius: 5px; background: var(--content-bg); color: inherit; font: inherit; }
textarea { resize: vertical; }
.result { min-height: 220px; font-family: ui-monospace, Consolas, monospace; font-size: 12.5px; line-height: 1.55; }
.actions { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.row { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; }
.providers { display: grid; gap: 4px; }
.providers > button:not(.link) { display: flex; gap: 6px; align-items: center; text-align: left; }
.badge { margin-left: auto; padding: 0 5px; border-radius: 4px; font-size: 11px; background: var(--content-bg); }
.badge + .badge { margin-left: 0; }
.badge.ok { color: #60c893; }
.editor, .global { display: grid; gap: 7px; padding-top: 8px; border-top: 1px solid var(--divider); }
.muted { color: color-mix(in srgb, var(--text) 70%, transparent); }
.small { font-size: 12px; }
.hint, p { margin: 0; }
.error { color: #ed5b65; }
</style>
