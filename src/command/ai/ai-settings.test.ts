import { describe, expect, it } from 'vitest'
import { estimateCost, estimateTokens, formatCost, newProviderId, parseSettings, resultTitle } from './ai-settings'

describe('AI 设置', () => {
  it('坏数据退回默认值，并补回预置提供方', () => {
    expect(parseSettings('not json').activeId).toBe('claude')
    const settings = parseSettings(JSON.stringify({
      providers: [
        { id: 'deepseek', name: 'DS', kind: 'openai', baseUrl: 'https://api.deepseek.com', model: 'deepseek-v4-pro', inputPrice: 1 },
        { id: 'bad id', kind: 'openai' },
        { id: 'custom-1', kind: 'other' },
        { id: 'local', kind: 'openai', baseUrl: 'http://localhost:11434/v1', model: 'qwen', maxTokens: -1 },
      ],
      activeId: 'local', privateTag: '#秘密', maxChars: 10,
    }))
    expect(settings.providers.map(item => item.id)).toEqual(['deepseek', 'local', 'claude', 'gpt', 'qwen'])
    expect(settings.providers[0]).toMatchObject({ name: 'DS', model: 'deepseek-v4-pro', inputPrice: 1 })
    expect(settings.providers[1].maxTokens).toBeUndefined()
    expect(settings.activeId).toBe('local')
    expect(settings.privateTag).toBe('秘密')
    expect(settings.maxChars).toBe(60000)
  })

  it('估算 token 和费用', () => {
    expect(estimateTokens('你好世界')).toBe(604)
    expect(estimateTokens('abcdefgh')).toBe(602)
    expect(estimateCost({ id: 'c', name: 'C', kind: 'anthropic', baseUrl: '', model: '', inputPrice: 4, outputPrice: 20 }, 1_000_000, 100_000)).toBe(6)
    expect(estimateCost({ id: 'c', name: 'C', kind: 'openai', baseUrl: '', model: '' }, 1, 1)).toBeUndefined()
    expect(formatCost(0.001)).toBe('不到 $0.01')
    expect(formatCost(0.123)).toBe('约 $0.12')
  })

  it('生成父块标题和新提供方 id', () => {
    expect(resultTitle('outline', '2026-12-18')).toBe('AI 梳理 · 大纲 · 2026-12-18')
    expect(resultTitle('cards', '2026-12-18', 'Rust')).toBe('来源：[[Rust]] · 知识点闪卡 · 2026-12-18')
    expect(resultTitle('chapters', '2026-12-19')).toBe('AI 梳理 · 视频章节 · 2026-12-19')
    expect(newProviderId(['custom-1', 'custom-2'])).toBe('custom-3')
  })
})
