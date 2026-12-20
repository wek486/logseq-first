<script setup lang="ts">
import { computed, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

type Pair = { code: string; address: string; expires: number }
type Result = { received: number; sent: number; conflicts: number }
const props = defineProps<{ mobile?: boolean; graphId: number }>()
const emit = defineEmits<{ busy: [value: boolean] }>()
const pair = ref<Pair>()
const qr = ref('')
const code = ref('')
const message = ref('')
const error = ref('')
const pending = ref(false)
const remaining = ref(0)
const countdown = computed(() => Math.floor(remaining.value / 60) + ':' + String(remaining.value % 60).padStart(2, '0'))
let clock: ReturnType<typeof setInterval>
const listeners: (() => void)[] = []
function clear() {
  clearInterval(clock)
  listeners.splice(0).forEach(off => off())
  pair.value = undefined
  qr.value = code.value = ''
}
function success(result: Result) {
  clear()
  error.value = ''
  message.value = '同步完成 · 本机接收 ' + result.received + '，发送 ' + result.sent + '。'
    + (result.conflicts ? '有 ' + result.conflicts + ' 处冲突，请查找「手机冲突」核对副本。' : '无冲突。')
}
function failed(reason: string) {
  clear()
  message.value = ''
  error.value = reason + ' 请检查两端内容并重新配对。'
}
async function run(action: () => Promise<void>) {
  if (pending.value) return
  pending.value = true
  emit('busy', true)
  error.value = message.value = ''
  try { await action() }
  catch (e) { error.value = String(e) }
  finally { pending.value = false; emit('busy', false) }
}
async function start() {
  const { default: generator } = await import('qrcode-generator')
  try {
    listeners.push(await listen<Result>('lan-synced', e => success(e.payload)))
    listeners.push(await listen<string>('lan-error', e => failed(e.payload)))
    pair.value = await invoke<Pair>('lan_start', { graphId: props.graphId })
  } catch (e) { clear(); throw e }
  const image = generator(0, 'M')
  image.addData(pair.value.code)
  image.make()
  qr.value = image.createDataURL(5)
  const tick = () => {
    if (!pair.value) return
    remaining.value = Math.max(0, Math.ceil((pair.value.expires - Date.now()) / 1000))
    // 已连接的手机可能仍在传输。以服务端最终事件为准。
    if (!remaining.value) clearInterval(clock)
  }
  clock = setInterval(tick, 1000)
  tick()
}
async function stop() {
  await invoke('lan_stop')
  clear()
  message.value = '已停止配对。'
}
async function copy() {
  if (!pair.value) return
  try {
    await navigator.clipboard.writeText(pair.value.code)
    message.value = '已复制，请妥善保管配对串。'
  } catch { error.value = '请手动选中配对串复制。' }
}
async function sync() {
  success(await invoke<Result>('lan_sync', { graphId: props.graphId, code: code.value.trim() }))
}
onUnmounted(() => {
  if (pair.value) void invoke('lan_stop').catch(console.error)
  clear()
})
</script>

<template>
  <div>
    <p>两端连接同一可信局域网，确认图谱并保存编辑。同步期间请保持应用打开，暂停编辑。</p>
    <p>双向同步页面、块层级、任务和闪卡，不传附件。删除块会同步，任一端在回收站的页面会跳过。双方修改同一页时，保留电脑原页并另存手机副本。</p>
    <form v-if="mobile" @submit.prevent="run(sync)">
      <label>电脑端打开「备份与恢复 → 局域网同步」，用手机扫码工具复制配对串，或手动输入。
        <textarea v-model="code" aria-label="配对串" rows="3" placeholder="长按粘贴配对串" autocomplete="off"
          autocapitalize="off" spellcheck="false" :disabled="pending"></textarea>
      </label>
      <button class="primary" :disabled="pending || !code.trim()">{{ pending ? '正在同步…' : '开始双向同步' }}</button>
    </form>
    <template v-else>
      <p>配对串仅供本人使用，持有者可读写当前图谱。关闭或离开此面板将停止等待。</p>
      <div v-if="pair" class="pair">
        <img v-if="remaining" :src="qr" alt="单次配对二维码" />
        <div>
          <template v-if="remaining">
            <strong>等待手机连接 · {{ countdown }}</strong>
            <p>{{ pair.address }}</p>
            <textarea readonly aria-label="配对串" :value="pair.code" rows="3" @focus="($event.target as HTMLTextAreaElement).select()"></textarea>
            <button class="primary" @click="copy">复制配对串</button>
          </template>
          <p v-else>配对时间已到，正在等待最终同步结果…</p>
          <button :disabled="pending" @click="run(stop)">停止配对</button>
        </div>
      </div>
      <button v-else class="primary" :disabled="pending" @click="run(start)">生成一次性配对串</button>
    </template>
    <p v-if="error" role="alert">{{ error }}</p>
    <p v-if="message" role="status">{{ message }}</p>
  </div>
</template>

<style scoped>
.pair { display:flex; align-items:center; flex-wrap:wrap; gap:18px }
.pair div { flex:1; min-width:min(240px,100%) }
img { max-width:100% }
textarea,button { font:inherit; color:inherit; background:var(--content-bg); border:1px solid var(--divider); border-radius:6px; padding:8px }
textarea { display:block; box-sizing:border-box; width:100%; margin:10px 0; font-family:monospace; user-select:text }
button { cursor:pointer; margin-right:8px }
button:hover,.primary { border-color:var(--accent); background:var(--hover) }
button:disabled { opacity:.5 }
[role=alert] { color:var(--error-text,#ffc0ad) }
</style>
