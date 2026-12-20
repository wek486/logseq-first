<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { computed, onMounted, ref } from 'vue'

type Access = 'read' | 'append' | 'modify'
type Status = {
  enabled: boolean; port: number; access: Access; token: string; privateTag: string
  running: boolean; error: string | null; url: string; exePath: string; devBuild: boolean; tools: string[]
}
type Client = { id: string; name: string; configPath: string | null; connected: boolean; outdated: boolean; nextStep: string }

const props = defineProps<{ privateTag: string }>()
const status = ref<Status>()
const enabled = ref(false)
const port = ref(33417)
const access = ref<Access>('append')
const showToken = ref(false)
const message = ref('')
const failure = ref('')
const saving = ref(false)
const clients = ref<Client[]>([])
const connecting = ref('')
const clientNote = ref('')
const clientError = ref('')

const accessOptions: { id: Access; label: string; hint: string }[] = [
  { id: 'read', label: '只读', hint: '只能搜索和读取笔记、任务' },
  { id: 'append', label: '可追加（推荐）', hint: '还能写日志、往页面追加块、建待办，不能改已有内容' },
  { id: 'modify', label: '可修改', hint: '还能改已有块和任务日期（页面历史里可以恢复）' },
]

function apply(value: Status) {
  status.value = value
  enabled.value = value.enabled
  port.value = value.port
  access.value = value.access
}

async function refresh() {
  try { apply(await invoke<Status>('mcp_status')) } catch (cause) { failure.value = String(cause) }
}
async function loadClients() {
  try { clients.value = await invoke<Client[]>('mcp_clients') } catch (cause) { failure.value = String(cause) }
}
onMounted(() => { void refresh(); void loadClients() })

async function connectClient(item: Client, connect: boolean) {
  if (connecting.value) return
  connecting.value = item.id
  clientNote.value = ''
  clientError.value = ''
  try {
    clientNote.value = await invoke<string>(connect ? 'mcp_connect' : 'mcp_disconnect', { id: item.id })
    await Promise.all([refresh(), loadClients()])
  } catch (cause) { clientError.value = String(cause) } finally { connecting.value = '' }
}

/** 发给能跑命令的 AI（Claude Code、Cursor、Codex 等）的一句话，它照做就能接好。 */
const aiPrompt = computed(() => status.value
  ? `帮我把 logseq-first 笔记应用接到你这里：在终端运行 "${status.value.exePath}" --mcp-install ，把输出告诉我；如果你是 Claude Code，接好后提醒我新开一个会话。`
  : '')

async function save() {
  if (saving.value) return
  saving.value = true
  message.value = ''
  failure.value = ''
  try {
    apply(await invoke<Status>('mcp_configure', {
      enabled: enabled.value, port: Number(port.value), access: access.value, privateTag: props.privateTag,
    }))
    message.value = enabled.value ? (status.value?.running ? 'MCP 服务已开启' : '') : 'MCP 服务已关闭'
  } catch (cause) { failure.value = String(cause) } finally { saving.value = false }
}

async function regenerate() {
  failure.value = ''
  try {
    apply(await invoke<Status>('mcp_new_token'))
    message.value = '已生成新令牌，已配置的客户端要换成新令牌（stdio 方式只需重启客户端）'
  } catch (cause) { failure.value = String(cause) }
}

const snippets = computed(() => {
  const value = status.value
  if (!value) return []
  const desktop = { mcpServers: { 'logseq-first': { command: value.exePath, args: ['--mcp-stdio'] } } }
  const cursor = { mcpServers: { 'logseq-first': { url: value.url, headers: { Authorization: 'Bearer ' + value.token } } } }
  return [
    { id: 'desktop', title: 'Claude Desktop（claude_desktop_config.json）', text: JSON.stringify(desktop, null, 2) },
    { id: 'code', title: 'Claude Code（终端里运行）',
      text: `claude mcp add --transport http logseq-first ${value.url} --header "Authorization: Bearer ${value.token}"` },
    { id: 'cursor', title: 'Cursor 等支持 URL 的客户端（mcp.json）', text: JSON.stringify(cursor, null, 2) },
  ]
})

async function copy(text: string) {
  await navigator.clipboard.writeText(text)
  message.value = '已复制'
}
</script>

<template>
  <section class="mcp" aria-label="MCP 服务">
    <h3>MCP 服务（让外部 AI 客户端读写笔记）</h3>
    <label class="check"><input v-model="enabled" type="checkbox" /> 开启 MCP 服务（只监听本机 127.0.0.1）</label>
    <div class="row">
      <label class="field"><span>端口</span><input v-model.number="port" inputmode="numeric" /></label>
      <label class="field"><span>权限</span>
        <select v-model="access">
          <option v-for="item in accessOptions" :key="item.id" :value="item.id">{{ item.label }}</option>
        </select>
      </label>
    </div>
    <p class="muted small">{{ accessOptions.find(item => item.id === access)?.hint }}。私密标签沿用上面的「{{ privateTag }}」。</p>
    <div class="actions">
      <button type="button" class="primary" :disabled="saving" @click="save">保存并应用</button>
      <span v-if="status?.running" class="ok">运行中 · {{ status.url }}</span>
      <span v-else class="muted">未运行</span>
    </div>
    <p v-if="status?.error" class="error" role="alert">{{ status.error }}</p>

    <template v-if="status">
      <h4>一键连接 AI 客户端</h4>
      <p v-if="!clients.length" class="muted small">没有在这台电脑上找到 Claude Desktop、Claude Code、Cursor 或 VS Code。装好后点「重新检测」。</p>
      <ul v-else class="clients">
        <li v-for="item in clients" :key="item.id">
          <span class="name">{{ item.name }}</span>
          <span v-if="item.connected && !item.outdated" class="ok small">已连接</span>
          <span v-else-if="item.outdated" class="warn small">指向旧程序</span>
          <button v-if="!item.connected || item.outdated" type="button" class="primary" :disabled="!!connecting"
            @click="connectClient(item, true)">{{ connecting === item.id ? '连接中…' : item.outdated ? '更新' : '连接' }}</button>
          <button v-if="item.connected" type="button" :disabled="!!connecting" @click="connectClient(item, false)">断开</button>
        </li>
      </ul>
      <p v-if="clientNote" class="ok small" aria-live="polite">{{ clientNote }}</p>
      <p v-if="clientError" class="error small" role="alert">{{ clientError }}</p>
      <div class="actions"><button type="button" @click="loadClients">重新检测</button></div>
      <p class="muted small">连接会打开 MCP 服务，并在客户端的配置文件里加一项 logseq-first（原文件先备份成 .logseq-first.bak），不需要填令牌。</p>
      <details>
        <summary>或者让你的 AI 自己配置</summary>
        <p class="muted small">把下面这句话发给能运行命令的 AI（Claude Code、Cursor、Codex 等），它会替你接好本机找到的所有客户端：</p>
        <pre>{{ aiPrompt }}</pre>
        <button type="button" @click="copy(aiPrompt)">复制这句话</button>
      </details>
      <p v-if="status.devBuild" class="warn small">现在是开发版程序（target 目录里）。客户端开着时会占用它，重新编译前请先退出客户端。</p>

      <h4>手动配置</h4>
      <div class="token">
        <span class="muted">访问令牌</span>
        <code>{{ showToken ? status.token : '•'.repeat(16) + status.token.slice(-6) }}</code>
        <button type="button" @click="showToken = !showToken">{{ showToken ? '隐藏' : '显示' }}</button>
        <button type="button" @click="copy(status.token)">复制</button>
        <button type="button" @click="regenerate">重新生成</button>
      </div>
      <p class="muted small">可用工具：{{ status.tools.join('、') }}</p>
      <details v-for="item in snippets" :key="item.id">
        <summary>{{ item.title }}</summary>
        <pre>{{ item.text }}</pre>
        <button type="button" @click="copy(item.text)">复制配置</button>
      </details>
      <p class="muted small">
        客户端通过 <code>--mcp-stdio</code> 启动本程序做转发，令牌自动读取；应用没开时会被自动打开。
        外部 AI 写入的块带 🤖 图标；把技能文件 logseq-first-notes/SKILL.md 交给 Claude，它会按笔记约定来写。
      </p>
    </template>
    <p v-if="message" class="muted" aria-live="polite">{{ message }}</p>
    <p v-if="failure" class="error" role="alert">{{ failure }}</p>
  </section>
</template>

<style scoped>
.mcp { display: grid; gap: 7px; padding-top: 8px; border-top: 1px solid var(--divider); }
h3 { margin: 0; font-size: 13px; }
h4 { margin: 6px 0 0; font-size: 12.5px; }
.clients { display: grid; gap: 4px; margin: 0; padding: 0; list-style: none; }
.clients li { display: flex; gap: 6px; align-items: center; }
.clients .name { flex: 1; min-width: 0; }
.warn { color: #e0a84f; }
.check { display: flex; gap: 6px; align-items: center; }
.row { display: grid; grid-template-columns: 1fr 1.4fr; gap: 6px; }
.field { display: grid; gap: 3px; min-width: 0; }
.field > span { font-size: 12px; color: color-mix(in srgb, var(--text) 75%, transparent); }
input:not([type]), input[inputmode], select { box-sizing: border-box; width: 100%; padding: 5px 7px; border: 1px solid var(--divider);
  border-radius: 5px; background: var(--content-bg); color: inherit; font: inherit; }
button { padding: 3px 8px; border: 1px solid var(--divider); border-radius: 5px; background: transparent; color: inherit;
  font: inherit; cursor: pointer; }
button:hover { background: var(--hover); }
button:disabled { opacity: .6; cursor: default; }
button.primary { border-color: var(--accent); }
.actions, .token { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
code { font-family: ui-monospace, Consolas, monospace; font-size: 12px; word-break: break-all; }
pre { margin: 4px 0; padding: 6px; overflow: auto; border-radius: 5px; background: var(--content-bg);
  font: 11.5px/1.45 ui-monospace, Consolas, monospace; white-space: pre-wrap; word-break: break-all; }
summary { cursor: pointer; }
p { margin: 0; }
.muted { color: color-mix(in srgb, var(--text) 70%, transparent); }
.small { font-size: 12px; }
.ok { color: #60c893; }
.error { color: #ed5b65; }
</style>
