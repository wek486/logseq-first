<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { loadSettings, providerReady } from '../ai/ai-settings'
import { localDay } from '../journal-date'
import { anchorMarkup, formatTimestamp, parseTimestamp } from './timestamp'
import { batches, currentCue, decodeTrack, parseSubtitles, suggestions, type Mode, type Suggestion, type Track } from './subtitles'

const props = defineProps<{ graphId:number; videoId:number; blockId:number; seconds:number }>()
const emit = defineEmits<{ seek:[seconds:number]; note:[seconds:number,body:string]; changed:[]; settings:[]; caption:[value:string]; draft:[pending:boolean] }>()
const ids = { graphId:props.graphId, videoId:props.videoId }
const track = shallowRef<Track>()
const pending = shallowRef<Track>()
const expanded = ref(false)
const search = ref('')
const limit = ref(80)
const from = ref('')
const until = ref('')
const mode = ref<Mode>('both')
const settings = ref(loadSettings())
const provider = computed(() => settings.value.providers.find(p => p.id === settings.value.activeId))
const result = ref<Suggestion[]>([])
const selected = computed(() => result.value.filter(item => item.selected))
const running = ref(false)
const saving = ref(false)
const progress = ref('')
const error = ref('')
const input = ref<HTMLInputElement>()
const body = ref<HTMLElement>()
let cancelled = false, disposed = false, runId = ''
const cues = computed(() => track.value?.cues ?? [])
const live = computed(() => currentCue(cues.value,props.seconds*1000))
const filtered = computed(() => {
  const key = search.value.trim().toLowerCase()
  return key ? cues.value.filter(c=>c.text.toLowerCase().includes(key)) : cues.value
})
const range = computed(() => {
  const a = from.value.trim() ? parseTimestamp(from.value) : 0
  const b = until.value.trim() ? parseTimestamp(until.value) : Infinity
  if (a === undefined || b === undefined || b <= a) return []
  return cues.value.filter(c=>c.start>=a*1000 && c.start<b*1000)
})
const chunks = computed(() => {
  try { return batches(range.value,settings.value.maxChars) } catch { return [] }
})
const stamp = (ms:number) => formatTimestamp(ms/1000)
watch(search,()=>{limit.value=80; if(body.value) body.value.scrollTop=0})
watch(live,c=>emit('caption',c?.text ?? ''),{immediate:true})
watch(() => running.value || !!result.value.length || !!pending.value || saving.value, value => emit('draft',value))
onMounted(async()=>{
  try { track.value = await invoke<Track>('read_subtitles', ids) }
  catch(e){error.value=String(e)}
})
function stop() {
  cancelled=true
  if(runId) void invoke('ai_cancel',{runId}).catch(()=>{})
}
onBeforeUnmount(()=>{ disposed=true;stop();emit('caption','');emit('draft',false) })
async function choose(event:Event) {
  const el=event.target as HTMLInputElement, file=el.files?.[0]
  el.value=''
  if (!file || saving.value || running.value) return
  error.value=progress.value=''
  try {
    if (file.size>8*1024*1024) throw new Error('字幕文件不能大于 8 MB')
    const data={file:file.name,cues:parseSubtitles(decodeTrack(await file.arrayBuffer()))}
    if(disposed) return
    pending.value=data
    if (!track.value) await saveTrack()
  } catch(e){error.value=String(e)}
}
async function saveTrack(){
  if(!pending.value) return
  saving.value=true
  error.value=''
  try {
    await invoke('save_subtitles',{...ids,track:pending.value})
    track.value=pending.value
    pending.value=undefined
    expanded.value=true
    search.value=from.value=until.value=''
    limit.value=80
    progress.value='已导入 '+track.value.cues.length+' 条字幕'
  } catch(e){error.value=String(e)}
  finally{saving.value=false}
}
async function generate(){
  const config=loadSettings()
  const chosen=config.providers.find(p=>p.id===config.activeId)
  const previous=provider.value
  settings.value=config
  if(!providerReady(chosen)){error.value='请先配置 AI 模型';return}
  if(previous?.id!==chosen.id || previous.model!==chosen.model || previous.baseUrl!==chosen.baseUrl){
    error.value='模型设置已变化，请检查当前服务后再次点击生成';return
  }
  const groups=chunks.value
  if(!groups.length || running.value) return
  error.value=progress.value=''
  running.value=true
  cancelled=false
  try {
    const tag=config.privateTag.trim().replace(/^#/,'').toLowerCase()
    if(tag && range.value.some(c=>['#'+tag,'[['+tag+']]'].some(s=>c.text.toLowerCase().includes(s))))
      throw new Error('所选字幕包含私密标签，未发送')
    for(const [index,group] of groups.entries()){
      if(cancelled) break
      progress.value='正在处理第 '+(index+1)+' / '+groups.length+' 段'
      runId=crypto.randomUUID()
      const outcome=await invoke<{text:string;truncated:boolean}>('generate_study_items',{
        runId,provider:chosen,cues:group.map(c=>c.text),privateTag:config.privateTag,maxChars:config.maxChars,mode:mode.value
      })
      if(cancelled || disposed) break
      if(outcome.truncated) throw new Error('模型输出被截断，请缩小范围或提高输出上限')
      result.value.push(...suggestions(outcome.text,group,mode.value))
    }
    progress.value=cancelled?'已停止，已完成的条目保留在下方':result.value.length?'请核对原文，勾选要写入的条目':'该范围没有提炼出有效内容'
  } catch(e){error.value=cancelled?'已停止':String(e);progress.value=result.value.length?'仅保留了已完成的部分':''}
  finally{running.value=false;runId=''}
}
async function insert(){
  if(saving.value || !selected.value.length)return
  const items=selected.value.map(i=>({content:anchorMarkup({start:i.cue.start/1000})+i.text.trim(),answer:i.answer?.trim() ?? null}))
  saving.value=true
  error.value=''
  try{
    await invoke('insert_study_items',{...ids,blockId:props.blockId,day:localDay(),items})
    result.value=result.value.filter(i=>!i.selected)
    progress.value='已写入 '+items.length+' 条，闪卡已加入复习队列'
    emit('changed')
  }catch(e){error.value=String(e)}
  finally{saving.value=false}
}
</script>

<template>
  <section class="subtitles" aria-label="视频字幕">
    <div class="row">
      <button v-if="track" :aria-expanded="expanded" @click="expanded=!expanded; settings=loadSettings()">
        {{ expanded ? '收起字幕' : '字幕与 AI' }} · {{ cues.length }}
      </button>
      <button :disabled="running || saving || !!result.length" @click="input?.click()">{{ track ? '替换字幕' : '导入字幕' }}</button>
      <input ref="input" type="file" hidden accept=".srt,.vtt" aria-label="选择字幕文件" @change="choose" />
      <small>{{ track?.file || '支持 SRT、WebVTT' }}</small>
    </div>
    <div v-if="pending" class="row">
      将使用 {{ pending.file }}（{{ pending.cues.length }} 条）替换同一视频的字幕。
      <button :disabled="saving" @click="saveTrack">确认导入</button>
      <button :disabled="saving" @click="pending=undefined">取消</button>
    </div>
    <template v-if="expanded && track">
      <input v-model="search" class="wide" type="search" placeholder="搜索字幕，点击时间回看" aria-label="搜索字幕" />
      <div ref="body" class="lines">
        <div v-for="(cue,index) in filtered.slice(0,limit)" :key="index" class="cue" :class="{live:cue===live}">
          <button @click="emit('seek',cue.start/1000)">{{ stamp(cue.start) }}</button>
          <span>{{ cue.text }}</span>
          <button @click="emit('note',cue.start/1000,cue.text)">记笔记</button>
        </div>
        <small v-if="!filtered.length">没有匹配的字幕</small>
        <button v-if="filtered.length>limit" @click="limit+=100">显示更多</button>
      </div>
      <fieldset :disabled="running || saving || !!result.length" @focusin="settings=loadSettings()">
        <legend>AI 提炼</legend>
        <div class="row">
          <select v-model="mode" aria-label="生成类型">
            <option value="both">知识点和闪卡</option><option value="points">仅知识点</option><option value="cards">仅闪卡</option>
          </select>
          <input v-model="from" aria-label="起始时间" placeholder="00:00" /> 至
          <input v-model="until" aria-label="结束时间" placeholder="片尾" />
          <button @click="emit('settings')">AI 设置</button>
        </div>
        <p v-if="!providerReady(provider)">请先在 AI 设置里选择服务并填写模型。</p>
        <p v-else-if="!chunks.length">时间范围无效、没有字幕或单条字幕过长。</p>
        <p v-else>点击生成会将时间范围内的 {{ range.length }} 条字幕分 {{ chunks.length }} 次发送给 {{ provider.name }}（{{ provider.model }}），可能产生费用。搜索框只筛选字幕列表。</p>
        <button :disabled="!providerReady(provider) || !chunks.length || !!pending" @click="generate">生成并预览</button>
      </fieldset>
    </template>
    <p v-if="error" role="alert">{{ error }}</p>
    <p v-if="progress" role="status">{{ progress }} <button v-if="running" @click="stop">停止</button></p>
    <template v-if="result.length && !running">
      <div class="row">
        <button :disabled="saving" @click="result.forEach(i=>i.selected=true)">全选</button>
        <button :disabled="saving" @click="result.forEach(i=>i.selected=false)">全不选</button>
        <button :disabled="saving" @click="result=[];progress=error=''">清空预览</button>
      </div>
      <div class="drafts">
        <div v-for="(item,i) in result" :key="i" class="draft">
          <label><input v-model="item.selected" type="checkbox" :disabled="saving" /> {{ item.answer===undefined?'知识点':'闪卡' }}</label>
          <button @click="emit('seek',item.cue.start/1000)">{{ stamp(item.cue.start) }}</button>
          <small>{{ item.cue.text }}</small>
          <textarea v-model="item.text" :disabled="saving" rows="2" :aria-label="item.answer===undefined?'知识点':'问题'"></textarea>
          <textarea v-if="item.answer!==undefined" v-model="item.answer" :disabled="saving" rows="2" aria-label="闪卡答案"></textarea>
        </div>
      </div>
      <button :disabled="saving || !selected.length || selected.length>500 || selected.some(i=>!i.text.trim() || i.answer?.trim()==='')" @click="insert">写入所选 {{ selected.length }} 条</button>
      <small v-if="selected.length>500">每次最多写入 500 条</small>
    </template>
  </section>
</template>

<style scoped>
.subtitles { margin-top: 18px; padding: 12px 0; border-block: 1px solid var(--divider); }
.row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
input,button,select,textarea { color: inherit; font: inherit; background: var(--content-bg); border: 1px solid var(--divider); border-radius: 5px; padding: 5px 8px; }
button { cursor: pointer; }
button:hover,.live { background: var(--hover); }
button:disabled { opacity: .55; cursor: default; }
small, p { font-size: 13px; }
.wide,textarea { width: 100%; box-sizing: border-box; margin-top: 8px; }
.lines,.drafts { max-height: 32vh; overflow: auto; margin-block: 8px; }
.cue { display: grid; grid-template-columns: auto minmax(0,1fr) auto; gap: 8px; align-items: baseline; padding: 4px; }
.cue button { font-size: 13px; background: transparent; border-color: transparent; }
.cue button:hover { text-decoration: underline; }
fieldset { min-width: 0; padding: 8px 0 0; margin: 14px 0 0; border: 0; }
fieldset input { width: 70px; }
legend { font-weight: 600; }
.draft { padding: 8px; background:var(--left-bg); margin-bottom: 8px; }
.draft small { display: block; margin-top: 6px; }
[role=alert] { color: var(--error-text,#ffc0ad); }
</style>
