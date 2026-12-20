<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { describe, forgetDevice, recordSync, resume, schedule, syncNow, syncState, type Device, type Devices, type Summary } from '../mobile/sync'

type Pair = { code: string; address: string; expires: number }
type LanState = { listening: number | null; address: string | null }
const props = defineProps<{ mobile?: boolean; graphId: number }>()
const emit = defineEmits<{ busy: [value: boolean] }>()
const pair = ref<Pair>()
const qr = ref('')
const code = ref('')
const message = ref('')
const error = ref('')
const pending = ref(false)
const remaining = ref(0)
const list = ref<Devices>()
const state = ref<LanState>()
const deviceName = ref('')
const removing = ref('')
const peers = computed(() => list.value?.devices.filter(d => d.role === (props.mobile ? 'computer' : 'phone')) ?? [])
const countdown = computed(() => Math.floor(remaining.value / 60) + ':' + String(remaining.value % 60).padStart(2, '0'))
const time = (ms: number | null) => ms ? new Date(ms).toLocaleString('zh-CN', { hour12: false }) : '尚未同步'
let clock: ReturnType<typeof setInterval>
const listeners: (() => void)[] = []

async function load() {
  list.value = await invoke<Devices>('list_devices')
  deviceName.value ||= list.value.name
  if (!props.mobile) state.value = await invoke<LanState>('lan_state')
}
function clearPairing() {
  clearInterval(clock)
  pair.value = undefined
  qr.value = ''
}
function done(result: Summary) {
  clearPairing()
  code.value = ''
  error.value = ''
  message.value = '与「' + result.device_name + '」同步完成：' + describe(result) + '。'
  void load().catch(e => { error.value = String(e) })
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

// ---- 电脑端 ----
async function start() {
  const { default: generator } = await import('qrcode-generator')
  pair.value = await invoke<Pair>('lan_start', { graphId: props.graphId })
  const image = generator(0, 'M')
  image.addData(pair.value.code)
  image.make()
  qr.value = image.createDataURL(5)
  const tick = () => {
    if (!pair.value) return
    remaining.value = Math.max(0, Math.ceil((pair.value.expires - Date.now()) / 1000))
    if (!remaining.value) clearInterval(clock)
  }
  clock = setInterval(tick, 1000)
  tick()
  await load()
}
async function stop() {
  await invoke('lan_stop')
  clearPairing()
  message.value = '已停止配对。'
  await load()
}
async function copy() {
  if (!pair.value) return
  try {
    await navigator.clipboard.writeText(pair.value.code)
    message.value = '已复制，请只发给自己的手机。'
  } catch { error.value = '请手动选中配对串复制。' }
}
async function setListen(value: boolean) {
  await invoke('set_lan_listen', { listen: value })
  await load()
}

// ---- 手机端 ----
async function pairPhone() {
  if (deviceName.value.trim() && deviceName.value.trim() !== list.value?.name) {
    await invoke('rename_this_device', { name: deviceName.value })
  }
  const result = await invoke<Summary>('lan_pair', { graphId: props.graphId, code: code.value.trim() })
  done(result)
  recordSync(result)
  resume()
  schedule()
}
async function syncDevice(device: Device, rebind = false) {
  if (rebind) resume()
  const result = await syncNow({ deviceId: device.id, rebind })
  if (result) done(result)
  else await load()
}
async function setAuto(device: Device, auto: boolean) {
  await invoke('set_device_auto', { id: device.id, auto })
  await load()
}
async function revoke(device: Device) {
  await invoke('revoke_device', { id: device.id })
  if (props.mobile) forgetDevice(device.name)
  removing.value = ''
  message.value = props.mobile ? '已移除「' + device.name + '」，需要时可重新配对。' : '已撤销「' + device.name + '」的授权，它将无法再连接本机。'
  await load()
}

onMounted(async () => {
  try {
    await load()
    if (!props.mobile) {
      listeners.push(await listen<Summary>('lan-synced', e => done(e.payload)))
      listeners.push(await listen<string>('lan-error', e => {
        clearPairing()
        message.value = ''
        error.value = e.payload
        void load()
      }))
    }
  } catch (e) { error.value = String(e) }
})
onUnmounted(() => {
  if (pair.value) void invoke('lan_stop').catch(console.error)
  clearPairing()
  listeners.splice(0).forEach(off => off())
})
</script>

<template>
  <div class="lan">
    <template v-if="mobile">
      <p>首次配对需要电脑上的一次性配对串，之后手机在前台时会自动同步：打开应用、回到前台、停止编辑后以及每 2 分钟。同步笔记、图片和手机里的视频；电脑上的视频要在笔记中点「下载到本机」后才传到手机。</p>
      <div v-if="syncState.state === 'paused'" class="warn" role="alert">
        {{ syncState.message }}
      </div>
      <h3>已配对的电脑</h3>
      <p v-if="!peers.length">还没有配对的电脑。</p>
      <div v-for="d in peers" :key="d.id" class="device">
        <div>
          <strong>{{ d.name }}</strong>
          <small>{{ d.remote_graph_name ? '图谱「' + d.remote_graph_name + '」 · ' : '' }}{{ time(d.last_sync_at) }}</small>
          <small v-if="d.last_error" class="bad">{{ d.last_error }}</small>
        </div>
        <label class="toggle"><input type="checkbox" :checked="d.auto" :disabled="pending" @change="run(() => setAuto(d, ($event.target as HTMLInputElement).checked))" /> 自动同步</label>
        <div class="row">
          <button class="primary" :disabled="pending || syncState.state === 'syncing'" @click="run(() => syncDevice(d))">
            {{ syncState.state === 'syncing' ? '同步中…' : '立即同步' }}</button>
          <button v-if="syncState.state === 'paused'" :disabled="pending" @click="run(() => syncDevice(d, true))">按当前图谱重新绑定并同步</button>
          <template v-if="removing === d.id">
            <button class="danger" :disabled="pending" @click="run(() => revoke(d))">确认移除</button>
            <button @click="removing = ''">取消</button>
          </template>
          <button v-else :disabled="pending" @click="removing = d.id">移除</button>
        </div>
      </div>
      <h3>添加电脑</h3>
      <form @submit.prevent="run(pairPhone)">
        <label>本机名称（显示在电脑上）
          <input v-model="deviceName" maxlength="60" :disabled="pending" />
        </label>
        <label>电脑端打开「备份与恢复 → 局域网同步」生成配对串，用手机扫码工具复制后粘贴。首次配对会双向合并当前图谱。
          <textarea v-model="code" aria-label="配对串" rows="3" placeholder="长按粘贴配对串" autocomplete="off"
            autocapitalize="off" spellcheck="false" :disabled="pending"></textarea>
        </label>
        <button class="primary" :disabled="pending || !code.trim()">{{ pending ? '正在配对…' : '配对并同步' }}</button>
      </form>
    </template>
    <template v-else>
      <p>两端连接同一可信局域网。手机首次需要扫描一次性配对串，之后会在前台自动同步当前图谱，包括笔记中引用的图片和手机拍摄的视频（电脑上的视频由手机按需下载）。双方修改同一页时，保留电脑原页并另存手机副本。</p>
      <label class="toggle">
        <input type="checkbox" :checked="list?.listen" :disabled="pending" @change="run(() => setListen(($event.target as HTMLInputElement).checked))" />
        允许已配对的手机自动连接
      </label>
      <small v-if="state">{{ state.listening ? '正在监听 ' + (state.address ?? '本机') + ':' + state.listening + '，只接受下列已授权手机' : '未监听，手机只能在配对时连接' }}</small>
      <h3>已授权的手机</h3>
      <p v-if="!peers.length">还没有配对的手机。</p>
      <div v-for="d in peers" :key="d.id" class="device">
        <div>
          <strong>{{ d.name }}</strong>
          <small>配对于 {{ time(d.paired_at) }} · 上次同步 {{ time(d.last_sync_at) }}</small>
          <small v-if="d.last_error" class="bad">{{ d.last_error }}</small>
        </div>
        <div class="row">
          <template v-if="removing === d.id">
            <button class="danger" :disabled="pending" @click="run(() => revoke(d))">确认撤销</button>
            <button @click="removing = ''">取消</button>
          </template>
          <button v-else :disabled="pending" @click="removing = d.id">撤销授权</button>
        </div>
      </div>
      <h3>配对新手机</h3>
      <p>配对串仅供本人使用，5 分钟内有效，成功一次后失效。关闭此面板将停止等待。</p>
      <div v-if="pair" class="pair">
        <img v-if="remaining" :src="qr" alt="单次配对二维码" />
        <div>
          <template v-if="remaining">
            <strong>等待手机连接 · {{ countdown }}</strong>
            <p>{{ pair.address }}</p>
            <textarea readonly aria-label="配对串" :value="pair.code" rows="3" @focus="($event.target as HTMLTextAreaElement).select()"></textarea>
            <button class="primary" @click="copy">复制配对串</button>
          </template>
          <p v-else>配对时间已到，正在等待最终结果…</p>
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
h3 { font-size:1em; margin:18px 0 6px }
small { display:block; opacity:.75 }
.bad,[role=alert],.warn { color:var(--error-text,#ffc0ad) }
.device { border:1px solid var(--divider); border-radius:8px; padding:10px; margin:8px 0; display:grid; gap:8px }
.row { display:flex; flex-wrap:wrap; gap:8px }
.toggle { display:flex; align-items:center; gap:8px }
label { display:block; margin:8px 0 }
textarea,input:not([type=checkbox]),button { font:inherit; color:inherit; background:var(--content-bg); border:1px solid var(--divider); border-radius:6px; padding:8px }
textarea,input:not([type=checkbox]) { display:block; box-sizing:border-box; width:100%; margin:6px 0 }
textarea { font-family:monospace; user-select:text }
button { cursor:pointer }
button:hover,.primary { border-color:var(--accent); background:var(--hover) }
.danger { color:var(--error-text,#ffc0ad) }
button:disabled { opacity:.5 }
</style>
