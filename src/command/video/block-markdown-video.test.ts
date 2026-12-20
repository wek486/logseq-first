import { describe, expect, it } from 'vitest'
import { markdownText, parseBlockMarkdown, videoMarkup } from '../block-markdown'

describe('video markup in blocks', () => {
  it('parses online videos with layout and caption', () => {
    const source = videoMarkup('bilibili:BV1sFUtzoErg?p=2', 640, 'left', { caption: 'Rust 所有权' })
    const markdown = parseBlockMarkdown(source, 1)
    expect(markdown.videos).toHaveLength(1)
    expect(markdown.videos[0]).toMatchObject({
      path: 'bilibili:BV1sFUtzoErg?p=2', width: 640, align: 'left', caption: 'Rust 所有权',
      online: { platform: 'bilibili', id: 'BV1sFUtzoErg', part: 2 },
    })
    expect(markdown.videos[0].markup).toBe(source)
    expect(markdownText(markdown)).toBe('B站视频')
  })

  it('keeps local videos working', () => {
    const markdown = parseBlockMarkdown('{{video assets/0123456789ab.mp4}}', 1)
    expect(markdown.videos[0]).toMatchObject({ path: 'assets/0123456789ab.mp4', online: undefined, width: 560 })
  })

  it('does not treat raw urls as embeds', () => {
    expect(parseBlockMarkdown('{{video https://www.youtube.com/watch?v=dQw4w9WgXcQ}}', 1).videos).toHaveLength(0)
  })

  it('marks leading time points and ranges', () => {
    expect(parseBlockMarkdown('[12:35-16:48] 所有权转移', 2).hasTimestamp).toBe(true)
    expect(parseBlockMarkdown('[12:35] 所有权转移', 2).hasTimestamp).toBe(true)
    expect(parseBlockMarkdown('[16:48-12:35] 写反了', 2).hasTimestamp).toBe(false)
  })
})
