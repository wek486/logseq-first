import { describe, expect, it } from 'vitest'
import { completeLink, cycleHeading, cycleTask, linkQuery, pageLink, toggleWrap, type Edit } from './format'

/** 用 | 标出光标，用 [ ] 标出选区，便于读写用例。 */
function at(source: string): Edit {
  const open = source.indexOf('[')
  if (open >= 0 && source.includes(']', open) && !source.startsWith('[[', open)) {
    const close = source.indexOf(']', open)
    return { text: source.slice(0, open) + source.slice(open + 1, close) + source.slice(close + 1), start: open, end: close - 1 }
  }
  const cursor = source.indexOf('|')
  return { text: source.replace('|', ''), start: cursor, end: cursor }
}
function show({ text, start, end }: Edit) {
  return start === end ? text.slice(0, start) + '|' + text.slice(start) : text.slice(0, start) + '<' + text.slice(start, end) + '>' + text.slice(end)
}

describe('mobile formatting', () => {
  it('cycles the task marker at the start of the block', () => {
    let edit = at('买菜|')
    const seen = []
    for (let i = 0; i < 4; i++) {
      edit = cycleTask(edit)
      seen.push(show(edit))
    }
    expect(seen).toEqual(['TODO 买菜|', 'DOING 买菜|', 'DONE 买菜|', '买菜|'])
  })

  it('cycles heading levels on the cursor line and keeps the task marker first', () => {
    expect(show(cycleHeading(at('标题|')))).toBe('# 标题|')
    expect(show(cycleHeading(at('# 标题|')))).toBe('## 标题|')
    expect(show(cycleHeading(at('### 标题|')))).toBe('标题|')
    expect(show(cycleHeading(at('TODO 写|报告')))).toBe('TODO # 写|报告')
    expect(show(cycleHeading(at('第一行\n第二|行')))).toBe('第一行\n# 第二|行')
    expect(show(cycleHeading(at('TODO 第一行\nTODO 第|二行')))).toBe('TODO 第一行\n# TODO 第|二行')
  })

  it('wraps, unwraps and toggles emphasis without confusing bold and italic', () => {
    expect(show(toggleWrap(at('很[重要]的事'), '**'))).toBe('很**<重要>**的事')
    expect(show(toggleWrap(at('很**[重要]**的事'), '**'))).toBe('很<重要>的事')
    expect(show(toggleWrap(at('很[**重要**]的事'), '**'))).toBe('很<重要>的事')
    expect(show(toggleWrap(at('很**[重要]**的事'), '*'))).toBe('很***<重要>***的事')
    expect(show(toggleWrap(at('很***[重要]***的事'), '*'))).toBe('很**<重要>**的事')
    expect(show(toggleWrap(at('很*[重要]*的事'), '*'))).toBe('很<重要>的事')
    expect(show(toggleWrap(at('a|b'), '~~'))).toBe('a~~|~~b')
    expect(show(toggleWrap(at('a~~|~~b'), '~~'))).toBe('a|b')
    expect(show(toggleWrap(at('运行 [npm test]'), '`'))).toBe('运行 `<npm test>`')
  })

  it('inserts page links and completes the query before the cursor', () => {
    expect(show(pageLink(at('见|')))).toBe('见[[|]]')
    expect(show(pageLink(at('见[ 周报 ]')))).toBe('见[[周报|]]')
    expect(linkQuery('见[[周', 4)).toEqual({ query: '周', from: 3 })
    expect(linkQuery('见[[周报]] 和', 9)).toBeUndefined()
    expect(linkQuery('没有链接', 4)).toBeUndefined()
    expect(show(completeLink('见[[周]]后', 3, 4, '周报'))).toBe('见[[周报]]|后')
    expect(show(completeLink('见[[周', 3, 4, '周报'))).toBe('见[[周报]]|')
  })
})
