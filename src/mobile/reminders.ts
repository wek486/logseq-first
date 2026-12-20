import { invoke } from '@tauri-apps/api/core'
import { reactive } from 'vue'
import { nativeAvailable, nativeText } from './native'

/** list_tasks 中提醒需要的字段。 */
export type TimedTask = {
  block_id: number
  page_id: number
  content: string
  marker: 'TODO' | 'DOING' | 'DONE'
  deadline_at: number | null
  reminder_minutes: number | null
  deadline_day: string | null
  scheduled_day: string | null
}

/** 交给系统的一条通知。key 相同的通知在手机上只弹一次。 */
export type Alarm = { key: string; at: number; page: number; block: number; title: string; text: string }

/** 只有日期没有时间的截止日和计划日在当天这个时刻提醒。 */
export const MORNING_HOUR = 9
/** 应用没开、系统推迟闹钟时，错过不久的提醒在下次排程时补发。 */
const GRACE = 10 * 60_000
const LIMIT = 200

export const REMINDER_CHOICES: [number | null, string][] = [
  [null, '只在截止时'], [5, '提前 5 分钟'], [15, '提前 15 分钟'], [30, '提前 30 分钟'],
  [60, '提前 1 小时'], [120, '提前 2 小时'], [1440, '提前 1 天'],
]

export function reminderLabel(minutes: number | null) {
  return REMINDER_CHOICES.find(([m]) => m === minutes)?.[1]
    ?? (minutes! % 60 ? `提前 ${minutes} 分钟` : `提前 ${minutes! / 60} 小时`)
}

function pad(n: number) { return String(n).padStart(2, '0') }
export function clock(at: number) {
  const d = new Date(at)
  return `${d.getMonth() + 1} 月 ${d.getDate()} 日 ${pad(d.getHours())}:${pad(d.getMinutes())}`
}
function morning(day: string) {
  const [y, m, d] = day.split('-').map(Number)
  const at = new Date(y, m - 1, d, MORNING_HOUR).getTime()
  return Number.isFinite(at) ? at : null
}

/** 通知里显示的任务文字：去掉任务标记和 Markdown 符号，私密任务只显示占位。 */
export function taskSummary(content: string) {
  if (/(^|\s)#私密(\s|$)|\[\[私密\]\]/.test(content)) return '一项私密任务'
  return plainTask(content)
}

/** 任务首行的纯文本，用于任务列表和通知。 */
export function plainTask(content: string) {
  const body = content.replace(/^(TODO|DOING|DONE) /, '').replace(/^\[#[ABC]\] /, '')
  const text = body.split('\n')[0]
    .replace(/\{\{[^}]*\}\}(\{[^}]*\})?/g, '')
    .replace(/<!--.*?-->/g, '')
    .replace(/!\[([^\]]*)\]\([^)]*\)(\{[^}]*\})?/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/\[\[([^\]]+)\]\]/g, '$1')
    .replace(/\(\([^)]*\)\)/g, '')
    .replace(/^#{1,6} /, '')
    .replace(/(\*\*|__|~~|`|\*)/g, '')
    .replace(/\s+/g, ' ').trim()
  return (text.length > 120 ? text.slice(0, 119) + '…' : text) || '空白任务'
}

/** 根据任务的截止时间、提前提醒、截止日和计划日算出接下来要弹的通知。 */
export function plan(tasks: TimedTask[], now: number): Alarm[] {
  const alarms: Alarm[] = []
  for (const t of tasks) {
    if (t.marker === 'DONE') continue
    const title = taskSummary(t.content)
    const base = { page: t.page_id, block: t.block_id, title }
    const add = (key: string, at: number | null, text: string) => {
      if (at !== null && at >= now - GRACE) alarms.push({ ...base, key: `${t.block_id}:${key}`, at, text })
    }
    if (t.deadline_at !== null) {
      add(`due:${t.deadline_at}`, t.deadline_at, `已到截止时间 ${clock(t.deadline_at)}`)
      const m = t.reminder_minutes
      // 刚设的提醒时间已经过了但还没截止，立即提醒一次。
      if (m && t.deadline_at > now) add(`soon:${t.deadline_at}:${m}`, Math.max(t.deadline_at - m * 60_000, now), `${clock(t.deadline_at)} 截止`)
    } else if (t.deadline_day) {
      add(`day:${t.deadline_day}`, morning(t.deadline_day), '今天截止')
    }
    if (t.scheduled_day && t.scheduled_day !== t.deadline_day) add(`plan:${t.scheduled_day}`, morning(t.scheduled_day), '今天计划做')
  }
  return alarms.sort((a, b) => a.at - b.at).slice(0, LIMIT)
}

/** 桌面小组件的一行：when 是排序用的时刻（只有日期时为当天 0 点），timed 表示精确到分钟。 */
export type WidgetItem = { page: number; block: number; text: string; when: number | null; timed: boolean; due: boolean; doing: boolean }
export const WIDGET_ROWS = 8

function midnight(day: string) {
  const [y, m, d] = day.split('-').map(Number)
  const at = new Date(y, m - 1, d).getTime()
  return Number.isFinite(at) ? at : null
}

/** 桌面小组件显示的待办：有截止或计划的按时间排在前面，其余保持任务页的顺序。私密任务只显示占位。 */
export function widgetItems(tasks: TimedTask[]): { total: number; items: WidgetItem[] } {
  const open = tasks.filter(t => t.marker !== 'DONE')
  const items = open.map((t, index) => {
    const timed = t.deadline_at !== null
    const day = t.deadline_day ?? t.scheduled_day
    const when = timed ? t.deadline_at : day ? midnight(day) : null
    // 只有日期的截止日按当天结束排序，已过点的定时截止排在当天截止的前面。
    const order = when === null ? Infinity : !timed && t.deadline_day ? when + 86_400_000 - 1 : when
    return { index, order, item: { page: t.page_id, block: t.block_id, text: taskSummary(t.content), when, timed,
      due: timed || !!t.deadline_day, doing: t.marker === 'DOING' } }
  })
  items.sort((a, b) => a.order - b.order || a.index - b.index)
  return { total: open.length, items: items.slice(0, WIDGET_ROWS).map(x => x.item) }
}

/** 系统通知权限和准时闹钟权限，由数据页和任务页显示。 */
export const reminderState = reactive({ supported: false, notify: true, exact: true, upcoming: 0 })

export async function reminderStatus() {
  if (!nativeAvailable()) return reminderState
  const text = await nativeText('remind-status').catch(() => '')
  reminderState.supported = text.startsWith('notify=')
  reminderState.notify = !text.includes('notify=0')
  reminderState.exact = !text.includes('exact=0')
  return reminderState
}

let timer: ReturnType<typeof setTimeout> | undefined
let running: Promise<void> | undefined

/** 把当前图谱的提醒和桌面小组件的待办交给系统。编辑、同步、勾选后都会调用，短时间内多次调用只做一次。 */
export function refreshReminders(delay = 1000) {
  if (!nativeAvailable()) return
  clearTimeout(timer)
  timer = setTimeout(() => {
    running = (running ?? Promise.resolve()).then(async () => {
      const tasks = await invoke<TimedTask[]>('list_tasks')
      const alarms = plan(tasks, Date.now())
      reminderState.upcoming = alarms.length
      await nativeText('remind:' + JSON.stringify(alarms))
      await nativeText('widget:' + JSON.stringify(widgetItems(tasks)))
      await reminderStatus()
    }).catch(() => undefined)
  }, delay)
}

/** 点开通知或桌面小组件时，原生端记下要打开的任务，或要新建一条快速记录。 */
export async function takeTarget(): Promise<{ page: number; block: number } | 'capture' | undefined> {
  if (!nativeAvailable()) return
  const text = await nativeText('take-target').catch(() => '')
  if (text === 'capture') return 'capture'
  const m = /^(\d+):(\d+)$/.exec(text)
  return m ? { page: Number(m[1]), block: Number(m[2]) } : undefined
}

/** 请求通知权限；已被拒绝两次时打开系统设置。 */
export async function enableNotifications() {
  const result = await nativeText('notify-permission')
  await reminderStatus()
  return result
}

export async function allowExactAlarms() {
  await nativeText('exact-settings')
}
