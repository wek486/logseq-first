<script setup lang="ts">
import { ref, watch } from 'vue'
import { imageUrl } from './images'

const props = defineProps<{ path: string; version?: number }>()
const src = ref('')
const missing = ref(false)
function load() {
  missing.value = false
  imageUrl(props.path).then(url => { src.value = url }).catch(() => { missing.value = true })
}
watch(() => [props.path, props.version], load, { immediate: true })
</script>

<template>
  <img v-if="src" class="note-image" :src="src" alt="笔记图片" loading="lazy" />
  <span v-else-if="missing" class="note-image missing">图片尚未同步到本机</span>
  <span v-else class="note-image loading" aria-hidden="true"></span>
</template>
