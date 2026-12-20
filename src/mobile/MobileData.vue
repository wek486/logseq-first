<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import RecoveryPanel from '../command/recovery-panel.vue'

type Graphs = { active_id: number; graphs: { id: number; name: string }[] }
const emit = defineEmits<{ busy: [value: boolean] }>()
const list = ref<Graphs>()
const active = computed(() => list.value?.graphs.find(g => g.id === list.value?.active_id))
const selected = ref(0)
const busy = ref(false)
const error = ref('')
const switching = ref(false)
function lock(value: boolean) {
  busy.value = value || switching.value
  emit('busy', busy.value)
}
async function load() {
  error.value = ''
  lock(true)
  try {
    list.value = await invoke<Graphs>('list_workspace_graphs')
    selected.value = list.value.active_id
  } catch (e) { error.value = String(e) }
  finally { lock(false) }
}
async function activate(id: number) {
  switching.value = true
  lock(true)
  try {
    await invoke('switch_workspace_graph', { id })
    window.location.reload()
  } catch (e) {
    switching.value = false
    await load()
    error.value = '切换失败，请重新选择图谱。' + String(e)
  }
}
onMounted(load)
</script>

<template>
  <div class="data">
    <h1>数据管理</h1>
    <p v-if="error" role="alert">{{ error }} <button @click="load">重试</button></p>
    <p v-if="switching" role="status">正在切换图谱…</p>
    <template v-else-if="active">
      <div class="graphs">
        <label for="graph">图谱</label>
        <select id="graph" v-model="selected" :disabled="busy">
          <option v-for="g in list?.graphs" :key="g.id" :value="g.id">{{ g.name }}{{ g.id === active.id ? '（当前）' : '' }}</option>
        </select>
        <button :disabled="busy || active.id === selected" @click="activate(selected)">切换</button>
      </div>
      <RecoveryPanel mobile :key="active.id" :graph-id="active.id" :graph-name="active.name"
        @busy="lock" @switch="activate" />
    </template>
  </div>
</template>

<style scoped>
.data {
  --divider:var(--line); --hover:#e8f4ef; --content-bg:white; --left-bg:#f1f6f3; --error-text:#a93224;
}
.graphs { display:flex; gap:10px; align-items:center; margin-bottom:18px }
select { flex:1 }
.data :deep(:is(button,select,input,textarea)) { padding:9px 11px; background:white; border:1px solid var(--line); border-radius:12px; min-height:44px; font:inherit }
.data :deep(.primary) { background:var(--accent); border-color:var(--accent); color:white }
.data :deep([aria-pressed=true]) { background:var(--hover); color:var(--accent); border-color:var(--accent) }
.data :deep(section) { font-size:15px }
.data :deep(.entries) { max-height:none }
.data :deep(.modes) { display:grid; grid-template-columns:repeat(3, minmax(0,1fr)); gap:5px }
.data :deep(.modes button) { padding-inline:2px }
.data :deep(section > :is([role=status],[role=alert])) { position:sticky; bottom:0; padding:10px; background:var(--left-bg); border-radius:10px }
.data :deep(.entry) { padding:14px 0 }
.data :deep([role=alert]) { color:var(--error-text) }
</style>
