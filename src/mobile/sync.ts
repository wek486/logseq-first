import { reactive } from 'vue'
import { invoke } from '@tauri-apps/api/core'

export type Device = {
  id: string; name: string; role: 'phone' | 'computer'; address: string | null
  remote_graph_name: string | null; auto: boolean; paired_at: number
  last_sync_at: number | null; last_error: string | null
}
export type Devices = { id: string; name: string; listen: boolean; devices: Device[] }
export type Summary = {
  device: string; device_name: string
  notes: { received: number; sent: number; conflicts: number }
  assets: { received: number; sent: number; linked: number; failed: number; skipped: number; deferred?: number }
}

/** 前台自动同步的唯一状态源，手机端顶部状态条和数据管理页共用。 */
export const syncState = reactive({
  state: 'none' as 'none' | 'idle' | 'syncing' | 'ok' | 'offline' | 'error' | 'paused',
  message: '',
  last: 0,
  device: '',
})

const PERIOD = 2 * 60_000
let timer: ReturnType<typeof setTimeout> | undefined
let failures = 0
let hooks = {
  graph: (): number | undefined => undefined,
  ready: (): boolean => false,
  changed: (_: Summary) => {},
}

export function describe(s: Summary) {
  const parts = [`收到 ${s.notes.received} 页，发出 ${s.notes.sent} 页`]
  const files = s.assets.received + s.assets.linked
  if (files || s.assets.sent) parts.push(`附件收 ${files} 发 ${s.assets.sent}`)
  if (s.notes.conflicts) parts.push(`${s.notes.conflicts} 处冲突，请查找「手机冲突」核对`)
  if (s.assets.failed) parts.push(`${s.assets.failed} 个附件校验失败，下次同步重试`)
  if (s.assets.skipped) parts.push(`${s.assets.skipped} 个附件跳过`)
  return parts.join('，')
}

/** 用户点过「下载到本机」的电脑视频，按图谱记在本机；下载完成后移除。中断的下载在下次同步时续传。 */
function requestKey(graph: number) { return `lf-video-requests-${graph}` }
export function requestedVideos(graph: number): string[] {
  try { return JSON.parse(localStorage.getItem(requestKey(graph)) ?? '[]') } catch { return [] }
}
function saveRequests(graph: number, list: string[]) {
  try { localStorage.setItem(requestKey(graph), JSON.stringify(list)) } catch { /* 存储不可用时只影响续传 */ }
}
export function requestVideo(path: string) {
  const graph = hooks.graph()
  if (graph === undefined) return
  const list = requestedVideos(graph)
  if (!list.includes(path)) saveRequests(graph, [...list, path])
  return syncNow()
}
export function videoArrived(path: string) {
  const graph = hooks.graph()
  if (graph === undefined) return
  const list = requestedVideos(graph)
  if (list.includes(path)) saveRequests(graph, list.filter(p => p !== path))
}

let meter: ReturnType<typeof setInterval> | undefined
function watchProgress(name: string) {
  clearInterval(meter)
  meter = setInterval(async () => {
    if (syncState.state !== 'syncing') return clearInterval(meter)
    const [done, total] = await invoke<[number, number]>('lan_progress').catch(() => [0, 0])
    if (total > 0 && syncState.state === 'syncing') {
      const mb = (n: number) => (n / 1048576).toFixed(n < 10485760 ? 1 : 0)
      syncState.message = `正在与「${name}」传输附件 ${Math.floor(done * 100 / total)}%（${mb(done)} / ${mb(total)} MB）`
    }
  }, 1000)
}

/** 记录一次成功同步；配对面板直接完成的同步也经由这里反映到状态条。 */
export function recordSync(summary: Summary) {
  failures = 0
  syncState.state = 'ok'
  syncState.device = summary.device_name
  syncState.last = Date.now()
  syncState.message = describe(summary)
}

/** 移除电脑后，状态条不再显示它的旧状态。 */
export function forgetDevice(name: string) {
  if (syncState.device !== name || syncState.state === 'syncing') return
  syncState.state = 'none'
  syncState.message = ''
  syncState.device = ''
}

export function configureSync(next: typeof hooks) {
  hooks = next
}

export async function syncNow(options: { deviceId?: string; rebind?: boolean; auto?: boolean } = {}) {
  const graphId = hooks.graph()
  if (graphId === undefined || syncState.state === 'syncing') return
  let target: Device | undefined
  try {
    const list = await invoke<Devices>('list_devices')
    const computers = list.devices.filter(d => d.role === 'computer')
    target = options.deviceId ? computers.find(d => d.id === options.deviceId)
      : computers.find(d => d.auto || !options.auto)
  } catch (e) {
    syncState.state = 'error'
    syncState.message = String(e)
    return
  }
  if (!target) {
    syncState.state = 'none'
    syncState.message = ''
    return
  }
  syncState.state = 'syncing'
  syncState.device = target.name
  syncState.message = '正在与「' + target.name + '」同步…'
  watchProgress(target.name)
  try {
    const videos = requestedVideos(graphId)
    const summary = await invoke<Summary>('lan_sync_device', { graphId, deviceId: target.id, rebind: !!options.rebind, videos })
    recordSync({ ...summary, device_name: target.name })
    if (summary.notes.received || summary.notes.conflicts || summary.assets.received || summary.assets.linked) {
      hooks.changed(summary)
    }
    return summary
  } catch (e) {
    const text = String(e)
    if (text.includes('正在同步')) { syncState.state = 'idle'; return }
    // 编辑与同步撞车时不覆盖本机内容，稍后自然重试，不算失败。
    if (text.includes('同步期间手机笔记已修改') && options.auto) { syncState.state = 'idle'; return }
    failures++
    const offline = text.includes('局域网连接失败') || text.includes('同步超时')
    syncState.state = text.includes('图谱不一致') ? 'paused' : offline && options.auto ? 'offline' : 'error'
    syncState.message = text
    if (!options.auto) throw e
  } finally {
    if (syncState.state !== 'paused') schedule()
  }
}

/** 编辑停止、回到前台或定时触发。编辑中、页面隐藏或有操作未完成时稍后再试。 */
export function schedule(delay?: number) {
  clearTimeout(timer)
  if (document.hidden || syncState.state === 'paused') return
  const wait = delay ?? (failures ? Math.min(2 ** failures, 16) * 60_000 : PERIOD)
  timer = setTimeout(() => {
    if (!hooks.ready()) return schedule(15_000)
    void syncNow({ auto: true })
  }, wait)
}

export function pause() {
  clearTimeout(timer)
}

export function resume() {
  if (syncState.state === 'paused') syncState.state = 'idle'
  failures = 0
}
