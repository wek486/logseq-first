<script setup lang="ts">
import { computed } from 'vue'
import { MarkdownContent, isLocalImage, parseBlockMarkdown } from '../command/block-markdown'
import { onlineVideoPage, videoPlatformLabel } from '../command/video/video-source'
import MobileImage from './MobileImage.vue'
import MobileVideo from './MobileVideo.vue'

/** 手机端一个块的阅读视图：与电脑端共用 Markdown 解析和安全渲染，图片视频换成手机组件。 */
const props = defineProps<{ id: number; content: string; version?: number; graph?: number }>()
const emit = defineEmits<{
  edit: []
  toggle: []
  page: [title: string]
  block: [id: number]
  link: [url: string]
}>()

const marker = computed(() => props.content.match(/^(TODO|DOING|DONE) /)?.[1])
const priority = computed(() => marker.value ? props.content.slice(marker.value.length + 1).match(/^\[#([ABC])\] /)?.[1] : undefined)
const body = computed(() => {
  if (!marker.value) return props.content
  const rest = props.content.slice(marker.value.length + 1)
  return priority.value ? rest.slice(5) : rest
})
const markdown = computed(() => parseBlockMarkdown(body.value, props.id, props.content.length - body.value.length))
const empty = computed(() => !body.value.trim())
</script>

<template>
  <div class="body" :class="{ done: marker === 'DONE' }" @click="emit('edit')">
    <input v-if="marker" type="checkbox" class="task-check" :class="{ doing: marker === 'DOING' }"
      :checked="marker === 'DONE'" :aria-label="marker === 'DONE' ? '重新打开任务' : '完成任务'"
      @click.stop.prevent="emit('toggle')" />
    <span v-if="marker === 'DOING'" class="marker">进行中</span>
    <span v-if="priority" class="marker">{{ priority }}</span>
    <span v-if="empty" class="placeholder">{{ marker ? '' : '开始输入…' }}</span>
    <MarkdownContent v-else :markdown="markdown" :open-page="title => emit('page', title)"
      :open-link="url => emit('link', url)" :open-block="id => emit('block', id)">
      <template #image="{ image }">
        <MobileImage v-if="isLocalImage(image.path)" :path="image.path" :version="version" />
        <button v-else type="button" class="inline-link" @click.stop="emit('link', image.path)">{{ image.alt || '网络图片' }}</button>
      </template>
      <template #video="{ video }">
        <!-- 视频控件的点按不进入编辑。 -->
        <span class="video-slot" @click.stop>
          <button v-if="video.online" type="button" class="inline-link"
            @click="emit('link', onlineVideoPage(video.online))">在浏览器打开{{ videoPlatformLabel(video.online.platform) }}</button>
          <MobileVideo v-else :path="video.path" :version="version" :graph="graph" />
        </span>
      </template>
    </MarkdownContent>
    <button type="button" class="visually-hidden" @click.stop="emit('edit')">编辑这一块</button>
  </div>
</template>
