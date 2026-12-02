<script lang="ts">
const graphPositions = new Map<number | undefined, Map<number, [number, number]>>()
</script>

<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { forceCenter, forceCollide, forceLink, forceManyBody, forceSimulation, type Simulation, type SimulationNodeDatum } from 'd3-force'
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { formatJournalTitle } from './journal-date'

type Node = SimulationNodeDatum & { id: number; title: string; journal_day: string | null; degree: number }
type RawEdge = { source: number; target: number; weight: number }
type Edge = { source: Node; target: Node; weight: number }
type Graph = { nodes: Node[]; edges: RawEdge[] }
const props = defineProps<{ root?: number }>()
const emit = defineEmits<{ open: [id: number]; exit: [] }>()
const showJournals = ref(false)
const showOrphans = ref(false)
const depth = ref(1)
const search = ref('')
const field = ref<HTMLInputElement>()
const canvas = ref<HTMLCanvasElement>()
const error = ref('')
const loading = ref(true)
const count = ref(0)
const records = ref<Node[]>([])
const title = (node: Node) => node.journal_day ? formatJournalTitle(node.journal_day) : node.title
const matches = computed(() => search.value.trim()
  ? records.value.filter(node => title(node).toLowerCase().includes(search.value.trim().toLowerCase())).slice(0, 8) : [])
const radius = (node: Node) => Math.min(14, 5 + Math.sqrt(node.degree) * 2)
let nodes: Node[] = []
let edges: Edge[] = []
let simulation: Simulation<Node, Edge> | undefined
let observer: ResizeObserver | undefined
let request = 0
let width = 0, height = 0, ratio = 1
let scale = 1, offsetX = 0, offsetY = 0
let hover: Node | undefined
let focused: Node | undefined
let focusTimer: ReturnType<typeof setTimeout> | undefined
let drag: { node?: Node; x: number; y: number; moved: boolean } | undefined
const adjacency = new Map<number, Set<number>>()
let layoutRoot = props.root

function rememberLayout() {
  if (!nodes.length) return
  graphPositions.set(layoutRoot, new Map(nodes.map(node => [node.id, [node.x!, node.y!]])))
}

function draw() {
  const ctx = canvas.value?.getContext('2d')
  if (!ctx) return
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0)
  ctx.clearRect(0, 0, width, height)
  ctx.translate(width / 2 + offsetX, height / 2 + offsetY)
  ctx.scale(scale, scale)
  const active = hover ?? focused
  for (const edge of edges) {
    ctx.globalAlpha = !active || edge.source === active || edge.target === active ? 1 : .16
    ctx.strokeStyle = '#50747e'
    ctx.lineWidth = Math.min(3, .8 + Math.log2(edge.weight)) / scale
    ctx.beginPath()
    ctx.moveTo(edge.source.x!, edge.source.y!)
    ctx.lineTo(edge.target.x!, edge.target.y!)
    ctx.stroke()
  }
  ctx.font = `${12 / scale}px system-ui`
  for (const node of nodes) {
    ctx.globalAlpha = !active || node === active || adjacency.get(active.id)?.has(node.id) ? 1 : .17
    ctx.fillStyle = node.id === props.root || node === active ? '#f4cf9e' : node.journal_day ? '#9eb5e4' : '#8ad0d7'
    ctx.beginPath()
    ctx.arc(node.x!, node.y!, radius(node), 0, Math.PI * 2)
    ctx.fill()
    if (node === active || node.id === props.root || scale > 1.35 || nodes.length <= 14 || node.degree >= 8) {
      ctx.fillStyle = '#deeff0'
      ctx.fillText(title(node), node.x! + radius(node) + 5 / scale, node.y! + 4 / scale)
    }
  }
}

function resize() {
  if (!canvas.value) return
  width = canvas.value.clientWidth
  height = canvas.value.clientHeight
  ratio = window.devicePixelRatio || 1
  canvas.value.width = Math.max(1, Math.round(width * ratio))
  canvas.value.height = Math.max(1, Math.round(height * ratio))
  draw()
}

async function load() {
  const version = ++request
  loading.value = true
  error.value = ''
  try {
    const graph = await invoke<Graph>('get_graph', {
      includeJournals: Boolean(props.root) || showJournals.value, includeOrphans: Boolean(props.root) || showOrphans.value,
    })
    if (version !== request) return
    simulation?.stop()
    rememberLayout()
    layoutRoot = props.root
    const positions = graphPositions.get(layoutRoot)
    let seen: Set<number> | undefined
    if (props.root !== undefined) {
      const all = new Map<number, Set<number>>()
      for (const e of graph.edges) {
        if (!all.has(e.source)) all.set(e.source, new Set())
        if (!all.has(e.target)) all.set(e.target, new Set())
        all.get(e.source)!.add(e.target)
        all.get(e.target)!.add(e.source)
      }
      seen = new Set([props.root])
      let frontier = [props.root]
      for (let layer = 0; layer < depth.value; layer++) {
        const next: number[] = []
        for (const id of frontier) for (const neighbor of all.get(id) ?? []) {
          if (!seen.has(neighbor)) { seen.add(neighbor); next.push(neighbor) }
        }
        frontier = next
      }
    }
    nodes = graph.nodes.filter(node => !seen || seen.has(node.id))
    const byId = new Map(nodes.map(node => [node.id, node]))
    adjacency.clear()
    edges = []
    for (const edge of graph.edges) {
      const source = byId.get(edge.source), target = byId.get(edge.target)
      if (!source || !target) continue
      edges.push({ source, target, weight: edge.weight })
      if (!adjacency.has(source.id)) adjacency.set(source.id, new Set())
      if (!adjacency.has(target.id)) adjacency.set(target.id, new Set())
      adjacency.get(source.id)!.add(target.id)
      adjacency.get(target.id)!.add(source.id)
    }
    for (const node of nodes) {
      if (seen) node.degree = adjacency.get(node.id)?.size ?? 0
      const position = positions?.get(node.id)
      if (position) [node.x, node.y] = position
    }
    records.value = nodes.map(node => ({ ...node }))
    count.value = nodes.length
    hover = focused = undefined
    simulation = forceSimulation<Node, Edge>(nodes)
      .force('link', forceLink<Node, Edge>(edges).distance(props.root ? 48 : 85))
      .force('charge', forceManyBody().strength(props.root ? -80 : -170))
      .force('center', forceCenter(0, 0))
      .force('collision', forceCollide<Node>(node => radius(node) + 5))
      .on('tick', draw)
    draw()
  } catch (cause) {
    if (version === request) error.value = String(cause)
  } finally {
    if (version === request) loading.value = false
  }
}

function point(x: number, y: number) {
  const box = canvas.value!.getBoundingClientRect()
  return [(x - box.left - width / 2 - offsetX) / scale, (y - box.top - height / 2 - offsetY) / scale]
}
function hit(event: PointerEvent) {
  const [x, y] = point(event.clientX, event.clientY)
  return nodes.find(node => Math.hypot(node.x! - x, node.y! - y) <= radius(node) + 3 / scale)
}
function down(event: PointerEvent) {
  if (event.button !== 0) return
  canvas.value?.setPointerCapture(event.pointerId)
  drag = { node: hit(event), x: event.clientX, y: event.clientY, moved: false }
}
function move(event: PointerEvent) {
  if (drag) {
    const dx = event.clientX - drag.x, dy = event.clientY - drag.y
    if (!drag.moved && Math.hypot(dx, dy) < 4) return
    drag.moved = true
    if (drag.node) {
      const [x, y] = point(event.clientX, event.clientY)
      drag.node.fx = x
      drag.node.fy = y
      simulation?.alphaTarget(.2).restart()
    } else { offsetX += dx; offsetY += dy }
    drag.x = event.clientX
    drag.y = event.clientY
  } else hover = hit(event)
  draw()
}
function end(activate = false) {
  if (drag?.node) {
    drag.node.fx = null
    drag.node.fy = null
    simulation?.alphaTarget(0)
    if (activate && !drag.moved) emit('open', drag.node.id)
  }
  drag = undefined
}
function zoom(event: WheelEvent) {
  const old = scale
  const [x, y] = point(event.clientX, event.clientY)
  scale = Math.min(5, Math.max(.25, old * Math.exp(-event.deltaY * .0014)))
  offsetX += x * (old - scale)
  offsetY += y * (old - scale)
  draw()
}
function locate(id: number) {
  focused = nodes.find(node => node.id === id)
  if (!focused) return
  offsetX = -focused.x! * scale
  offsetY = -focused.y! * scale
  clearTimeout(focusTimer)
  focusTimer = setTimeout(() => { focused = undefined; draw() }, 1600)
  draw()
}
function shortcuts(event: KeyboardEvent) {
  if (props.root !== undefined || event.defaultPrevented || document.querySelector('dialog:modal')) return
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'f') {
    event.preventDefault()
    field.value?.focus()
  } else if (event.key === 'Escape') emit('exit')
}
watch([() => props.root, depth, showJournals, showOrphans], () => void load())
onMounted(() => {
  observer = new ResizeObserver(resize)
  if (canvas.value) observer.observe(canvas.value)
  document.addEventListener('keydown', shortcuts)
  void load()
})
onUnmounted(() => {
  request++
  simulation?.stop()
  rememberLayout()
  observer?.disconnect()
  clearTimeout(focusTimer)
  document.removeEventListener('keydown', shortcuts)
})
</script>

<template>
  <section class="graph-view" :class="{ local: root !== undefined }" :aria-label="root === undefined ? '全局图谱' : '局部图谱'">
    <h1 v-if="root === undefined">图谱视角</h1>
    <div class="graph-tools">
      <template v-if="root === undefined">
        <label><input v-model="showJournals" type="checkbox" /> 日志页</label>
        <label><input v-model="showOrphans" type="checkbox" /> 孤立页面</label>
      </template>
      <label v-else>连接层数 <select v-model.number="depth"><option :value="1">1 层</option><option :value="2">2 层</option></select></label>
      <input ref="field" v-model="search" type="search" placeholder="查找节点" aria-label="查找节点"
        @keydown.enter.prevent="matches[0] && locate(matches[0].id)" />
      <button type="button" @click="scale = 1; offsetX = 0; offsetY = 0; draw()">重置视角</button>
    </div>
    <ul v-if="search.trim()" class="graph-matches">
      <li v-for="node in matches" :key="node.id"><button type="button" @click="locate(node.id)">{{ title(node) }}</button>
        <button type="button" @click="emit('open', node.id)">打开</button></li>
      <li v-if="!matches.length">没有匹配的节点</li>
    </ul>
    <div class="graph-canvas">
      <canvas ref="canvas" aria-label="页面关系图" @pointerdown="down" @pointermove="move"
        @pointerleave="hover = undefined; draw()" @pointerup="end(true)" @lostpointercapture="end()"
        @pointercancel="end()" @wheel.prevent="zoom" />
      <p v-if="error" role="alert">{{ error }}</p>
      <p v-else-if="loading" role="status">正在读取图谱…</p>
      <p v-else-if="!count">暂无可显示的页面。可以打开筛选项，或在笔记里添加页面链接。</p>
    </div>
  </section>
</template>

<style scoped>
.graph-view { color: #cce5e8; }
.graph-view:not(.local) { display: flex; flex: 1; flex-direction: column; min-height: 0; }
.graph-view:not(.local) > :is(h1, .graph-tools, .graph-matches) { margin-inline: clamp(12px, 2vw, 24px); }
.local { margin: 12px; font-size: 13px; }
h1 { margin: 0 0 16px; font-size: 27px; color: #edf7f8; }
.graph-tools { display: flex; align-items: center; flex-wrap: wrap; gap: 8px 14px; margin-bottom: 10px; }
button, input, select { color: inherit; font: inherit; }
button, select, input[type="search"] { background: #10343d; border: 1px solid #31545d; border-radius: 5px; padding: 4px 7px; }
button { cursor: pointer; }
button:hover { background: #23505b; }
.graph-tools input[type="search"] { width: min(150px, 100%); }
.graph-tools input::placeholder { color: #a9cbd1; }
.graph-matches { display: flex; flex-wrap: wrap; gap: 4px; padding: 0; list-style: none; }
.graph-matches li { display: flex; gap: 2px; }
.graph-canvas { position: relative; border: 1px solid #31545d; border-radius: 6px; background: #0a2530; }
.graph-view:not(.local) .graph-canvas {
  flex: 1;
  min-height: 100px;
  border-width: 1px 0 0;
  border-radius: 0;
}
canvas { display: block; width: 100%; touch-action: none; cursor: grab; }
.graph-view:not(.local) canvas { position: absolute; inset: 0; height: 100%; }
canvas:active { cursor: grabbing; }
.local canvas { height: clamp(300px, calc(100vh - 200px), 840px); }
.graph-canvas p { position: absolute; inset: 15% 12px auto; text-align: center; pointer-events: none; }
</style>
