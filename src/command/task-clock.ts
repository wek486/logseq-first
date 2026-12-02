import { localDay } from './journal-date'

export type TaskTiming = {
  deadline_at: number | null
  progress: number | null
  reminder_minutes: number | null
}

export function deadlineInput(timestamp: number | null, legacyDay?: string | null) {
  if (timestamp === null) return legacyDay ? legacyDay + 'T23:59' : ''
  const date = new Date(timestamp)
  const pad = (value: number) => String(value).padStart(2, '0')
  return localDay(date) + 'T' + pad(date.getHours()) + ':' + pad(date.getMinutes())
}

export function countdown(remaining: number) {
  const seconds = Math.max(0, Math.ceil(remaining / 1000))
  const days = Math.floor(seconds / 86400)
  const hours = Math.floor(seconds % 86400 / 3600)
  const minutes = Math.floor(seconds % 3600 / 60)
  return [days && days + ' 天', (days || hours) && hours + ' 小时', minutes + ' 分', seconds % 60 + ' 秒'].filter(Boolean).join(' ')
}
