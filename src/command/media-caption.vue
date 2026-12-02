<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import type { ImageAlignment } from './block-markdown'

const props = defineProps<{
  label: '图片' | '视频'
  addedAt?: string
  caption?: string
  align: ImageAlignment
  disabled: boolean
}>()
const emit = defineEmits<{ change: [text: string] }>()

const captionEditing = ref(false)
const captionDraft = ref('')
const captionInput = ref<HTMLTextAreaElement>()
const timeFormat = new Intl.DateTimeFormat('zh-CN', { dateStyle: 'medium', timeStyle: 'short' })
const addedLabel = computed(() => {
  const date = new Date(props.addedAt ?? '')
  return Number.isNaN(date.getTime()) ? undefined : timeFormat.format(date)
})
const visibleCaption = computed(() => props.caption ?? addedLabel.value ?? '')
watch([captionInput, captionDraft], () => {
  const field = captionInput.value
  if (!field) return
  field.style.height = '0'
  field.style.height = `${field.scrollHeight}px`
}, { flush: 'post' })
async function editCaption() {
  captionDraft.value = visibleCaption.value
  captionEditing.value = true
  await nextTick()
  captionInput.value?.focus()
}

function finishCaption(save: boolean) {
  if (!captionEditing.value) return
  captionEditing.value = false
  const text = captionDraft.value.trim() ? captionDraft.value : ''
  if (save && text !== visibleCaption.value) emit('change', text)
}

function captionKey(event: KeyboardEvent) {
  if (event.isComposing || event.keyCode === 229) return
  if (event.key !== 'Escape' && (event.key !== 'Enter' || event.shiftKey)) return
  event.preventDefault()
  event.stopPropagation()
  finishCaption(event.key === 'Enter')
}
defineExpose({ editCaption, visibleCaption })
</script>

<template>
  <span v-if="captionEditing || visibleCaption" class="picture-details" :class="{ 'caption-editing': captionEditing }" :data-align="align"
    @click.stop>
    <textarea v-if="captionEditing" ref="captionInput" v-model="captionDraft" class="picture-caption-input"
      :aria-label="`编辑${label}说明`" rows="1" @keydown="captionKey" @blur="finishCaption(true)"></textarea>
    <button v-else type="button" class="picture-caption" :title="`点击编辑${label}说明`" :disabled="disabled"
      @click="editCaption">
      <time v-if="caption === undefined && addedLabel" :datetime="addedAt">{{ addedLabel }}</time>
      <span v-else>{{ visibleCaption }}</span>
    </button>
  </span>
</template>

<style scoped>
.picture-details {
  margin-top: 3px;
  max-width: 100%;
  color: #99bbc3;
  font-size: .75rem;
  line-height: 1.35;
}
.picture-details.caption-editing { align-self: stretch; }
.picture-caption {
  display: block;
  padding: 0;
  background: transparent;
  text-align: start;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  cursor: text;
}
.picture-caption:hover { color: var(--text); }
.picture-caption-input {
  display: block;
  box-sizing: border-box;
  width: 100%;
  min-height: 1.45em;
  padding: 0;
  border: 0;
  outline: 0;
  background: transparent;
  color: var(--text);
  caret-color: var(--accent);
  font: inherit;
  font-size: 1rem;
  line-height: 1.45;
  overflow: hidden;
  resize: none;
}
.picture-details[data-align="center"] .picture-caption-input { text-align: center; }
.picture-details[data-align="right"] .picture-caption-input { text-align: right; }
.picture-caption { font: inherit; color: inherit; border: 0; }
.picture-caption:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
</style>
