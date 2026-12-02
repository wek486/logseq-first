<script setup lang="ts">
import { ref } from 'vue'
import { noteIcons, type PageDecor } from './note-decor'

const props = defineProps<{ decor: PageDecor; busy: boolean }>()
const emit = defineEmits<{ save: [decor: PageDecor] }>()
const picker = ref(false)
const editing = ref(false)
const fields = ref<PageDecor['properties']>([])

function editProperties() {
  editing.value = !editing.value
  if (editing.value) fields.value = props.decor.properties.length
    ? props.decor.properties.map(item => ({ ...item })) : [{ name: '', value: '' }]
}

function save() {
  const properties = fields.value.filter(item => item.name.trim()).map(item => ({ name: item.name.trim(), value: item.value }))
  emit('save', { ...props.decor, properties })
}
</script>

<template>
  <div class="page-properties">
    <div class="property-hotzone">
      <div class="property-tools property-heading-tools">
        <button type="button" :aria-expanded="picker" :disabled="busy" @click="picker = !picker">
          {{ decor.icon ? '更换图标' : '添加图标' }}
        </button>
        <button type="button" :aria-expanded="editing" :disabled="busy" @click="editProperties">设置属性</button>
      </div>
      <div v-if="picker" class="icon-list" aria-label="页面图标">
        <button v-for="icon in noteIcons" :key="icon" type="button"
          :disabled="busy" @click="emit('save', { ...decor, icon }); picker = false">{{ icon }}</button>
        <button v-if="decor.icon" type="button" :disabled="busy" @click="emit('save', { ...decor, icon: '' }); picker = false">移除</button>
      </div>
      <slot />
    </div>
    <form v-if="editing" class="property-editor" aria-label="编辑页面属性" @submit.prevent="save">
      <div v-for="(item, index) in fields" :key="index" class="property-row">
        <input v-model="item.name" aria-label="属性名称" placeholder="属性名称" :disabled="busy" />
        <input v-model="item.value" aria-label="属性值" placeholder="属性值" :disabled="busy" />
        <button type="button" :disabled="busy" @click="fields.splice(index, 1)">移除</button>
      </div>
      <div class="property-tools">
        <button type="button" :disabled="busy" @click="fields.push({ name: '', value: '' })">添加属性</button>
        <button type="submit" :disabled="busy">保存属性</button>
        <button type="button" :disabled="busy" @click="editing = false">收起</button>
      </div>
    </form>
    <dl v-else-if="decor.properties.length" class="property-list">
      <div v-for="item in decor.properties" :key="item.name"><dt>{{ item.name }}</dt><dd>{{ item.value }}</dd></div>
    </dl>
  </div>
</template>

<style scoped>
.page-properties { position: relative; }
.property-hotzone { display: grid; width: fit-content; max-width: 100%; }
.property-tools, .icon-list, .property-row { display: flex; flex-wrap: wrap; gap: 5px; align-items: center; }
.property-tools { margin-bottom: 5px; }
@media (hover: hover) {
  .property-heading-tools { opacity: 0; pointer-events: none; }
  .property-hotzone:hover > .property-heading-tools,
  .property-heading-tools:has(:focus-visible) { opacity: 1; pointer-events: auto; }
}
.icon-list { padding: 5px; margin-bottom: 7px; border: 1px solid var(--divider); border-radius: 6px; width: fit-content; }
button,input { font: inherit; color: inherit; border: 1px solid var(--divider); border-radius: 4px; background: var(--content-bg); padding: 3px 6px; }
.property-tools button { font-size: 12px; }
button { cursor: pointer; }
button:hover { background: var(--hover); }
.property-editor, .property-list { padding: 8px; margin: 0 0 12px; border-inline-start: 1px solid var(--divider); }
.property-row { margin-bottom: 5px; }
.property-row input { min-width: 90px; max-width: 100%; }
.property-list div { display: grid; grid-template-columns: minmax(85px, 25%) 1fr; gap: 5px; }
.property-list dd { margin: 0; }
</style>
