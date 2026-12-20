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
  let rated = false
  const entries = []
  window.NoteDocuments = {
    postMessage(action) {
      if (action === 'export' && !window.prepared) throw Error('未准备导出文件')
      this.onmessage({ data: 'ok' })
    },
  }
  window.__TAURI_INTERNALS__ = {
    async invoke(command, args) {
      const block = blocks.find(b => b.id === args?.id)
      switch (command) {
        case 'list_workspace_graphs': return { active_id: Number(sessionStorage.active || 1),
          graphs: [{ id: 1, name: '原图谱' }, { id: 2, name: '恢复图谱' }, { id: 3, name: '导入图谱' }] }
        case 'switch_workspace_graph': sessionStorage.active = args.id; return
        case 'backup_status': return { hours: 24, keep: 10, entries }
        case 'backup_now': entries.push({ name: 'test', stamp: Date.now(), kind: 'manual', size: 512 }); return
        case 'backup_settings': window.settings = args; return
        case 'restore_backup': if (args.name === 'test' && args.newName) return 2; throw Error('未选择备份')
        case 'prepare_portable_export': window.prepared = true; return
        case 'import_portable_graph': if (args.newName === '导入图谱') return 3; throw Error('图谱名不匹配')
        case 'lan_sync':
          if (args.code !== 'test') throw Error('配对串无效')
          return { received: 2, sent: 1, conflicts: 1 }
        case 'get_or_create_journal':
          page.journal_day = args.day
          return page
        case 'load_page': return structuredClone({ page, blocks: args.pageId === 2 ? [card, answer] : blocks })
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
        case 'list_tasks': return [{ page_id: 1, block_id: 1, content: 'TODO 整理', marker }]
        case 'set_blocks_marker': marker = args.marker; return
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
  await field.fill('移动笔记')
  await tap('下方新增')
  await field.fill('子项')
  await tap('缩进')
  await tap('提级')
  await tap('删除')
  await tap('确认删除')
  await tap('查找')
  await p.getByRole('searchbox').fill('移动')
  await tap('日志')
  await p.locator('.marked').waitFor()
  await tap('移动笔记')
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
  await tap('复习')
  await tap('显示答案')
  await p.getByText('四', { exact: true }).waitFor()
  await tap('记得')
  await p.getByText('今日复习完成').waitFor()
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
  await tap('开始双向同步')
  await p.getByText(/配对串无效/).waitFor()
  await p.getByLabel('配对串').fill(' test ')
  await tap('开始双向同步')
  await p.getByText(/同步完成.*1 处冲突/).waitFor()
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
      },
    }
  })
  await desktop.goto(server.resolvedUrls.local[0])
  await desktop.getByText('局域网同步').click()
  const start = desktop.getByText('生成一次性配对串')
  await start.click()
  await desktop.getByText('复制配对串').waitFor()
  assert.ok(await desktop.locator('img').evaluate(img => img.naturalWidth > 0))
  await desktop.evaluate(() => window.events['lan-synced']({ payload: { received: 1, sent: 2, conflicts: 0 } }))
  await desktop.getByText(/同步完成.*无冲突/).waitFor()
  await start.click()
  await desktop.getByText('复制配对串').waitFor()
  await desktop.evaluate(() => window.events['lan-error']({ payload: '连接中断' }))
  await desktop.getByText(/连接中断/).waitFor()
  await start.click()
  await desktop.getByText('停止配对').click()
  await desktop.getByText('已停止配对。').waitFor()
  assert.ok(await desktop.evaluate(() => window.stopped))
  console.log('电脑配对面板模拟通过')
} finally {
  await browser?.close()
  await server.close()
}
