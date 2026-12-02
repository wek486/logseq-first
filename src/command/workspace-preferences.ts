export const defaults = {
  theme: 'dark' as 'dark' | 'light' | 'system',
  font: 'default' as 'default' | 'serif' | 'mono',
  globalFont: false,
  fontSize: 15,
  accent: '#8fcad5',
  taskReminders: true,
  cardBadge: true,
  profile: '',
  customCss: '',
}
export type Preferences = typeof defaults
export const preferencesKey = 'logseq-first.workspace-preferences'

export function readPreferences(value: unknown): Preferences {
  const result = { ...defaults }
  if (!value || typeof value !== 'object') return result
  const data = value as Record<string, unknown>
  if (data.theme === 'dark' || data.theme === 'light' || data.theme === 'system') result.theme = data.theme
  if (data.font === 'default' || data.font === 'serif' || data.font === 'mono') result.font = data.font
  for (const key of ['globalFont', 'taskReminders', 'cardBadge'] as const) {
    if (typeof data[key] === 'boolean') result[key] = data[key]
  }
  if (typeof data.fontSize === 'number' && Number.isInteger(data.fontSize)) result.fontSize = Math.min(24, Math.max(12, data.fontSize))
  if (typeof data.accent === 'string' && /^#[a-f\d]{6}$/i.test(data.accent)) result.accent = data.accent
  if (typeof data.profile === 'string') result.profile = data.profile.slice(0, 40)
  if (typeof data.customCss === 'string') result.customCss = data.customCss
  return result
}

export function loadPreferences(): Preferences {
  try { return readPreferences(JSON.parse(localStorage.getItem(preferencesKey) ?? 'null')) }
  catch { return { ...defaults } }
}
