<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { localDay } from '../command/journal-date'

type Block = { id: number; page_id: number; parent_id: number | null; position: number; content: string }
type Note = { page: { title: string; journal_day: string | null }; blocks: Block[] }
type Queue = { blocks: Block[]; reviewed: number; remaining: number }
const emit = defineEmits<{ open: [pageId: number, blockId: number] }>()
const grades = { again: '忘记', hard: '困难', good: '记得', easy: '简单' }
const current = ref<Block>()
const note = ref<Note>()
const reviewed = ref(0)
const remaining = ref(0)
const revealed = ref(false)
const busy = ref(false)
const error = ref('')
const panel = ref<HTMLElement>()
const retries = new Map<number, Block>()
const repeated = new Set<number>()
let day = ''

const question = computed(() => current.value?.content.replace(/^(TODO|DOING|DONE) /, '')
  .replace(/(^|[^\p{L}\p{M}\p{N}_/#])#(?:card(?![\p{L}\p{M}\p{N}_-])|\[\[\s*card\s*\]\])/giu, '$1').trim())

const answers = computed(() => {
  const rows: { block: Block; depth: number }[] = []
  if (!current.value || !note.value) return rows
  const children = new Map<number, Block[]>()
  for (const block of note.value.blocks) {
    if (block.parent_id === null) continue
    if (!children.has(block.parent_id)) children.set(block.parent_id, [])
    children.get(block.parent_id)!.push(block)
  }
  function collect(id: number, depth: number) {
    const group = children.get(id)
    if (!group) return
    children.delete(id)
    for (const block of group.sort((a, b) => a.position - b.position)) {
      rows.push({ block, depth })
      collect(block.id, depth + 1)
    }
  }
  collect(current.value.id, 0)
  return rows
})

async function advance(rating?: keyof typeof grades) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    const today = localDay()
    if (day !== today) {
      day = today
      retries.clear()
      repeated.clear()
    } else if (rating && revealed.value && current.value) {
      const card = current.value
      await invoke('rate_card', { id: card.id, rating, day, now: Date.now() })
      retries.delete(card.id)
      if (rating === 'again' && !repeated.has(card.id)) {
        repeated.add(card.id)
        retries.set(card.id, card)
      }
    }
    revealed.value = false
    current.value = undefined
    const newLimit = Number(localStorage.getItem('logseq-first.new-card-limit') ?? 20)
    const queue = await invoke<Queue>('review_queue', { day, newLimit, pageId: null })
    reviewed.value = queue.reviewed
    remaining.value = queue.remaining + retries.size
    const card = queue.blocks[0] ?? retries.values().next().value
    note.value = card ? await invoke<Note>('load_page', { pageId: card.page_id }) : undefined
    current.value = card
    await nextTick()
    if (rating) panel.value?.scrollIntoView({ block: 'start' })
  } catch (reason) {
    error.value = String(reason)
  } finally {
    busy.value = false
  }
}

onMounted(() => advance())
</script>

<template>
  <section ref="panel" class="review" :aria-busy="busy">
    <h1>闪卡复习</h1>
    <div v-if="remaining || reviewed" class="summary" aria-live="polite">
      <span>今日已复习 {{ reviewed }} 次</span><span>剩余 {{ remaining }} 张</span>
      <progress :value="reviewed" :max="remaining + reviewed" aria-label="今日复习进度" />
    </div>
    <p v-if="error" role="alert">{{ error }} <button @click="advance()">重新加载</button></p>
    <template v-else-if="current && note">
      <article>
        <button class="source" :disabled="busy" @click="emit('open', current.page_id, current.id)">
          {{ note.page.journal_day || note.page.title }} ›
        </button>
        <h2>{{ question || '空白问题' }}</h2>
        <div v-if="revealed" class="answer">
          <strong>答案</strong>
          <p v-for="{ block, depth } in answers" :key="block.id"
            :style="{ paddingLeft: Math.min(depth, 5) * 14 + 'px' }">{{ block.content }}</p>
          <p v-if="!answers.length">还没有答案，可点上方来源，在问题下添加子块。</p>
        </div>
      </article>
      <div v-if="revealed" class="grades">
        <button v-for="(label, key) in grades" :key="key" :class="key" :disabled="busy"
          @click="advance(key)">{{ label }}</button>
      </div>
      <button v-else class="reveal" :disabled="busy" @click="revealed = true">显示答案</button>
    </template>
    <p v-else-if="busy" role="status">正在读取闪卡…</p>
    <article v-else>
      <h2>{{ reviewed ? '今日复习完成' : '今天没有待复习的闪卡' }}</h2>
      <p>在问题末尾加上 #card，再把答案写进子块，就能创建闪卡。</p>
    </article>
  </section>
</template>

<style scoped>
.review { overflow-wrap: anywhere; scroll-margin-top: 20px; }
h1 { margin: 0 0 18px; font-size: 26px; }
.summary { display: flex; justify-content: space-between; flex-wrap: wrap; gap: 10px; color: var(--muted); font-size: 14px; }
progress { width: 100%; height: 6px; border: none; border-radius: 4px; overflow: hidden; accent-color: var(--accent); }
progress::-webkit-progress-bar { background: var(--line); }
progress::-webkit-progress-value { background: var(--accent); }
article { margin: 20px 0; padding: 14px 20px 24px; border-radius: 18px; background: white; border: 1px solid var(--line); }
button { color: var(--accent); background: transparent; font: inherit; min-height: 48px; padding: 0; border: none; border-radius: 14px; font-weight: 600; }
button:active, button:disabled { opacity: .6; }
.source { text-align: left; font-size: 14px; overflow-wrap: anywhere; }
h2 { margin: 12px 0 20px; font-size: 21px; line-height: 1.6; white-space: pre-wrap; }
.answer { border-top: 1px solid var(--line); padding-top: 20px; }
strong { color: var(--muted); font-size: 14px; }
p { white-space: pre-wrap; line-height: 1.7; margin: 8px 0; }
.reveal { background: var(--accent); color: white; width: 100%; min-height: 54px; }
.grades { display: grid; grid-template-columns: repeat(2, 1fr); gap: 10px; }
.again { color: #a23831; background: #fcece9; }
.hard { color: #85521d; background: #f9efdf; }
.good { background: #dff3eb; }
.easy { color: #315e8b; background: #e5effb; }
</style>
