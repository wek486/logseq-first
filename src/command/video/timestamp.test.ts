import { describe, expect, it } from 'vitest'
import { anchorMarkup, formatRange, formatTimestamp, leadingTimestamp, parseTimestamp, toMilliseconds, toSeconds } from './timestamp'

describe('leadingTimestamp', () => {
  it('reads a time point', () => {
    expect(leadingTimestamp('[12:35] 所有权转移')).toEqual({ markup: '[12:35]', start: 755 })
    expect(leadingTimestamp('[1:02:03] 长视频')).toEqual({ markup: '[1:02:03]', start: 3723 })
  })

  it('reads a time range with different separators', () => {
    expect(leadingTimestamp('[12:35-16:48] 片段')).toEqual({ markup: '[12:35-16:48]', start: 755, end: 1008 })
    expect(leadingTimestamp('[59:00 – 1:00:30]')).toEqual({ markup: '[59:00 – 1:00:30]', start: 3540, end: 3630 })
  })

  it('rejects invalid ranges and clocks', () => {
    expect(leadingTimestamp('[16:48-12:35]')).toBeUndefined()
    expect(leadingTimestamp('[12:35-12:35]')).toBeUndefined()
    expect(leadingTimestamp('[1:60:00]')).toBeUndefined()
    expect(leadingTimestamp('[12:60]')).toBeUndefined()
    expect(leadingTimestamp('正文 [12:35]')).toBeUndefined()
  })
})

describe('formatting and parsing', () => {
  it('formats seconds', () => {
    expect(formatTimestamp(0)).toBe('00:00')
    expect(formatTimestamp(755.9)).toBe('12:35')
    expect(formatTimestamp(3723)).toBe('1:02:03')
    expect(formatRange({ start: 755, end: 1008 })).toBe('12:35-16:48')
    expect(anchorMarkup({ start: 65 })).toBe('[01:05] ')
  })

  it('round-trips anchor markup', () => {
    for (const range of [{ start: 5 }, { start: 3599, end: 3601 }]) {
      const parsed = leadingTimestamp(anchorMarkup(range))
      expect(parsed && { start: parsed.start, end: parsed.end }).toEqual({ start: range.start, end: range.end })
    }
  })

  it('parses typed times', () => {
    expect(parseTimestamp(' 12:35 ')).toBe(755)
    expect(parseTimestamp('1:02:03')).toBe(3723)
    expect(parseTimestamp('90')).toBe(90)
    expect(parseTimestamp('1:2')).toBeUndefined()
    expect(parseTimestamp('abc')).toBeUndefined()
  })

  it('converts units', () => {
    expect(toMilliseconds(12.3456)).toBe(12346)
    expect(toSeconds(1500)).toBe(1.5)
  })
})
