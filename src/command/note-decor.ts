export type BlockDecor = {
  color: string | null
  heading: number | null
  icon: string
  numbered: boolean
  reactions: string[]
}
export type PageDecor = { icon: string; properties: { name: string; value: string }[] }

export const emptyBlockDecor: BlockDecor = { color: null, heading: null, icon: '', numbered: false, reactions: [] }
export const emptyPageDecor: PageDecor = { icon: '', properties: [] }
export const blockColors = [
  { id: 'yellow', label: '黄色', swatch: '#e9b843' }, { id: 'red', label: '红色', swatch: '#ed5b65' },
  { id: 'pink', label: '粉色', swatch: '#df64a4' }, { id: 'green', label: '绿色', swatch: '#60c893' },
  { id: 'blue', label: '蓝色', swatch: '#559ef4' }, { id: 'purple', label: '紫色', swatch: '#ab80ed' },
  { id: 'gray', label: '灰色', swatch: '#a2b1bd' },
]
export const noteIcons = ['📝','📌','⭐','📚','💡','📅','✅','🎯','📎','🔗','💬','🗂️']
export const reactionIcons = ['👍','❤️','😄','🎉','👀','✅','🤔','🔥']
