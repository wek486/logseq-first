<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { deadlineInput } from '../command/task-clock'
import {
  MORNING_HOUR, REMINDER_CHOICES, plainTask, allowExactAlarms, clock, enableNotifications, refreshReminders,
  reminderLabel, reminderState, reminderStatus,
} from './reminders'

type Task = {
  block_id: number
  page_id: number
  title: string
  journal_day: string | null
  marker: 'TODO' | 'DOING' | 'DONE'
  content: string
  deadline_day: string | null
  scheduled_day: string | null
  children: number
  done: number
  deadline_at: number | null
  progress: number | null
  reminder_minutes: number | null
}

const emit = defineEmits<{ open: [pageId: number, blockId: number] }>()
const tasks = ref<Task[]>([])
const completed = ref(false)
const busy = ref(false)
const error = ref('')
const remaining = computed(() => tasks.value.filter(task => task.marker !== 'DONE').length)
const now = ref(Date.now())
/** 截止时间，只有截止日的按当天早上算，用来把快到期的任务排在前面。 */
function dueAt(task: Task) {
  if (task.deadline_at !== null) return task.deadline_at
  return task.deadline_day ? new Date(task.deadline_day + `T${String(MORNING_HOUR).padStart(2, '0')}:00`).getTime() : Infinity
}
const visible = computed(() => {
  const list = tasks.value.filter(task => (task.marker === 'DONE') === completed.value)
  return completed.value ? list : list.map((t, i) => [t, i] as const)
    .sort(([a, i], [b, j]) => dueAt(a) - dueAt(b) || i - j).map(([t]) => t)
})
const timed = computed(() => tasks.value.some(t => t.marker !== 'DONE' && (t.deadline_at !== null || t.deadline_day || t.scheduled_day)))

// 正在设置提醒的任务。
const editing = ref<number>()
const when = ref('')
const ahead = ref('')
const invalid = ref('')
function startEdit(task: Task) {
  if (editing.value === task.block_id) return (editing.value = undefined)
  editing.value = task.block_id
  when.value = deadlineInput(task.deadline_at, task.deadline_day)
  if (!when.value) {
    const soon = new Date(Date.now() + 3600_000)
    soon.setMinutes(0, 0, 0)
    when.value = deadlineInput(soon.getTime())
  }
  ahead.value = task.deadline_at === null ? '30' : String(task.reminder_minutes ?? '')
  invalid.value = ''
}
async function saveTiming(task: Task, clear = false) {
  const time = clear ? null : new Date(when.value).getTime()
  if (time !== null && (!Number.isFinite(time) || deadlineInput(time) !== when.value)) {
    invalid.value = '请选择有效的日期和时间'
    return
  }
  await apply(async () => {
    await invoke('set_task_timing', {
      id: task.block_id,
      timing: { deadline_at: time, progress: task.progress, reminder_minutes: time === null || !ahead.value ? null : Number(ahead.value) },
      deadlineDay: time === null ? null : when.value.slice(0, 10),
    })
    editing.value = undefined
    if (time !== null && time > Date.now() && reminderState.supported && !reminderState.notify) await enableNotifications().catch(() => undefined)
  })
}
async function notifyOn() {
  try { await enableNotifications() } catch (e) { error.value = String(e) }
}

async function apply(change?: () => Promise<void>) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    await change?.()
    tasks.value = await invoke<Task[]>('list_tasks')
    now.value = Date.now()
    if (change) refreshReminders(0)
  } catch (reason) {
    error.value = String(reason)
  } finally {
    busy.value = false
  }
}
function refresh(task?: Task) {
  return apply(task && (async () => {
    await invoke('set_blocks_marker', { blockIds: [task.block_id], marker: task.marker === 'DONE' ? 'TODO' : 'DONE' })
  }))
}

let ticker: ReturnType<typeof setInterval> | undefined
onMounted(() => {
  void refresh()
  void reminderStatus()
  ticker = setInterval(() => { now.value = Date.now() }, 30_000)
})
onUnmounted(() => clearInterval(ticker))
</script>

<template>
  <section class="tasks" :aria-busy="busy">
    <h1>任务</h1>
    <div class="filters">
      <button :aria-pressed="!completed" @click="completed = false">未完成 {{ remaining }}</button>
      <button :aria-pressed="completed" @click="completed = true">已完成 {{ tasks.length - remaining }}</button>
    </div>
    <p v-if="timed && reminderState.supported && !reminderState.notify" class="hint">
      通知已关闭，到期提醒不会弹出。<button @click="notifyOn">开启通知</button>
    </p>
    <p v-else-if="timed && reminderState.supported && !reminderState.exact" class="hint">
      系统可能把提醒推迟几分钟。<button @click="allowExactAlarms()">允许准时提醒</button>
    </p>
    <p v-if="error" role="alert">{{ error }} <button @click="refresh()">重新加载</button></p>
    <p v-else-if="!visible.length" role="status">
      {{ busy ? '正在读取任务…' : completed ? '还没有完成的任务' : tasks.length ? '所有任务都完成了' : '在笔记块开头输入 TODO 和空格即可添加任务' }}
    </p>
    <ul v-else>
      <li v-for="task in visible" :key="task.block_id">
        <button class="check" role="checkbox" :aria-checked="completed" :aria-label="task.content"
          :disabled="busy" @click="refresh(task)">
          <svg viewBox="0 0 24 24" width="24" height="24" aria-hidden="true">
            <rect x="2" y="2" width="20" height="20" rx="6" stroke="currentColor" stroke-width="1.6"
              :fill="completed ? 'currentColor' : 'none'" />
            <path v-if="completed" d="M7 12l3 3 7-7" stroke="white" stroke-width="2" fill="none" />
          </svg>
        </button>
        <button class="source" :disabled="busy" @click="emit('open', task.page_id, task.block_id)">
          <span :class="{ finished: completed }">{{ plainTask(task.content) }}</span>
          <small>
            <strong v-if="task.marker === 'DOING'">进行中</strong>
            <span v-if="task.children">{{ task.done }}/{{ task.children }} 子任务</span>
            <template v-if="!completed && task.deadline_at !== null">
              <strong v-if="task.deadline_at <= now" class="late">已超时 · {{ clock(task.deadline_at) }} 截止</strong>
              <span v-else>{{ clock(task.deadline_at) }} 截止</span>
              <span v-if="task.reminder_minutes">{{ reminderLabel(task.reminder_minutes) }}提醒</span>
            </template>
            <span v-else-if="!completed && task.deadline_day">{{ task.deadline_day }} 截止</span>
            <span v-else-if="!completed && task.scheduled_day">{{ task.scheduled_day }} 计划</span>
            <span>{{ task.journal_day || task.title }} ›</span>
          </small>
        </button>
        <button v-if="!completed" class="bell" :aria-label="'设置截止和提醒：' + task.content"
          :aria-expanded="editing === task.block_id" :disabled="busy" @click="startEdit(task)">
          <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.7">
            <path d="M6 17V11a6 6 0 0112 0v6l1.5 2h-15zM10 21h4" />
            <circle v-if="task.deadline_at !== null" cx="18.5" cy="5.5" r="2.6" fill="currentColor" stroke="none" />
          </svg>
        </button>
        <form v-if="editing === task.block_id" class="timing" @submit.prevent="saveTiming(task)">
          <label>截止时间 <input v-model="when" type="datetime-local" required :disabled="busy" /></label>
          <label>提醒
            <select v-model="ahead" :disabled="busy">
              <option v-for="[m, label] in REMINDER_CHOICES" :key="label" :value="m === null ? '' : String(m)">{{ label }}</option>
            </select>
          </label>
          <p v-if="invalid" role="alert">{{ invalid }}</p>
          <div class="actions">
            <button v-if="task.deadline_at !== null || task.deadline_day" type="button" class="clear" :disabled="busy" @click="saveTiming(task, true)">清除截止</button>
            <button type="button" :disabled="busy" @click="editing = undefined">取消</button>
            <button type="submit" class="save" :disabled="busy">保存</button>
          </div>
        </form>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.tasks { overflow-wrap: anywhere; }
h1 { font-size: 26px; margin: 0 0 18px; }
button { border: 0; background: transparent; color: inherit; font: inherit; min-height: 46px; }
button:active { opacity: .65; }
.filters { display: flex; padding: 3px; border-radius: 14px; background: #eaf0ed; }
.filters button { flex: 1; color: var(--muted); font-size: 15px; }
.filters [aria-pressed=true] { background: white; color: var(--accent); font-weight: 650; border-radius: 11px; box-shadow: 0 1px 3px #23453715; }
ul { padding: 0; margin: 10px 0 0; }
li { display: flex; flex-wrap: wrap; align-items: flex-start; border-bottom: 1px solid var(--line); }
.bell { display: grid; place-items: center; width: 44px; margin-top: 5px; color: var(--muted); }
.bell[aria-expanded=true] { color: var(--accent); }
.timing { flex-basis: 100%; display: grid; gap: 10px; padding: 4px 0 14px 36px; font-size: 15px; }
.timing label { display: grid; gap: 4px; color: var(--muted); font-size: 13px; }
.timing input, .timing select { width: 100%; min-height: 44px; padding: 0 10px; border: 1px solid var(--line); border-radius: 10px; background: white; color: inherit; font: inherit; font-size: 16px; }
.timing p { margin: 0; color: #b3261e; text-align: left; }
.actions { display: flex; justify-content: flex-end; gap: 6px; }
.actions button { padding: 0 14px; border-radius: 10px; color: var(--accent); }
.actions .save { background: var(--accent); color: white; font-weight: 650; }
.actions .clear { margin-right: auto; color: #b3261e; }
.late { color: #b3261e; font-weight: 600; }
.hint { margin: 12px 0 0; padding: 10px 12px; border-radius: 12px; background: #fff4dc; color: #6b4e00; text-align: left; font-size: 14px; }
.hint button { min-height: 32px; margin-left: 4px; font-weight: 650; }
.check { display: grid; place-items: center; width: 48px; margin: 5px 0 0 -12px; color: var(--accent); }
.source { flex: 1; min-width: 0; padding: 15px 0; text-align: left; line-height: 1.55; white-space: pre-wrap; overflow-wrap: anywhere; }
.finished { text-decoration: line-through; color: var(--muted); }
small { margin-top: 6px; display: flex; flex-wrap: wrap; gap: 3px 12px; font-size: 13px; color: var(--muted); }
strong, p button { color: var(--accent); }
p { color: var(--muted); text-align: center; margin: 36px 0; line-height: 1.7; }
</style>
