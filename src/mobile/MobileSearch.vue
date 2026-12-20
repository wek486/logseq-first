<script setup lang="ts">
import { ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'

type Hit = { page_id: number; block_id: number | null; title: string; snippet: string | null }
defineEmits<{ open: [id: number, block?: number]; create: [title: string] }>()
const query = defineModel<string>({ required: true })
const hits = ref<Hit[]>([])
const more = ref(false)
const error = ref('')
const loading = ref(false)
let generation = 0
async function search(append = false) {
  const request = ++generation
  loading.value = true
  error.value = ''
  try {
    const result = await invoke<{ hits: Hit[]; more: boolean }>('search_notes', {
      query: query.value.trim(), scope: query.value.trim() ? 'all' : 'page',
      offset: append ? hits.value.length : 0,
    })
    if (request !== generation) return
    hits.value = append ? hits.value.concat(result.hits) : result.hits
    more.value = result.more
  } catch (e) {
    if (request === generation) error.value = String(e)
  } finally {
    if (request === generation) loading.value = false
  }
}
watch(query, (_, __, clean) => {
  generation++
  hits.value = []
  more.value = false
  loading.value = true
  const timer = setTimeout(search, 180)
  clean(() => clearTimeout(timer))
}, { immediate: true })
</script>

<template>
  <h1>查找</h1>
  <input type="search" v-model="query" aria-label="查找页面或正文" placeholder="输入页面名或正文关键词" />
  <button v-if="query.trim() && !hits.some(h => h.block_id === null && h.title.toLowerCase() === query.trim().toLowerCase())"
    class="create" @click="$emit('create', query.trim())">＋ 新建页面「{{ query.trim() }}」</button>
  <h2>{{ query.trim() ? '搜索结果' : '全部页面' }}</h2>
  <button v-for="h in hits" :key="h.page_id + ':' + h.block_id" class="hit"
    @click="$emit('open', h.page_id, h.block_id ?? undefined)">
    <strong>{{ h.title }}</strong>
    <span v-if="h.snippet">{{ h.snippet }}</span>
  </button>
  <p v-if="loading">正在查找…</p>
  <button v-else-if="error" @click="search()">重试 · {{ error }}</button>
  <p v-else-if="!hits.length">没有匹配的内容</p>
  <button v-else-if="more" @click="search(true)">加载更多</button>
</template>

<style scoped>
input { width:100%; padding:14px; background:white; border:1px solid var(--line); border-radius:14px }
h2,p,span { color:var(--muted); font-size:14px }
h2 { margin-top:24px }
button { width:100%; color:var(--accent); overflow-wrap:anywhere }
.hit,.create { text-align:left; padding:14px 4px; border-bottom:1px solid var(--line) }
.hit { color:inherit }
span { display:block; margin-top:6px; line-height:1.6 }
</style>
