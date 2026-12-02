<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { countdown, deadlineInput, type TaskTiming } from './task-clock'

const props = defineProps<{
  task: TaskTiming & { scheduled_day: string | null; deadline_day: string | null; children: number; done: number; marker: string | null }
  busy: boolean
  now: number
}>()
const emit = defineEmits<{
  schedule: [day: string | null]
  save: [value: TaskTiming, day: string | null]
}>()
const deadline = ref('')
const progress = ref<number | ''>('')
const reminder = ref<number | ''>('')
const validation = ref('')
const completed = computed(() => props.task.marker === 'DONE')
const displayed = computed(() => completed.value ? 100 : props.task.progress
  ?? (props.task.children ? Math.round(props.task.done / props.task.children * 100) : 0))
const expired = computed(() => !completed.value && props.task.deadline_at !== null && props.now >= props.task.deadline_at)
const deadlineLabel = computed(() => deadlineInput(props.task.deadline_at).replace('T', ' '))

watch(() => [props.task.deadline_at, props.task.deadline_day, props.task.progress, props.task.reminder_minutes] as const,
  ([time, legacy, value, minutes]) => {
    deadline.value = deadlineInput(time, legacy)
    progress.value = value ?? ''
    reminder.value = minutes ?? ''
    validation.value = ''
  }, { immediate: true })

function save() {
  const time = deadline.value ? new Date(deadline.value).getTime() : null
  if (time !== null && (!Number.isFinite(time) || deadlineInput(time) !== deadline.value)) {
    validation.value = '该日期时间在当前时区不可用，请选择其他时间。'
    return
  }
  validation.value = ''
  emit('save', {
    deadline_at: time, progress: progress.value === '' ? null : Number(progress.value),
    reminder_minutes: time === null || reminder.value === '' ? null : Number(reminder.value),
  }, deadline.value ? deadline.value.slice(0, 10) : null)
}
</script>

<template>
  <div class="timing">
    <div class="timing-summary">
      <span class="progress-meter">
        <progress :value="displayed" max="100" aria-label="任务进度"></progress>
        <span>{{ displayed }}%</span>
      </span>
      <span v-if="expired" class="overdue">失败 · 已超时 {{ countdown(now - task.deadline_at!) }}</span>
      <span v-else-if="!completed && task.deadline_at !== null" class="clock">剩余 {{ countdown(task.deadline_at - now) }}</span>
      <time v-if="deadlineLabel" :datetime="deadlineInput(task.deadline_at)">{{ deadlineLabel }} 截止</time>
      <span v-else-if="task.deadline_day">{{ task.deadline_day }} 截止，待设置时间</span>
    </div>
    <details>
      <summary>进度与截止设置</summary>
      <form @submit.prevent="save">
        <label>计划日
          <input type="date" :value="task.scheduled_day" :disabled="busy"
            @change="emit('schedule', ($event.target as HTMLInputElement).value || null)" />
        </label>
        <label>截止日期和时间
          <input v-model="deadline" type="datetime-local" :disabled="busy" />
        </label>
        <label>进度（%）
          <input v-model.number="progress" type="number" min="0" max="100" step="1" placeholder="自动"
            :disabled="busy || completed" />
        </label>
        <label>提前提醒（分钟）
          <input v-model.number="reminder" type="number" min="1" max="525600" step="1" placeholder="不提醒"
            :disabled="busy || !deadline" />
        </label>
        <p v-if="validation" role="alert">{{ validation }}</p>
        <button type="submit" :disabled="busy">保存设置</button>
      </form>
    </details>
  </div>
</template>

<style scoped>
.timing { flex-basis: 100%; margin-left: 24px; font-size: .85rem; color: #bdd8dc; }
.timing-summary, .progress-meter { display: flex; flex-wrap: wrap; align-items: center; gap: 7px; }
.timing-summary { gap: 7px 14px; font-variant-numeric: tabular-nums; margin-bottom: 5px; }
.progress-meter progress { width: 92px; height: 8px; accent-color: #8ad0d7; }
.clock { color: #b5e8ec; }
.overdue { color: #ffc0ad; }
summary { width: fit-content; cursor: pointer; color: #a9cbd1; }
form { display: flex; flex-wrap: wrap; align-items: end; gap: 8px 12px; padding-block: 8px; }
label { display: grid; gap: 3px; }
input, button { font: inherit; color: inherit; background: #10343d; border: 1px solid #41626a; border-radius: 5px; padding: 4px 6px; color-scheme: dark; }
input[type="number"] { width: 82px; }
input::placeholder { color: #9dbcc1; }
button:not(:disabled) { cursor: pointer; background: #225765; }
form p { flex-basis: 100%; color: #ffc0ad; margin: 0; }
</style>
