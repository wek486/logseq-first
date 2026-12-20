// AI 梳理的设置：模型提供方列表、私密标签、字数上限。API Key 不在这里，存在系统凭据管理器。

export type ProviderKind = 'anthropic' | 'openai'
export type AiMode = 'outline' | 'summary' | 'cards' | 'chapters' | 'ask'

export type AiProvider = {
  id: string
  name: string
  kind: ProviderKind
  baseUrl: string
  model: string
  effort?: string
  maxTokens?: number
  /** 每百万输入 token 的价格（美元），可不填。 */
  inputPrice?: number
  /** 每百万输出 token 的价格（美元），可不填。 */
  outputPrice?: number
}

export type AiSettings = {
  providers: AiProvider[]
  activeId: string
  privateTag: string
  maxChars: number
}

export const aiSettingsKey = 'logseq-first.ai-settings'

export const modes: { id: AiMode; label: string }[] = [
  { id: 'outline', label: '大纲' },
  { id: 'summary', label: '要点总结' },
  { id: 'cards', label: '知识点闪卡' },
  { id: 'chapters', label: '视频章节' },
  { id: 'ask', label: '提问' },
]

/** Claude 可选模型和官方价格（美元 / 百万 token）。 */
export const claudeModels = [
  { id: 'claude-opus-5-5', label: 'Claude Opus 5.5', input: 4, output: 20 },
  { id: 'claude-sonnet-5-5', label: 'Claude Sonnet 5.5', input: 2, output: 10 },
  { id: 'claude-haiku-5-5', label: 'Claude Haiku 5.5', input: 0.1, output: 0.5 },
]

export const presets: AiProvider[] = [
  { id: 'claude', name: 'Claude', kind: 'anthropic', baseUrl: 'https://api.anthropic.com', model: 'claude-opus-5-5',
    effort: 'low', inputPrice: 4, outputPrice: 20 },
  { id: 'gpt', name: 'GPT', kind: 'openai', baseUrl: 'https://api.openai.com/v1', model: '' },
  { id: 'deepseek', name: 'DeepSeek', kind: 'openai', baseUrl: 'https://api.deepseek.com', model: 'deepseek-flash' },
  { id: 'qwen', name: '通义千问', kind: 'openai', baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1', model: '' },
]

export const modelHints: Record<string, string> = {
  claude: '例如 claude-opus-5-5',
  gpt: '填写你的账号能用的模型名',
  deepseek: 'deepseek-flash 或 deepseek-v4-pro',
  qwen: '填写百炼控制台里的模型名；国际站地址换成 dashscope-intl',
}

export const defaultSettings = (): AiSettings => ({
  providers: presets.map(provider => ({ ...provider })),
  activeId: 'claude',
  privateTag: '私密',
  maxChars: 60000,
})

const idPattern = /^[A-Za-z0-9_-]{1,64}$/

function readProvider(value: unknown): AiProvider | undefined {
  if (!value || typeof value !== 'object') return
  const item = value as Record<string, unknown>
  const text = (key: string) => typeof item[key] === 'string' ? (item[key] as string).trim() : ''
  const number = (key: string) => typeof item[key] === 'number' && Number.isFinite(item[key]) && (item[key] as number) >= 0
    ? item[key] as number : undefined
  const id = text('id')
  const kind = text('kind')
  if (!idPattern.test(id) || (kind !== 'anthropic' && kind !== 'openai')) return
  return {
    id, kind, name: text('name') || id, baseUrl: text('baseUrl'), model: text('model'),
    effort: text('effort') || undefined, maxTokens: number('maxTokens'),
    inputPrice: number('inputPrice'), outputPrice: number('outputPrice'),
  }
}

/** 读取设置。缺少的预置提供方会补回来，坏数据退回默认值。 */
export function parseSettings(raw: string | null): AiSettings {
  const settings = defaultSettings()
  if (!raw) return settings
  let data: unknown
  try { data = JSON.parse(raw) } catch { return settings }
  if (!data || typeof data !== 'object') return settings
  const value = data as Record<string, unknown>
  const saved = Array.isArray(value.providers) ? value.providers.map(readProvider).filter(item => item !== undefined) : []
  const ids = new Set<string>()
  const providers: AiProvider[] = []
  for (const provider of [...saved, ...settings.providers]) {
    if (ids.has(provider.id)) continue
    ids.add(provider.id)
    providers.push(provider)
  }
  settings.providers = providers
  if (typeof value.activeId === 'string' && ids.has(value.activeId)) settings.activeId = value.activeId
  if (typeof value.privateTag === 'string') settings.privateTag = value.privateTag.trim().replace(/^#/, '')
  if (typeof value.maxChars === 'number' && Number.isInteger(value.maxChars) && value.maxChars >= 1000)
    settings.maxChars = Math.min(value.maxChars, 400000)
  return settings
}

export function loadSettings(): AiSettings {
  return parseSettings(localStorage.getItem(aiSettingsKey))
}

export function saveSettings(settings: AiSettings) {
  localStorage.setItem(aiSettingsKey, JSON.stringify(settings))
}

export function newProviderId(existing: string[]): string {
  let index = 1
  while (existing.includes('custom-' + index)) index += 1
  return 'custom-' + index
}

/** 粗略估计 token：中日韩字符约 1 个 token，其他约 4 个字符 1 个 token，再加提示词开销。 */
export function estimateTokens(text: string): number {
  let cjk = 0
  for (const char of text) if (/[\u3000-\u9fff\uac00-\ud7af\uff00-\uffef]/.test(char)) cjk += 1
  const other = [...text].length - cjk
  return Math.ceil(cjk + other / 4) + 600
}

export function estimateCost(provider: AiProvider | undefined, inputTokens: number, outputTokens: number): number | undefined {
  if (provider?.inputPrice === undefined || provider.outputPrice === undefined) return
  return (inputTokens * provider.inputPrice + outputTokens * provider.outputPrice) / 1_000_000
}

export function formatCost(cost: number | undefined): string {
  if (cost === undefined) return ''
  if (cost < 0.01) return '不到 $0.01'
  return '约 $' + cost.toFixed(cost < 1 ? 2 : 1)
}

/** 写回时父块的标题，例如「AI 梳理 · 大纲 · 2026-12-18」。 */
export function resultTitle(mode: AiMode, day: string, source?: string): string {
  const label = modes.find(item => item.id === mode)?.label ?? '梳理'
  return source ? `来源：[[${source}]] · ${label} · ${day}` : `AI 梳理 · ${label} · ${day}`
}

export function providerReady(provider: AiProvider | undefined): provider is AiProvider {
  return Boolean(provider && provider.model.trim() && provider.baseUrl.trim())
}
