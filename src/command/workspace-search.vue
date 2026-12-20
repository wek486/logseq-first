<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { computed, nextTick, onMounted, ref, watch } from 'vue'

const labels = { all: '全部', page: '页面', block: '正文', task: '任务', card: '闪卡', video: '视频' }
type Scope = keyof typeof labels
interface Hit {
  page_id: number
  block_id: number | null
  title: string
  snippet: string | null
  kind: Scope
}
const emit = defineEmits<{
  close: []
  page: [id: number]
  block: [page: number, id: number]
  create: [title: string]
}>()
const input = ref<HTMLInputElement>()
const list = ref<HTMLElement>()
const query = ref('')
const term = computed(() => query.value.trim())
const scope = ref<Scope>('all')
const hits = ref<Hit[]>([])
const active = ref(0)
const more = ref(false)
const loading = ref(false)
const failure = ref('')
const canCreate = computed(() => term.value && (scope.value === 'all' || scope.value === 'page')
  && !hits.value.some(hit => hit.block_id === null && hit.title.toLowerCase() === term.value.toLowerCase()))

function focus() {
  input.value?.focus()
  input.value?.select()
}
defineExpose({ focus })
onMounted(focus)

let generation = 0
let pendingEnter: 'open' | 'create' | undefined
async function load(append = false) {
  const request = ++generation
  loading.value = true
  failure.value = ''
  try {
    const result = await invoke<{ hits: Hit[]; more: boolean }>('search_notes', {
      query: term.value, scope: scope.value, offset: append ? hits.value.length : 0,
    })
    if (request !== generation) return
    hits.value = append ? hits.value.concat(result.hits) : result.hits
    more.value = result.more
    if (pendingEnter) choose(pendingEnter === 'create')
  } catch (error) {
    if (request === generation) failure.value = String(error)
  } finally {
    if (request === generation) {
      pendingEnter = undefined
      loading.value = false
    }
  }
}

watch([term, scope], ([value, filter], _, cleanup) => {
  pendingEnter = undefined
  hits.value = []
  more.value = false
  failure.value = ''
  active.value = 0
  if (list.value) list.value.scrollTop = 0
  loading.value = !!value || filter === 'all' || filter === 'page'
  if (!loading.value) return
  const timer = setTimeout(() => void load(), value ? 160 : 0)
  cleanup(() => { clearTimeout(timer); generation++ })
}, { immediate: true })

function open(hit: Hit) {
  if (hit.block_id === null) emit('page', hit.page_id)
  else emit('block', hit.page_id, hit.block_id)
}

function choose(create: boolean) {
  const hit = hits.value[active.value]
  if (hit && !create) open(hit)
  else if (canCreate.value) emit('create', term.value)
}

async function keyboard(event: KeyboardEvent) {
  if (event.isComposing || !['ArrowDown', 'ArrowUp', 'Enter'].includes(event.key)) return
  event.preventDefault()
  if (event.key === 'Enter') {
    if (failure.value) return
    const create = event.ctrlKey || event.metaKey
    if (loading.value && !hits.value.length) pendingEnter = create ? 'create' : 'open'
    else choose(create)
    return
  }
  if (!hits.value.length) return
  const next = active.value + (event.key === 'ArrowDown' ? 1 : -1)
  if (next === hits.value.length && more.value) {
    if (loading.value) return
    const request = generation
    await load(true)
    if (generation !== request + 1 || failure.value) return
  }
  active.value = (next + hits.value.length) % hits.value.length
  await nextTick()
  list.value?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' })
}

const pattern = computed(() => term.value
  ? new RegExp('(' + term.value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + ')', 'giu')
  : null)
function parts(text: string) {
  return pattern.value ? text.split(pattern.value) : [text]
}
</script>

<template>
  <section class="search-panel" aria-label="全文搜索">
    <div class="bar">
      <input ref="input" v-model="query" type="text" placeholder="搜索页面标题或笔记正文" aria-label="全文搜索"
        role="combobox" aria-controls="search-hits" aria-expanded="true" autocomplete="off"
        :aria-activedescendant="hits.length ? 'hit-' + active : undefined" @keydown="keyboard" />
      <button type="button" @click="emit('close')">关闭</button>
    </div>
    <div class="filters" aria-label="搜索范围">
      <button v-for="(label, key) in labels" :key="key" type="button" :aria-pressed="scope === key"
        @click="scope = key; input?.focus()">{{ label }}</button>
    </div>
    <div ref="list" id="search-hits" role="listbox" aria-label="搜索结果">
      <button v-for="(hit, i) in hits" :id="'hit-' + i" :key="hit.block_id ?? 'p' + hit.page_id"
        role="option" :aria-selected="i === active" type="button" @click="open(hit)">
        <small>{{ labels[hit.kind] }}</small>
        <span>
          <span :class="{ source: hit.block_id !== null }"><template v-for="(part, j) in parts(hit.title)" :key="j"><mark v-if="j % 2">{{ part }}</mark><template v-else>{{ part }}</template></template></span>
          <span v-if="hit.snippet" class="excerpt"><template v-for="(part, j) in parts(hit.snippet)" :key="j"><mark v-if="j % 2">{{ part }}</mark><template v-else>{{ part }}</template></template></span>
        </span>
      </button>
    </div>
    <div class="footer">
      <span role="status">
        <template v-if="failure">搜索失败，{{ failure }}</template>
        <template v-else-if="loading">搜索中…</template>
        <template v-else-if="!hits.length">{{ term ? '没有匹配的结果' : '输入关键词开始搜索' }}</template>
        <template v-else>↑ ↓ 选择 · Enter 打开</template>
      </span>
      <button v-if="failure" @click="load(hits.length > 0)">重试</button>
      <button v-else-if="more" :disabled="loading" @click="load(true)">加载更多</button>
      <button v-if="canCreate && !loading && !failure" class="create" title="Ctrl + Enter"
        @click="emit('create', term)">创建「{{ term }}」</button>
    </div>
  </section>
</template>

<style scoped>
.search-panel { margin-bottom: 18px; padding: 12px; border: 1px solid var(--divider); border-radius: 9px; background: var(--left-bg); }
.bar, .filters, .footer { display: flex; gap: 5px; align-items: center; }
.filters, .footer { flex-wrap: wrap; margin-top: 8px; font-size: 13px; }
input, button { color: inherit; font: inherit; border-radius: 5px; }
input { flex: 1; min-width: 0; padding: 7px 10px; background: var(--content-bg); border: 1px solid var(--divider); }
button { cursor: pointer; background: transparent; border: 0; padding: 5px 9px; overflow-wrap: anywhere; }
button:hover, [aria-pressed=true], [aria-selected=true] { background: var(--hover); }
input:focus, button:focus-visible { outline: 2px solid var(--accent); }
[aria-pressed=true], small, .create { color: var(--accent); }
[role=listbox] { max-height: 42vh; overflow: auto; margin-top: 6px; }
[role=option] { display: grid; grid-template-columns: 3em minmax(0, 1fr); text-align: left; width: 100%; line-height: 1.5; padding: 8px; }
[aria-selected=true] { box-shadow: inset 3px 0 var(--accent); }
small, .source { font-size: 13px; }
.source, [role=status] { opacity: .8; }
.excerpt { display: block; }
mark { color: inherit; background: #f3b62b55; border-radius: 2px; }
.footer { border-top: 1px solid var(--divider); padding-top: 6px; overflow-wrap: anywhere; }
.create { margin-left: auto; max-width: 100%; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
</style>
