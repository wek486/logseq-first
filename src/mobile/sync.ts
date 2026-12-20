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
  assets: { received: number; sent: number; linked: number; failed: number; skipped: number }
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
  const images = s.assets.received + s.assets.linked
  if (images || s.assets.sent) parts.push(`图片收 ${images} 发 ${s.assets.sent}`)
  if (s.notes.conflicts) parts.push(`${s.notes.conflicts} 处冲突，请查找「手机冲突」核对`)
  if (s.assets.failed) parts.push(`${s.assets.failed} 张图片校验失败，下次同步重试`)
  if (s.assets.skipped) parts.push(`${s.assets.skipped} 张图片跳过`)
  return parts.join('，')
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
  try {
    const summary = await invoke<Summary>('lan_sync_device', { graphId, deviceId: target.id, rebind: !!options.rebind })
    failures = 0
    syncState.state = 'ok'
    syncState.last = Date.now()
    syncState.message = describe(summary)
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
