<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import ListView from './views/ListView.vue'
import ScheduleView from './views/ScheduleView.vue'
import TimeView from './views/TimeView.vue'
import JournalView from './views/JournalView.vue'
import SettingsView from './views/SettingsView.vue'
import QuickAddView from './views/QuickAddView.vue'
import { activityEnabled, loadActivityEnabled } from './composables/useActivityEnabled'

const route = ref(getRoute())
const viewSlot = ref<HTMLElement | null>(null)

function getRoute(): string {
  const h = location.hash.replace(/^#\/?/, '')
  // 日程是默认首页(日程以本地自然日为锚点,ADR 0006)。
  return h || 'schedule'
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
  // 活动记录为可选功能:启动读取一次开关,关闭时隐藏对应入口。
  void loadActivityEnabled()
  // 启动 URL 可能停在已关闭的「时间」页(刷新/历史 hash),首次挂载也退回日程。
  if (!activityEnabled.value && route.value === 'time') goTo('schedule')
})

// 关闭活动记录时,若正停在「时间」页(如旧链接/刷新前留在该页)则退回日程。
watch(activityEnabled, (on) => {
  if (!on && route.value === 'time') goTo('schedule')
})

const showTabs = computed(
  () =>
    (route.value === 'main' ||
      route.value === 'schedule' ||
      route.value === 'time' ||
      route.value === 'journal' ||
      route.value === 'settings') &&
    (route.value !== 'time' || activityEnabled.value)
)

const view = computed(() => {
  if (route.value === 'quickadd') return QuickAddView
  if (route.value === 'settings') return SettingsView
  if (route.value === 'schedule') return ScheduleView
  if (route.value === 'time') return TimeView
  if (route.value === 'journal') return JournalView
  return ListView
})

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
</style>
