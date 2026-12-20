// 视频时间戳的解析与格式化。笔记文本里用秒，持久化到数据库时用毫秒，换算只在这里和 Rust 端各做一次。

export type TimeRange = { start: number; end?: number }

const clock = String.raw`(?:(\d{1,3}):)?(\d{1,2}):([0-5]\d)`
const leading = new RegExp(String.raw`^\[${clock}(?:\s*[-–~]\s*${clock})?\]`)

function clockSeconds(hours: string | undefined, minutes: string, seconds: string) {
  if (hours && Number(minutes) > 59) return
  return Number(hours ?? 0) * 3600 + Number(minutes) * 60 + Number(seconds)
}

/**
 * 读取块开头的时间锚点：`[12:35]` 是时间点，`[12:35-16:48]` 是时间段。
 * 结束时间必须晚于开始时间，否则整段不算锚点，按普通文字显示。
 */
export function leadingTimestamp(source: string): (TimeRange & { markup: string }) | undefined {
  const match = source.match(leading)
  if (!match) return
  const start = clockSeconds(match[1], match[2], match[3])
  if (start === undefined) return
  if (match[5] === undefined) return { markup: match[0], start }
  const end = clockSeconds(match[4], match[5], match[6])
  if (end === undefined || end <= start) return
  return { markup: match[0], start, end }
}

/** 秒数格式化为 mm:ss，满一小时后为 h:mm:ss。 */
export function formatTimestamp(seconds: number) {
  const total = Math.max(0, Math.floor(seconds))
  const hours = Math.floor(total / 3600)
  const minutes = Math.floor(total % 3600 / 60)
  const rest = String(total % 60).padStart(2, '0')
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${rest}` : `${String(minutes).padStart(2, '0')}:${rest}`
}

export function formatRange({ start, end }: TimeRange) {
  return end === undefined ? formatTimestamp(start) : `${formatTimestamp(start)}-${formatTimestamp(end)}`
}

/** 块开头要写入的锚点文字，例如 `[12:35] ` 或 `[12:35-16:48] `。 */
export function anchorMarkup(range: TimeRange) {
  return `[${formatRange(range)}] `
}

/** 解析用户输入的时间：1:23、01:02:03，或直接输入秒数。无法识别时返回 undefined。 */
export function parseTimestamp(text: string) {
  const value = text.trim()
  if (/^\d{1,6}$/.test(value)) return Number(value)
  const match = value.match(new RegExp(`^${clock}$`))
  return match ? clockSeconds(match[1], match[2], match[3]) : undefined
}

export const toMilliseconds = (seconds: number) => Math.round(seconds * 1000)
export const toSeconds = (milliseconds: number) => milliseconds / 1000
