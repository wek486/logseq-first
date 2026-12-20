import { describe, expect, it } from 'vitest'
import { plan, taskSummary, widgetItems, type TimedTask } from './reminders'

const now = new Date(2026, 11, 20, 12, 0).getTime()
const task = (over: Partial<TimedTask>): TimedTask => ({
  block_id: 7, page_id: 3, content: 'TODO 交报告', marker: 'TODO',
  deadline_at: null, reminder_minutes: null, deadline_day: null, scheduled_day: null, ...over,
})

describe('mobile task reminders', () => {
  it('reminds before and at a timed deadline', () => {
    const due = now + 3 * 3600_000
    const alarms = plan([task({ deadline_at: due, reminder_minutes: 30 })], now)
    expect(alarms.map(a => [a.key, a.at])).toEqual([['7:soon:' + due + ':30', due - 1800_000], ['7:due:' + due, due]])
    expect(alarms[0]).toMatchObject({ page: 3, block: 7, title: '交报告', text: '12 月 20 日 15:00 截止' })
  })

  it('fires a passed reminder at once while the deadline is ahead, and skips old deadlines', () => {
    const due = now + 10 * 60_000
    expect(plan([task({ deadline_at: due, reminder_minutes: 60 })], now)[0].at).toBe(now)
    expect(plan([task({ deadline_at: now - 3600_000, reminder_minutes: 5 })], now)).toEqual([])
    // 刚过截止几分钟（系统推迟或应用刚打开）仍补发。
    expect(plan([task({ deadline_at: now - 60_000 })], now).map(a => a.text)).toEqual(['已到截止时间 12 月 20 日 11:59'])
  })

  it('uses the morning for date-only deadlines and plans, and ignores finished tasks', () => {
    const alarms = plan([task({ deadline_day: '2026-12-21', scheduled_day: '2026-12-21' }),
      task({ block_id: 8, scheduled_day: '2026-12-22' }), task({ block_id: 9, marker: 'DONE', deadline_day: '2026-12-21' })], now)
    expect(alarms.map(a => [a.key, new Date(a.at).getDate(), new Date(a.at).getHours(), a.text]))
      .toEqual([['7:day:2026-12-21', 21, 9, '今天截止'], ['8:plan:2026-12-22', 22, 9, '今天计划做']])
    expect(plan([task({ deadline_day: '2026-12-20' })], now)).toEqual([])
  })

  it('shows plain text and hides private tasks', () => {
    expect(taskSummary('DOING [#A] **改** [[周报]] ![图](assets/a.png) 和 `代码`\n第二行')).toBe('改 周报 图 和 代码')
    expect(taskSummary('TODO 看病 #私密')).toBe('一项私密任务')
    expect(taskSummary('TODO ')).toBe('空白任务')
  })

  it('lists open tasks for the home-screen widget, dated ones first', () => {
    const tasks = [
      task({ block_id: 1, content: 'TODO 无日期' }),
      task({ block_id: 2, content: 'DOING 明天计划 #私密', marker: 'DOING', scheduled_day: '2026-12-21' }),
      task({ block_id: 3, content: 'DONE 已完成', marker: 'DONE', deadline_day: '2026-12-19' }),
      task({ block_id: 4, content: 'TODO 下午截止', deadline_at: now + 3600_000 }),
      task({ block_id: 5, content: 'TODO 昨天截止', deadline_day: '2026-12-19' }),
      task({ block_id: 6, content: 'TODO 今天截止', deadline_day: '2026-12-20' }),
      task({ block_id: 8, content: 'TODO 上午已过', deadline_at: now - 3600_000 }),
    ]
    const { total, items } = widgetItems(tasks)
    expect(total).toBe(6)
    expect(items.map(i => i.block)).toEqual([5, 8, 4, 6, 2, 1])
    expect(items[0]).toMatchObject({ when: new Date(2026, 11, 19).getTime(), timed: false, due: true })
    expect(items[2]).toMatchObject({ when: now + 3600_000, timed: true, due: true })
    expect(items[4]).toMatchObject({ text: '一项私密任务', due: false, doing: true })
    expect(items[5]).toMatchObject({ when: null, text: '无日期' })
  })
})
