import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { createServer } from 'vite'

// Simulate the native command boundary. Exercise the real Vue entry and touch controls.
function mockCommands() {
  const page = { id: 1, title: '日志', journal_day: null }
  const blocks = JSON.parse(sessionStorage.blocks || '[]')
  const card = { id: 5, page_id: 2, content: '两加二 #card', parent_id: null }
  const answer = { id: 6, page_id: 2, content: '四', parent_id: 5 }
  let marker = 'TODO'
  let timing = { deadline_at: null, reminder_minutes: null, day: null }
  const summary = { device: 'pc', device_name: '电脑 A', notes: { received: 2, sent: 1, conflicts: 1 },
    assets: { received: 1, sent: 0, linked: 0, failed: 0, skipped: 0 } }
  let rated = false
  const entries = []
  const clip = (id, block, title) => ({ id, block_id: block, page_id: 7, page: 'Rust · ' + title, platform: 'local',
    external_id: 'assets/' + String(id).repeat(12) + '.mp4', part: 1, title, duration: 600000, progress: id === 1 ? 65000 : 0,
    last: id === 1 ? '2026-12-20 08:00:00' : null, later: false, done: null, notes: 0, cards: 0, watched: 0 })
  const study = { goal: 1, videos: [clip(1, 11, '第一课'), clip(2, 12, '第二课')],
    courses: [{ id: 1, name: 'Rust 入门', lessons: [{ video_id: 1, block_id: 11, title: '第一课' }, { video_id: 2, block_id: 12, title: '第二课' }] }] }
  const lessonNotes = []
  window.NoteDocuments = {
    postMessage(action) {
      if (action === 'export' && !window.prepared) throw Error('未准备导出文件')
      const kind = { 'take-photo': 'image', 'pick-media': 'image', 'pick-image': 'image', 'record-video': 'video' }
      if (action.startsWith('remind:')) window.alarms = JSON.parse(action.slice(7))
      if (action.startsWith('widget:')) window.widget = JSON.parse(action.slice(7))
      if (action === 'notify-permission') window.notifyStatus = 'notify=1;exact=1'
      const reply = action === 'remind-status' ? window.notifyStatus ?? 'notify=0;exact=1'
        : action === 'take-target' ? (window.target ?? 'none') : kind[action] ?? 'ok'
      if (action === 'take-target') window.target = undefined
      this.onmessage({ data: reply })
    },
  }
  window.__TAURI_INTERNALS__ = {
    transformCallback: fn => fn,
    unregisterCallback() {},
    async invoke(command, args) {
      const block = blocks.find(b => b.id === args?.id)
      switch (command) {
        case 'ai_key_status': return { claude: !!window.aiKey }
        case 'ai_set_key': window.aiKey = args.key; return
        case 'ai_preview': return { title: '日志', blocks: blocks.length, chars: 20, private: false, tooLong: false }
        case 'ai_cancel': return
        case 'ai_organize': {
          window.aiArgs = { ...args, onEvent: undefined }
          const send = (index, text) => args.onEvent.id({ index, message: { type: 'delta', text } })
          send(0, '- 要点：')
          await new Promise(r => setTimeout(r, 200))
          send(1, '移动笔记')
          return { text: '- 要点：移动笔记', inputTokens: 700, outputTokens: 20, truncated: false, model: 'claude-test' }
        }
        case 'ai_insert_result': {
          window.aiInsert = args
          const created = { id: blocks.length + 1, content: args.root, parent_id: null, collapsed: false }
          blocks.push(created)
          return { firstId: created.id, blocks: 2 }
        }
        case 'list_workspace_graphs': return { active_id: Number(sessionStorage.active || 1),
          graphs: [{ id: 1, name: '原图谱' }, { id: 2, name: '恢复图谱' }, { id: 3, name: '导入图谱' }] }
        case 'switch_workspace_graph': sessionStorage.active = args.id; return
        case 'backup_status': return { hours: 24, keep: 10, entries }
        case 'backup_now': entries.push({ name: 'test', stamp: Date.now(), kind: 'manual', size: 512 }); return
        case 'backup_settings': window.settings = args; return
        case 'restore_backup': if (args.name === 'test' && args.newName) return 2; throw Error('未选择备份')
        case 'prepare_portable_export': window.prepared = true; return
        case 'import_portable_graph': if (args.newName === '导入图谱') return 3; throw Error('图谱名不匹配')
        case 'list_devices': return { id: 'me', name: 'Android 手机', listen: true, devices: sessionStorage.paired ? [{
          id: 'pc', name: '电脑 A', role: 'computer', address: '192.168.1.2:45872', remote_graph_name: '原图谱',
          auto: true, paired_at: 1, last_sync_at: Date.now(), last_error: null }] : [] }
        case 'rename_this_device': window.renamed = args.name; return
        case 'lan_pair':
          if (args.code !== 'test') throw Error('配对串无效')
          sessionStorage.paired = 1
          return summary
        case 'lan_sync_device': window.synced = (window.synced || 0) + 1; window.videos = args.videos; return summary
        case 'lan_progress': return [0, 0]
        case 'set_device_auto': return
        case 'revoke_device': delete sessionStorage.paired; return
        case 'import_picked_image': return 'assets/0123456789ab.png'
        case 'import_picked_video': return 'assets/abcdef012345.mp4'
        case 'video_file': throw Error('视频不在本机')
        case 'read_asset': return new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]).buffer
        case 'get_or_create_journal':
          page.journal_day = args.day
          return page
        case 'load_page':
          if (args.pageId === 3) return { page: { id: 3, title: '周报', journal_day: null }, blocks: [] }
          return structuredClone({ page, blocks: args.pageId === 2 ? [card, answer] : blocks })
        case 'create_block': {
          const created = { id: blocks.length + 1, content: '', parent_id: null, collapsed: false }
          blocks.push(created)
          return { ...created }
        }
        case 'update_block':
          if (window.fail) throw Error('模拟写入失败')
          block.content = args.content
          sessionStorage.blocks = JSON.stringify(blocks)
          return
        case 'move_block':
          block.parent_id = args.direction === 'indent' ? 1 : null
          return structuredClone(blocks)
        case 'delete_block_subtrees':
          blocks.pop()
          sessionStorage.blocks = JSON.stringify(blocks)
          return
        case 'search_notes':
          return { hits: [{ page_id: 1, block_id: 1, title: '日志', snippet: blocks[0]?.content }], more: false }
        case 'list_tasks': return [{ page_id: 1, block_id: 1, title: '2026-12-20', content: marker + ' 整理', marker,
          deadline_at: timing.deadline_at, reminder_minutes: timing.reminder_minutes, progress: null,
          deadline_day: timing.day, scheduled_day: null, children: 0, done: 0 }]
        case 'set_task_timing': timing = { ...args.timing, day: args.deadlineDay }; return {}
        case 'set_blocks_marker': {
          marker = args.marker
          const hit = blocks.find(b => args.blockIds.includes(b.id))
          if (!hit) return []
          hit.content = (args.marker ? args.marker + ' ' : '') + hit.content.replace(/^(TODO|DOING|DONE) /, '')
          sessionStorage.blocks = JSON.stringify(blocks)
          return [structuredClone(hit)]
        }
        case 'list_backlinks': return args.pageId === 3
          ? blocks.filter(b => b.content.includes('[[周报]]')).map(b => ({ block_id: b.id, page_id: 1, title: '2026-12-20', content: b.content, marker: null }))
          : []
        case 'list_page_choices': return [{ id: 1, title: '日志', journal_day: null }, { id: 3, title: '周报', journal_day: null }]
        case 'open_page': return { id: 3, title: args.title, journal_day: null }
        case 'study_library': return structuredClone(study)
        case 'lesson_notes': return lessonNotes.filter(l => l.root === args.blockId)
        case 'add_lesson_note': lessonNotes.push({ root: args.blockId, id: 100 + lessonNotes.length, content: args.content,
          start: 65000, card: false }); return
        case 'set_study': {
          if (args.goal) { study.goal = args.goal; return }
          const v = study.videos.find(c => c.id === args.videoId)
          if (args.action === 'complete') v.done = args.day
          if (args.action === 'later') v.later = !v.later
          if (args.action === 'undo') v.done = null
          return
        }
        case 'review_queue': return { blocks: rated ? [] : [card], reviewed: +rated, remaining: +!rated }
        case 'rate_card': rated = args.id === card.id && args.rating === 'good'; return
        default: throw Error(command)
      }
    },
  }
}

const server = await createServer({ mode: 'mobile', server: { host: '127.0.0.1', port: 17789, hmr: false } })
let browser
try {
  await server.listen()
  browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL || 'chrome' })
  const p = await browser.newPage({ viewport: { width: 340, height: 640 }, isMobile: true, hasTouch: true })
  p.setDefaultTimeout(5000)
  await p.addInitScript(mockCommands)
  await p.goto(server.resolvedUrls.local[0])
  const tap = text => p.getByText(text, { exact: true }).tap()
  const field = p.locator('textarea')
  await tap('＋ 快速记录')
  await field.fill('移动笔记 重要')
  // 格式按钮改写选区，键盘焦点留在输入框。
  await field.evaluate(e => e.setSelectionRange(5, 7))
  await tap('加粗')
  assert.equal(await field.inputValue(), '移动笔记 **重要**')
  assert.ok(await field.evaluate(e => document.activeElement === e && e.value.slice(e.selectionStart, e.selectionEnd) === '重要'))
  await tap('待办')
  await tap('标题')
  await tap('标题')
  await tap('标题')
  await tap('标题')
  assert.equal(await field.inputValue(), 'TODO 移动笔记 **重要**')
  await field.evaluate(e => e.setSelectionRange(e.value.length, e.value.length))
  await field.press('End')
  await field.pressSequentially(' ')
  await tap('[[ 链接')
  await p.keyboard.type('周')
  await p.locator('.suggest', { hasText: '新页面「周」' }).waitFor()
  await p.locator('.suggest button', { hasText: '周报' }).tap()
  assert.equal(await field.inputValue(), 'TODO 移动笔记 **重要** [[周报]]')
  await tap('完成')
  const first = p.locator('.entry .body').first()
  assert.equal(await first.locator('.block-markdown').textContent(), '移动笔记 重要 {周报}')
  assert.equal(await first.locator('strong').textContent(), '重要')
  await first.locator('.task-check').tap()
  await p.locator('.entry .body.done').waitFor()
  await first.locator('.task-check').tap()
  await p.locator('.entry .body:not(.done) .task-check').waitFor()
  await first.locator('.page-reference').tap()
  await p.getByRole('heading', { name: '周报' }).waitFor()
  // 周报页尾列出引用它的块，块里的链接和勾选照常可用。
  await p.getByText('1 处引用').waitFor()
  assert.equal(await p.locator('.refs .ref-page').textContent(), '12 月 20 日')
  assert.equal(await p.locator('.refs strong').textContent(), '重要')
  const back = p.locator('.back')
  assert.match(await back.textContent(), /^‹ 返回「\d{1,2} 月 \d{1,2} 日」$/)
  await back.tap()
  await p.locator('.entry .body strong').waitFor()
  await first.locator('.block-markdown').tap({ position: { x: 4, y: 6 } })
  // 整个页面不能滚动，否则键盘弹出时编辑栏会离开键盘上沿。
  assert.ok(await p.evaluate(() => document.scrollingElement.scrollHeight <= innerHeight + 1))
  await tap('下方新增')
  await field.fill('子项')
  await tap('缩进')
  await tap('提级')
  await tap('图片视频')
  await tap('相册')
  await p.waitForFunction(() => document.querySelector('textarea')?.value === '子项\n![](assets/0123456789ab.png)')
  await p.locator('.editing .note-image').waitFor()
  await tap('图片视频')
  await tap('录像')
  await p.waitForFunction(() => /^子项\n!\[\]\(assets\/0123456789ab\.png\)\n\{\{video assets\/abcdef012345\.mp4\}\}\{width=560 align=center\} <!-- video added=\S+Z -->$/
    .test(document.querySelector('textarea')?.value ?? ''))
  await p.locator('.editing .note-video').waitFor()
  await tap('完成')
  await p.locator('.entry .body .note-image').first().waitFor()
  // 视频就地显示，正文不露出视频标记；不在本机的视频可以请求下载。
  const second = await p.locator('.entry .body .block-markdown').nth(1).textContent()
  assert.ok(second.startsWith('子项') && !second.includes('{{video'), second)
  await p.locator('.entry .body .video-slot .note-video').waitFor()
  // 隐藏的辅助按钮必须定位在正文滚动区内，长页面时才不会把整页撑出滚动。
  const hidden = await p.evaluate(() => [...document.querySelectorAll('main .visually-hidden')]
    .map(e => document.querySelector('main').contains(e.offsetParent)))
  assert.ok(hidden.length >= 2 && hidden.every(Boolean), String(hidden))
  await tap('下载到本机')
  await p.getByText('已加入下载，下次与电脑同步时传到本机').waitFor()
  assert.deepEqual(await p.evaluate(() => JSON.parse(localStorage.getItem('lf-video-requests-1'))), ['assets/abcdef012345.mp4'])
  await p.locator('.entry .body .block-markdown').nth(1).tap({ position: { x: 4, y: 6 } })
  await tap('删除')
  await tap('确认删除')
  await tap('查找')
  await p.getByRole('searchbox').fill('移动')
  await tap('日志')
  await p.locator('.marked').waitFor()
  await p.locator('.entry .body .block-markdown').first().tap({ position: { x: 4, y: 6 } })
  await p.evaluate(() => { window.fail = true })
  await field.fill('草稿')
  await tap('完成')
  await p.getByRole('alert').waitFor()
  await p.reload()
  await tap('恢复草稿')
  assert.equal(await p.evaluate(() => dispatchEvent(new Event('mobile-back', { cancelable: true }))), false)
  await p.locator('.entry .body').filter({ hasText: '草稿' }).waitFor()
  assert.ok(await p.locator('main').evaluate(e => e.scrollWidth === e.clientWidth))
  await tap('任务')
  await p.locator('.check').tap()
  await tap('已完成 1')
  await p.locator('.check').tap()
  await tap('未完成 1')
  // 设置截止时间和提前提醒：首次设置时请求通知权限，提醒交给系统排程。
  await p.getByRole('button', { name: /^设置截止和提醒/ }).tap()
  const when = await p.evaluate(() => {
    const d = new Date(Date.now() + 3 * 3600_000)
    const pad = n => String(n).padStart(2, '0')
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:00`
  })
  await p.locator('.timing input[type=datetime-local]').fill(when)
  assert.equal(await p.locator('.timing select').inputValue(), '30')
  await p.locator('.timing select').selectOption('60')
  await tap('保存')
  await p.getByText('提前 1 小时提醒').waitFor()
  await p.waitForFunction(() => window.alarms?.length === 2 && window.notifyStatus)
  const alarms = await p.evaluate(() => window.alarms)
  const due = new Date(when).getTime()
  assert.deepEqual(alarms.map(a => [a.key, a.at, a.title]), [['1:soon:' + due + ':60', due - 3600_000, '整理'], ['1:due:' + due, due, '整理']])
  assert.equal(await p.locator('.hint').count(), 0)
  // 桌面小组件收到同一份待办。
  const widget = await p.evaluate(() => window.widget)
  assert.deepEqual([widget.total, widget.items[0].text, widget.items[0].when, widget.items[0].timed], [1, '整理', due, true])
  // 点开提醒通知：打开任务所在页并标出任务。
  await p.evaluate(() => { window.target = '1:1'; dispatchEvent(new Event('task-target')) })
  await p.locator('.entry.marked').waitFor()
  // 勾选完成后提醒撤销。
  await tap('任务')
  await p.locator('.check').tap()
  await p.waitForFunction(() => window.alarms?.length === 0)
  await p.waitForFunction(() => window.widget?.total === 0)
  await tap('已完成 1')
  await p.locator('.check').tap()
  await tap('未完成 1')
  // 桌面小组件的「＋ 记一笔」：回到今天的日记并开始一条新记录。
  await p.evaluate(() => { window.target = 'capture'; dispatchEvent(new Event('task-target')) })
  await p.waitForFunction(() => document.activeElement?.tagName === 'TEXTAREA' && document.activeElement.value === '')
  await tap('完成')
  await tap('复习')
  await tap('显示答案')
  await p.getByText('四', { exact: true }).waitFor()
  await tap('记得')
  await p.getByText('今日复习完成').waitFor()
  // AI 助手：没有 Key 时引导到设置，提问模式流式出结果，插入本页并定位。
  await tap('日记')
  await p.getByRole('button', { name: 'AI 助手' }).tap()
  await p.getByText('先在设置里保存 Claude 的 API Key').waitFor()
  await tap('去设置')
  await p.getByPlaceholder('粘贴 Key').fill('test-key')
  await tap('保存 Key')
  await p.getByText('Key 已保存在本机').waitFor()
  assert.equal(await p.evaluate(() => window.aiKey), 'test-key')
  await tap('使用这个模型')
  await p.getByRole('radio', { name: '提问' }).tap()
  assert.equal(await p.getByRole('button', { name: '提问', exact: true }).isDisabled(), true)
  await p.getByLabel(/要问的问题/).fill('要点是什么？')
  await p.getByText(/这一页的文字会发送到 api.anthropic.com/).waitFor()
  await p.getByRole('button', { name: '提问', exact: true }).tap()
  await p.waitForFunction(() => document.querySelector('textarea[aria-label="AI 结果"]')?.value === '- 要点：移动笔记')
  assert.deepEqual(await p.evaluate(() => [window.aiArgs.mode, window.aiArgs.instruction, window.aiArgs.provider.id]), ['ask', '要点是什么？', 'claude'])
  await p.getByText(/claude-test · 输入 700/).waitFor()
  await tap('插入到本页末尾')
  await p.locator('.entry.marked', { hasText: 'AI 回答：要点是什么？' }).waitFor()
  assert.equal(await p.locator('.ai').count(), 0)
  assert.equal(await p.evaluate(() => window.aiInsert.text), '- 要点：移动笔记')
  // 系统返回键先关闭助手，不离开页面。
  await p.getByRole('button', { name: 'AI 助手' }).tap()
  await p.evaluate(() => dispatchEvent(new Event('mobile-back', { cancelable: true })))
  assert.equal(await p.locator('.ai').count(), 0)
  // 学习中心：课程进度、继续学习、时间点笔记、标为学完后进入下一课。
  await tap('学习')
  await p.getByText('已完成 0 / 2 课').waitFor()
  await p.getByText('从 01:05 继续 · 本地视频').waitFor()
  await tap('继续')
  await p.getByText('这段视频还不在手机上').waitFor()
  await p.getByLabel('时间点').fill('01:05')
  await p.getByLabel('笔记内容').fill('所有权')
  await tap('记下来')
  await p.locator('.notes').getByText('所有权').waitFor()
  assert.equal(await p.locator('.notes .at').textContent(), '01:05')
  await tap('标为学完')
  await p.locator('.lesson-title').getByText('第二课').waitFor()
  await tap('今日 1 / 1 课')
  await p.getByLabel(/每日目标/).fill('3')
  await tap('保存')
  await p.getByText('今日 1 / 3 课').waitFor()
  await tap('‹ Rust 入门')
  await p.getByText('已完成 1 / 2 课').waitFor()
  assert.equal(await p.locator('.num.done').count(), 1)
  // 系统返回键：课程目录 → 学习首页。
  await p.evaluate(() => dispatchEvent(new Event('mobile-back', { cancelable: true })))
  await p.locator('h1', { hasText: '学习' }).waitFor()
  await p.getByText('已完成 1 / 2 课').waitFor()
  await tap('数据管理')
  await p.getByRole('combobox', { name: /自动备份/ }).selectOption('6')
  await tap('保存设置')
  await p.getByText(/设置已保存/).waitFor()
  assert.equal(await p.evaluate(() => window.settings.hours), 6)
  await tap('立即备份')
  await tap('恢复到新图谱')
  await tap('恢复并打开')
  await tap('数据管理')
  await p.getByText('当前图谱 · 恢复图谱').waitFor()
  await tap('便携文件')
  await tap('导出便携备份')
  await p.getByText('便携备份已导出。').waitFor()
  await p.getByLabel('新图谱名称').fill('导入图谱')
  await tap('选择文件并导入')
  await tap('数据管理')
  await p.getByText('当前图谱 · 导入图谱').waitFor()
  await tap('局域网同步')
  await p.getByLabel('配对串').fill('bad')
  await tap('配对并同步')
  await p.getByText(/配对串无效/).waitFor()
  await p.getByLabel('配对串').fill(' test ')
  await tap('配对并同步')
  await p.getByText(/与「电脑 A」同步完成.*附件收 1.*1 处冲突/).waitFor()
  await p.locator('.sync-line', { hasText: '已与「电脑 A」同步' }).waitFor()
  await tap('立即同步')
  await p.waitForFunction(() => window.synced === 1)
  // 当前是导入图谱，没有为它请求过视频；请求按图谱分开记录。
  assert.deepEqual(await p.evaluate(() => window.videos), [])
  await tap('移除')
  await tap('确认移除')
  await p.getByText('还没有配对的电脑。').waitFor()
  assert.equal(await p.locator('.sync-line').count(), 0)
  assert.ok(await p.locator('main').evaluate(e => e.scrollWidth === e.clientWidth))
  await p.locator('#graph').selectOption('1')
  await tap('切换')
  await tap('数据管理')
  await p.getByText('当前图谱 · 原图谱').waitFor()
  console.log('手机触屏模拟通过')
  // Mount the shared panel in its desktop mode and exercise both one-shot host events.
  const desktop = await browser.newPage()
  desktop.setDefaultTimeout(5000)
  await desktop.route('**/src/mobile.ts*', async route => {
    const response = await route.fetch()
    const body = (await response.text()).replace('/src/mobile/MobileApp.vue', '/src/command/recovery-panel.vue')
      .replace('createApp(MobileApp)', "createApp(MobileApp, {graphId:1,graphName:'测试'})")
    await route.fulfill({ response, body })
  })
  await desktop.addInitScript(() => {
    window.events = {}
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener(event) { delete window.events[event] },
    }
    window.__TAURI_INTERNALS__ = {
      transformCallback: fn => fn,
      async invoke(command, args) {
        if (command === 'plugin:event|listen') window.events[args.event] = args.handler
        if (command === 'backup_status') return { hours: 24, keep: 10, entries: [] }
        if (command === 'lan_start') return { code: 'test', address: 'localhost', expires: Date.now() + 300000 }
        if (command === 'lan_stop') window.stopped = true
        if (command === 'lan_state') return { listening: window.listening ? 45872 : null, address: '192.168.1.2' }
        if (command === 'set_lan_listen') window.listening = args.listen
        if (command === 'revoke_device') window.revoked = args.id
        if (command === 'list_devices') return { id: 'pc', name: '电脑 A', listen: !!window.listening, devices: window.revoked ? [] : [{
          id: 'phone', name: '我的手机', role: 'phone', address: null, remote_graph_name: null, auto: true,
          paired_at: 1, last_sync_at: null, last_error: null }] }
      },
    }
  })
  await desktop.goto(server.resolvedUrls.local[0])
  await desktop.getByText('局域网同步').click()
  const start = desktop.getByText('生成一次性配对串')
  await start.click()
  await desktop.getByText('复制配对串').waitFor()
  assert.ok(await desktop.locator('img').evaluate(img => img.naturalWidth > 0))
  await desktop.evaluate(() => window.events['lan-synced']({ payload: { device: 'phone', device_name: '我的手机',
    notes: { received: 1, sent: 2, conflicts: 0 }, assets: { received: 0, sent: 3, linked: 0, failed: 0, skipped: 0 } } }))
  await desktop.getByText(/与「我的手机」同步完成.*附件收 0 发 3/).waitFor()
  await start.click()
  await desktop.getByText('复制配对串').waitFor()
  await desktop.evaluate(() => window.events['lan-error']({ payload: '连接中断' }))
  await desktop.getByText(/连接中断/).waitFor()
  await start.click()
  await desktop.getByText('停止配对').click()
  await desktop.getByText('已停止配对。').waitFor()
  assert.ok(await desktop.evaluate(() => window.stopped))
  await desktop.getByText('允许已配对的手机自动连接').click()
  await desktop.getByText(/正在监听 192.168.1.2:45872/).waitFor()
  await desktop.getByText('撤销授权').click()
  await desktop.getByText('确认撤销').click()
  await desktop.getByText('还没有配对的手机。').waitFor()
  console.log('电脑配对面板模拟通过')
} finally {
  await browser?.close()
  await server.close()
}
