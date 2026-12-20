<script setup lang="ts">
import { ref, watch } from 'vue'
import { imageUrl } from './images'

const props = defineProps<{ path: string; version?: number }>()
const src = ref('')
const missing = ref(false)
const broken = ref(false)
function load() {
  missing.value = false
  broken.value = false
  imageUrl(props.path).then(url => { src.value = url }).catch(() => { missing.value = true })
}
watch(() => [props.path, props.version], load, { immediate: true })
</script>

<template>
  <span v-if="broken" class="note-image missing">图片已损坏或格式不受支持</span>
  <img v-else-if="src" class="note-image" :src="src" alt="笔记图片" loading="lazy" @error="broken = true" />
  <span v-else-if="missing" class="note-image missing">图片尚未同步到本机</span>
  <span v-else class="note-image loading" aria-hidden="true"></span>
</template>
