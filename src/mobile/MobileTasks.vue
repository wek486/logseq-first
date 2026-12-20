<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'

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
}

const emit = defineEmits<{ open: [pageId: number, blockId: number] }>()
const tasks = ref<Task[]>([])
const completed = ref(false)
const busy = ref(false)
const error = ref('')
const remaining = computed(() => tasks.value.filter(task => task.marker !== 'DONE').length)
const visible = computed(() => tasks.value.filter(task => (task.marker === 'DONE') === completed.value))

async function refresh(task?: Task) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    if (task) {
      await invoke('set_blocks_marker', {
        blockIds: [task.block_id], marker: task.marker === 'DONE' ? 'TODO' : 'DONE',
      })
    }
    tasks.value = await invoke<Task[]>('list_tasks')
  } catch (reason) {
    error.value = String(reason)
  } finally {
    busy.value = false
  }
}

onMounted(() => refresh())
</script>

<template>
  <section class="tasks" :aria-busy="busy">
    <h1>任务</h1>
    <div class="filters">
      <button :aria-pressed="!completed" @click="completed = false">未完成 {{ remaining }}</button>
      <button :aria-pressed="completed" @click="completed = true">已完成 {{ tasks.length - remaining }}</button>
    </div>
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
          <span :class="{ finished: completed }">{{ task.content.replace(/^(TODO|DOING|DONE) /, '').trim() || '空白任务' }}</span>
          <small>
            <strong v-if="task.marker === 'DOING'">进行中</strong>
            <span v-if="task.children">{{ task.done }}/{{ task.children }} 子任务</span>
            <span v-if="!completed && task.deadline_day">{{ task.deadline_day }} 截止</span>
            <span v-else-if="!completed && task.scheduled_day">{{ task.scheduled_day }} 计划</span>
            <span>{{ task.journal_day || task.title }} ›</span>
          </small>
        </button>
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
li { display: flex; align-items: flex-start; border-bottom: 1px solid var(--line); }
.check { display: grid; place-items: center; width: 48px; margin: 5px 0 0 -12px; color: var(--accent); }
.source { flex: 1; min-width: 0; padding: 15px 0; text-align: left; line-height: 1.55; white-space: pre-wrap; overflow-wrap: anywhere; }
.finished { text-decoration: line-through; color: var(--muted); }
small { margin-top: 6px; display: flex; flex-wrap: wrap; gap: 3px 12px; font-size: 13px; color: var(--muted); }
strong, p button { color: var(--accent); }
p { color: var(--muted); text-align: center; margin: 36px 0; line-height: 1.7; }
</style>
