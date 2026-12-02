<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { formatJournalTitle } from './journal-date'

type Page = { id: number; title: string; journal_day: string | null }
type Destination = 'today' | 'new' | number
const props = defineProps<{
  kind: 'task' | 'card'; pages: Page[]; defaultPage?: number; todayId?: number; busy: boolean
}>()
const emit = defineEmits<{
  cancel: []
  save: [item: { destination: Destination; pageTitle: string; content: string; answer?: string }]
}>()
const destination = ref<Destination>(props.defaultPage && props.defaultPage !== props.todayId ? props.defaultPage : 'today')
const pageTitle = ref('')
const content = ref('')
const contentField = ref<HTMLInputElement>()
const answer = ref('')
const destinations = computed(() => props.pages.filter(page => page.id !== props.todayId))
const valid = computed(() => Boolean(content.value.trim()) && (destination.value !== 'new' || Boolean(pageTitle.value.trim()))
  && (props.kind !== 'card' || Boolean(answer.value.trim())))

onMounted(() => contentField.value?.focus())

function save() {
  if (!valid.value || props.busy) return
  emit('save', {
    destination: destination.value, pageTitle: pageTitle.value, content: content.value,
    answer: props.kind === 'card' ? answer.value : undefined,
  })
}
</script>

<template>
  <form class="item-form" :aria-label="kind === 'task' ? '新增任务' : '新增卡片'" @submit.prevent="save">
    <label>{{ kind === 'task' ? '任务内容' : '问题' }}
      <input ref="contentField" v-model="content" required :disabled="busy" />
    </label>
    <label v-if="kind === 'card'">答案
      <textarea v-model="answer" rows="3" required :disabled="busy" />
    </label>
    <label>保存到页面
      <select v-model="destination" :disabled="busy">
        <option value="today">今天的日志</option>
        <option v-for="page in destinations" :key="page.id" :value="page.id">
          {{ page.journal_day ? formatJournalTitle(page.journal_day) : page.title }}
        </option>
        <option value="new">新建页面…</option>
      </select>
    </label>
    <label v-if="destination === 'new'">页面名称
      <input v-model="pageTitle" required :disabled="busy" />
    </label>
    <div class="form-actions">
      <button type="submit" :disabled="busy || !valid">{{ kind === 'task' ? '保存任务' : '保存卡片' }}</button>
      <button type="button" :disabled="busy" @click="emit('cancel')">取消</button>
    </div>
  </form>
</template>

<style scoped>
.item-form {
  display: grid;
  gap: 10px;
  max-width: 520px;
  padding: 14px;
  margin-bottom: 16px;
  border: 1px solid #31545d;
  border-radius: 7px;
  background: #10343d;
}
label { display: grid; gap: 4px; font-size: .9rem; }
input, textarea, select, button { font: inherit; color: inherit; background: #0a2831; border: 1px solid #41626a; border-radius: 5px; padding: 5px 8px; }
textarea { resize: vertical; }
.form-actions { display: flex; gap: 6px; }
button { cursor: pointer; }
button[type="submit"]:enabled { color: #edf7f8; background: #225765; }
button:disabled { opacity: .6; cursor: default; }
:is(button, input, textarea, select):focus-visible { outline: 2px solid var(--accent, #8ad0d7); outline-offset: 1px; }
</style>
