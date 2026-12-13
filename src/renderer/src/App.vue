<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch, type Component } from 'vue'
import ListView from './views/ListView.vue'
import ScheduleView from './views/ScheduleView.vue'
import TimeView from './views/TimeView.vue'
import JournalView from './views/JournalView.vue'
import SettingsView from './views/SettingsView.vue'
import QuickAddView from './views/QuickAddView.vue'
import { activityEnabled, loadActivityEnabled } from './composables/useActivityEnabled'
import { QUICK_CREATE_EVENT } from './composables/useQuickCreate'
import { isQuickCreateShortcut, shouldHideOnEscape } from './utils'

interface RouteDef {
  component: Component
  /** 是否显示顶部页签。 */
  tab: boolean
  /** 需要活动记录可用才出现/可进入。 */
  requiresActivity?: boolean
}

const DEFAULT_ROUTE = 'schedule'
// 单一路由表:新增页面只改这里,showTabs / 组件解析 / 合法 hash 校验同源。
const ROUTES: Record<string, RouteDef> = {
  main: { component: ListView, tab: true },
  schedule: { component: ScheduleView, tab: true },
  time: { component: TimeView, tab: true, requiresActivity: true },
  journal: { component: JournalView, tab: true },
  settings: { component: SettingsView, tab: true },
  quickadd: { component: QuickAddView, tab: false }
}

function getRoute(): string {
  const h = location.hash.replace(/^#\/?/, '')
  // 日程是默认首页(日程以本地自然日为锚点,ADR 0006);未知 hash 也回退日程。
  return ROUTES[h] ? h : DEFAULT_ROUTE
}

const route = ref(getRoute())
const viewSlot = ref<HTMLElement | null>(null)
const shortcutNotice = ref<string | null>(null)
let noticeTimer: ReturnType<typeof setTimeout> | undefined
let offShortcutError: (() => void) | null = null
let offMainShortcutError: (() => void) | null = null

/** 全局快捷键注册失败的可见提示(事件 + 启动时读持久化错误)。 */
function showShortcutNotice(msg: string): void {
  const text = msg.trim()
  if (!text) return
  shortcutNotice.value = text
  if (noticeTimer) clearTimeout(noticeTimer)
  noticeTimer = setTimeout(() => (shortcutNotice.value = null), 8000)
}

function dismissNotice(): void {
  shortcutNotice.value = null
  if (noticeTimer) clearTimeout(noticeTimer)
}

/**
 * 主窗口全局快捷键:
 * - Ctrl+N:按当前页签分发「快速创建」(待办/日程 → 待办输入,日志 → 新建日志);
 *   始终 preventDefault,避免 WebView 的浏览器默认行为(新窗口)。
 * - Esc:隐藏主窗口到托盘(Quick Add 窗口由 QuickAddView 自己处理 Esc)。
 * 弹层 / 行内编辑会先消费 Esc(stopPropagation 或 preventDefault);焦点意外落在
 * 弹层外时也先让弹层关闭,避免把正在编辑的窗口整个藏掉。
 */
function onGlobalKeydown(e: KeyboardEvent): void {
  if (route.value === 'quickadd') return
  if (isQuickCreateShortcut(e)) {
    e.preventDefault()
    // 弹层已打开时不再叠开新创建,保护未保存内容。
    if (document.querySelector('[role="dialog"]')) return
    window.dispatchEvent(new Event(QUICK_CREATE_EVENT))
    return
  }
  if (!shouldHideOnEscape(e)) return
  if (document.querySelector('[role="dialog"]')) return
  e.preventDefault()
  void window.api.window.mainHide().catch((err) => {
    showShortcutNotice(err instanceof Error ? err.message : String(err))
  })
}

function onHashChange(): void {
  route.value = getRoute()
  // 活动记录关闭时「时间」页签不存在;直接改 hash 进入该页也退回日程。
  if (!activityEnabled.value && route.value === 'time') {
    goTo('schedule')
    return
  }
  // 切换页签回到页首,避免从长页面(如设置)带着滚动位置进入下一页。
  window.scrollTo({ top: 0 })
  viewSlot.value?.scrollTo({ top: 0 })
}

onMounted(() => {
  window.addEventListener('hashchange', onHashChange)
  window.addEventListener('keydown', onGlobalKeydown)
  // 活动记录为可选功能:启动读取一次开关,关闭时隐藏对应入口。
  void loadActivityEnabled()
  // 启动 URL 可能停在已关闭的「时间」页(刷新/历史 hash),首次挂载也退回日程。
  if (!activityEnabled.value && route.value === 'time') goTo('schedule')

  offShortcutError = window.api.onShortcutError(showShortcutNotice)
  offMainShortcutError = window.api.onMainShortcutError(showShortcutNotice)
  // 快捷键在窗口创建时注册,事件可能早于 renderer 订阅;补读一次持久化错误。
  void Promise.all([
    window.api.settings.get('shortcutError').catch(() => null),
    window.api.settings.get('mainShortcutError').catch(() => null)
  ]).then(([shortcutError, mainShortcutError]) => {
    showShortcutNotice(shortcutError ?? mainShortcutError ?? '')
  })
})

onBeforeUnmount(() => {
  window.removeEventListener('hashchange', onHashChange)
  window.removeEventListener('keydown', onGlobalKeydown)
  offShortcutError?.()
  offMainShortcutError?.()
  if (noticeTimer) clearTimeout(noticeTimer)
})

// 关闭活动记录时,若正停在「时间」页(如旧链接/刷新前留在该页)则退回日程。
watch(activityEnabled, (on) => {
  if (!on && route.value === 'time') goTo('schedule')
})

const current = computed(() => ROUTES[route.value] ?? ROUTES[DEFAULT_ROUTE])
const showTabs = computed(
  () => current.value.tab && (!current.value.requiresActivity || activityEnabled.value)
)
const view = computed(() => current.value.component)

function goTo(r: string): void {
  location.hash = `#/${r}`
}
</script>

<template>
  <component v-if="route === 'quickadd'" :is="view" />
  <template v-else>
    <div class="app-shell">
      <div v-if="showTabs" class="tabs-bar">
        <nav class="tabs">
          <div class="tab-list">
            <button :class="{ active: route === 'schedule' }" @click="goTo('schedule')">
              日程
            </button>
            <button :class="{ active: route === 'main' }" @click="goTo('main')">待办</button>
            <button
              v-if="activityEnabled"
              :class="{ active: route === 'time' }"
              @click="goTo('time')"
            >
              时间
            </button>
            <button :class="{ active: route === 'journal' }" @click="goTo('journal')">日志</button>
            <button :class="{ active: route === 'settings' }" @click="goTo('settings')">
              设置
            </button>
          </div>
        </nav>
      </div>
      <div ref="viewSlot" class="view-slot">
        <component :is="view" />
      </div>
      <div v-if="shortcutNotice" class="shortcut-toast" role="status">
        <span>{{ shortcutNotice }}</span>
        <button class="toast-close" title="关闭" @click="dismissNotice">×</button>
      </div>
    </div>
  </template>
</template>

<style scoped>
.app-shell {
  display: flex;
  flex-direction: column;
  height: 100vh;
  overflow: hidden;
}
.view-slot {
  flex: 1;
  min-height: 0;
  overflow: auto;
}
.tabs-bar {
  position: sticky;
  top: 0;
  z-index: 20;
  background: var(--bg);
  border-bottom: 1px solid var(--border);
}
.tabs {
  display: flex;
  align-items: center;
  padding: 6px var(--page-x);
  max-width: var(--page-max);
  margin: 0 auto;
}
.tab-list {
  display: flex;
  gap: 4px;
}
.tabs button {
  border-bottom: 2px solid transparent;
  border-radius: 6px 6px 0 0;
  padding: 6px 14px;
  color: var(--muted);
  background: transparent;
  border-color: transparent;
}
.tabs button.active {
  color: var(--text);
  border-bottom-color: var(--accent);
}
.tabs button:hover {
  color: var(--text);
}
.shortcut-toast {
  position: fixed;
  top: 52px;
  left: 50%;
  z-index: 30;
  display: flex;
  align-items: center;
  gap: 10px;
  max-width: min(560px, calc(100vw - 32px));
  padding: 8px 12px;
  border: 1px solid var(--danger);
  border-radius: 8px;
  background: var(--panel);
  color: var(--danger);
  font-size: 12px;
  transform: translateX(-50%);
  box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
}
.toast-close {
  flex-shrink: 0;
  padding: 0 6px;
  background: transparent;
  border: none;
  color: var(--muted);
  font-size: 16px;
  line-height: 1;
}
.toast-close:hover {
  color: var(--text);
}
</style>
