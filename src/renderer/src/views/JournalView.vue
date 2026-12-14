<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { JournalEntry } from '@shared/types'
import { formatLocalShort, localDateString, weekdayShort } from '@shared/time'
import { parseLabels } from '@shared/labels'
import { addLocalDays, dayOfMonth, weekDates } from '@shared/schedule'
import {
  groupByDate,
  monthGrid,
  monthLabel,
  shiftMonth,
  visibleSlice
} from '@shared/journal-calendar'
import JournalEditor from '../components/JournalEditor.vue'
import { useErrorToast } from '../composables/useErrorToast'
import { useQuickCreate } from '../composables/useQuickCreate'
import { journalHead } from '../utils'

type ViewMode = 'day' | 'week' | 'month'

const MODE_KEY = 'herbie.journalViewMode'
const WEEK_VISIBLE = 3
const MONTH_VISIBLE = 2
const WEEK_HEADERS = ['周一', '周二', '周三', '周四', '周五', '周六', '周日']
const MODES: { id: ViewMode; label: string }[] = [
  { id: 'day', label: '日' },
  { id: 'week', label: '周' },
  { id: 'month', label: '月' }
]

function loadMode(): ViewMode {
  try {
    const raw = localStorage.getItem(MODE_KEY)
    if (raw === 'day' || raw === 'week' || raw === 'month') return raw
  } catch {
    // 存储禁用时回退日视图。
  }
  return 'day'
}

function todayLocal(): string {
  return localDateString(new Date().toISOString())
}

const entries = ref<JournalEntry[]>([])
const mode = ref<ViewMode>(loadMode())
const day = ref(todayLocal())
const now = ref(new Date())
const exporting = ref(false)
const lastExport = ref<string | null>(null)
const editorOpen = ref(false)
const editingEntry = ref<JournalEntry | null>(null)
const { errorMsg, showError } = useErrorToast()
let refreshSeq = 0
let tickTimer: ReturnType<typeof setInterval> | undefined

const today = computed(() => localDateString(now.value.toISOString()))
const weekDays = computed(() => weekDates(day.value))
const monthCells = computed(() => monthGrid(day.value))

/** 当前视图需要拉取的闭区间;日视图仍走单日命令。 */
const range = computed<{ from: string; to: string }>(() => {
  if (mode.value === 'month') {
    const cells = monthCells.value
    if (cells.length > 0) return { from: cells[0].date, to: cells[cells.length - 1].date }
  } else if (mode.value === 'week') {
    const days = weekDays.value
    return { from: days[0], to: days[6] }
  }
  return { from: day.value, to: day.value }
})

const byDate = computed(() => groupByDate(entries.value))
const dayEntries = computed(() => byDate.value[day.value] ?? [])

function countFor(date: string): number {
  return byDate.value[date]?.length ?? 0
}

function visibleFor(date: string, max: number): JournalEntry[] {
  return visibleSlice(byDate.value[date] ?? [], max).visible
}

function hiddenFor(date: string, max: number): number {
  return visibleSlice(byDate.value[date] ?? [], max).hidden
}

const rangeLabel = computed(() => {
  if (mode.value === 'month') return monthLabel(day.value)
  if (mode.value === 'week') {
    const days = weekDays.value
    return `${days[0].slice(5)} ${weekdayShort(days[0])} – ${days[6].slice(5)} ${weekdayShort(days[6])}`
  }
  return ''
})

async function refresh(): Promise<void> {
  const seq = ++refreshSeq
  const { from, to } = range.value
  try {
    const list =
      from === to
        ? await window.api.journal.list(from)
        : await window.api.journal.listRange(from, to)
    if (seq !== refreshSeq) return
    entries.value = list
  } catch (e) {
    if (seq === refreshSeq) showError(e)
  }
}

function shiftRange(delta: number): void {
  if (mode.value === 'day') {
    day.value = addLocalDays(day.value, delta)
  } else if (mode.value === 'week') {
    day.value = addLocalDays(day.value, delta * 7)
  } else {
    day.value = shiftMonth(day.value, delta)
  }
}

function goToday(): void {
  day.value = today.value
}

function setMode(next: ViewMode): void {
  mode.value = next
}

/**
 * 周/月视图点选日期:只切换焦点(选中日),停留在当前视图;
 * 需要查看该日完整列表时再切到「日」视图。
 */
function selectDay(date: string): void {
  day.value = date
}

function onDayInput(e: Event): void {
  const v = (e.target as HTMLInputElement).value
  if (v) day.value = v
}

function openCreate(): void {
  editingEntry.value = null
  editorOpen.value = true
}

/** 日志页 Ctrl+N:按当前选中日打开新建日志弹层。 */
useQuickCreate(openCreate)

function openEdit(e: JournalEntry): void {
  editingEntry.value = e
  editorOpen.value = true
}

async function remove(e: JournalEntry): Promise<void> {
  try {
    await window.api.journal.softDelete(e.id)
    await refresh()
  } catch (err) {
    showError(err)
  }
}

function labelList(e: JournalEntry): string[] {
  return parseLabels(e.body)
}

async function doExport(): Promise<void> {
  exporting.value = true
  const res = await window.api.journal.export(day.value)
  exporting.value = false
  lastExport.value = res.ok ? (res.path ?? '') : `失败：${res.error ?? ''}`
  setTimeout(() => (lastExport.value = null), 3000)
}

function onSaved(): void {
  void refresh()
}

// 只看拉取区间是否变化:周/月视图内切换焦点日期时复用已取回的数据,不重复请求。
watch(
  () => `${range.value.from}~${range.value.to}`,
  () => {
    void refresh()
  }
)

watch(mode, (next) => {
  try {
    localStorage.setItem(MODE_KEY, next)
  } catch {
    // 隐私模式 / 存储禁用时静默降级,切换本身仍可用。
  }
})

onMounted(() => {
  void refresh()
  tickTimer = setInterval(() => {
    now.value = new Date()
  }, 60000)
})

onBeforeUnmount(() => {
  if (tickTimer) clearInterval(tickTimer)
})
</script>

<template>
  <div class="page">
    <header class="page-header">
      <h1>日志</h1>
      <div class="page-actions">
        <div class="mode-switch" role="group" aria-label="日志视图">
          <button
            v-for="m in MODES"
            :key="m.id"
            :class="{ active: mode === m.id }"
            @click="setMode(m.id)"
          >
            {{ m.label }}
          </button>
        </div>
        <button class="primary" title="Ctrl+N" @click="openCreate">新建条目</button>
        <button :disabled="exporting" @click="doExport">
          {{ exporting ? '导出中…' : '导出所选日' }}
        </button>
      </div>
    </header>

    <div v-if="lastExport" class="toast">{{ lastExport }}</div>
    <div v-if="errorMsg" class="toast error-toast">{{ errorMsg }}</div>

    <section class="daybar">
      <button @click="shiftRange(-1)">‹</button>
      <input type="date" :value="day" @change="onDayInput" />
      <span class="date-weekday">{{ weekdayShort(day) }}</span>
      <button @click="shiftRange(1)">›</button>
      <button class="ghost" @click="goToday">今天</button>
      <span v-if="rangeLabel" class="range-label">{{ rangeLabel }}</span>
    </section>

    <section v-if="mode === 'day'" class="entries">
      <article v-for="e in dayEntries" :key="e.id" class="entry" @click="openEdit(e)">
        <div class="entry-head">
          <span class="entry-title">
            <span v-if="e.time" class="entry-time">{{ e.time }}</span>
            {{ journalHead(e) }}
          </span>
          <button class="danger sm" @click.stop="remove(e)">删除</button>
        </div>
        <pre v-if="e.title" class="entry-body">{{ e.body }}</pre>
        <div v-if="labelList(e).length" class="entry-labels">
          <span v-for="l in labelList(e)" :key="l" class="tag">#{{ l }}</span>
        </div>
        <div class="entry-meta">{{ formatLocalShort(e.createdAt) }}</div>
      </article>
      <p v-if="dayEntries.length === 0" class="muted empty">当日暂无日志</p>
    </section>

    <section v-else-if="mode === 'week'" class="week-view">
      <div class="week-grid">
        <article
          v-for="d in weekDays"
          :key="d"
          class="week-col"
          :class="{ today: d === today, selected: d === day }"
        >
          <button class="week-col-head" @click="selectDay(d)">
            <span class="wd">{{ weekdayShort(d) }}</span>
            <span class="dn">{{ dayOfMonth(d) }}</span>
          </button>
          <div class="week-col-body" @click="selectDay(d)">
            <button
              v-for="e in visibleFor(d, WEEK_VISIBLE)"
              :key="e.id"
              class="week-entry"
              @click.stop="openEdit(e)"
            >
              <span v-if="e.time" class="entry-time">{{ e.time }}</span>
              <span class="week-entry-title">{{ journalHead(e) }}</span>
            </button>
            <button
              v-if="hiddenFor(d, WEEK_VISIBLE) > 0"
              class="overflow-badge"
              :aria-label="`还有 ${hiddenFor(d, WEEK_VISIBLE)} 条日志`"
              :title="`还有 ${hiddenFor(d, WEEK_VISIBLE)} 条日志，切换到日视图查看`"
              @click.stop="selectDay(d)"
            >
              <span class="dot"></span>+{{ hiddenFor(d, WEEK_VISIBLE) }}
            </button>
            <p v-if="countFor(d) === 0" class="week-empty muted">—</p>
          </div>
        </article>
      </div>
    </section>

    <section v-else class="month-view">
      <div class="month-head">
        <span v-for="w in WEEK_HEADERS" :key="w" class="month-weekday">{{ w }}</span>
      </div>
      <div class="month-grid">
        <article
          v-for="cell in monthCells"
          :key="cell.date"
          class="month-cell"
          :class="{
            outside: !cell.inMonth,
            today: cell.date === today,
            selected: cell.date === day
          }"
          role="button"
          tabindex="0"
          :aria-label="`${cell.date} ${weekdayShort(cell.date)}，${countFor(cell.date)} 条日志`"
          :aria-pressed="cell.date === day"
          @click="selectDay(cell.date)"
          @keydown.enter="selectDay(cell.date)"
          @keydown.space.prevent="selectDay(cell.date)"
        >
          <div class="month-cell-head">
            <span class="dn">{{ dayOfMonth(cell.date) }}</span>
            <span class="wd">{{ weekdayShort(cell.date) }}</span>
          </div>
          <div class="month-entries">
            <button
              v-for="e in visibleFor(cell.date, MONTH_VISIBLE)"
              :key="e.id"
              class="month-entry"
              @click.stop="openEdit(e)"
              @keydown.stop
            >
              <span v-if="e.time" class="entry-time">{{ e.time }}</span>
              <span class="month-entry-title">{{ journalHead(e) }}</span>
            </button>
            <button
              v-if="hiddenFor(cell.date, MONTH_VISIBLE) > 0"
              class="overflow-badge"
              :aria-label="`还有 ${hiddenFor(cell.date, MONTH_VISIBLE)} 条日志`"
              :title="`还有 ${hiddenFor(cell.date, MONTH_VISIBLE)} 条日志，切换到日视图查看`"
              @click.stop="selectDay(cell.date)"
              @keydown.stop
            >
              <span class="dot"></span>+{{ hiddenFor(cell.date, MONTH_VISIBLE) }}
            </button>
          </div>
          <span
            v-if="countFor(cell.date)"
            class="month-dot"
            :title="`${countFor(cell.date)} 条日志`"
          >
            <span class="dot"></span>{{ countFor(cell.date) }}
          </span>
        </article>
      </div>
    </section>

    <JournalEditor
      v-if="editorOpen"
      :entry="editingEntry"
      :default-date="day"
      @saved="onSaved"
      @close="editorOpen = false"
    />
  </div>
</template>

<style scoped>
.page-actions {
  flex-wrap: wrap;
  justify-content: flex-end;
}
.mode-switch {
  display: flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--panel);
}
.mode-switch button {
  padding: 3px 10px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--muted);
  font-size: 12px;
}
.mode-switch button.active {
  background: var(--accent);
  color: #fff;
}
.range-label {
  color: var(--muted);
  font-size: 12px;
}
.date-weekday {
  min-width: 2.4em;
  color: var(--muted);
  font-size: 12px;
  text-align: center;
}
.entries {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.entry {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 10px 12px;
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.entry:hover {
  border-color: var(--accent);
}
.entry-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.entry-title {
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.entry-time {
  font-family: ui-monospace, monospace;
  font-size: 11px;
  color: #b58cff;
  margin-right: 4px;
  flex-shrink: 0;
}
.entry-body {
  margin: 0;
  font-family: inherit;
  font-size: 13px;
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--text);
  max-height: 320px;
  overflow: auto;
}
.entry-labels {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.tag {
  background: var(--panel-2);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 1px 8px;
  font-size: 11px;
  color: var(--muted);
}
.entry-meta {
  font-size: 11px;
  color: var(--muted);
}
.sm {
  padding: 2px 8px;
  font-size: 12px;
  flex-shrink: 0;
}

/* 周视图:7 列按天铺开;窄屏横向滚动而不是把每列压到不可读。 */
.week-grid {
  display: grid;
  grid-auto-flow: column;
  grid-auto-columns: minmax(128px, 1fr);
  gap: 6px;
  overflow-x: auto;
  padding-bottom: 4px;
}
.week-col {
  display: flex;
  flex-direction: column;
  min-height: 220px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--panel);
  overflow: hidden;
}
.week-col.today {
  border-color: var(--accent);
}
.week-col.selected {
  background: var(--accent-soft);
}
.week-col-head {
  display: flex;
  align-items: baseline;
  justify-content: center;
  gap: 5px;
  width: 100%;
  padding: 6px 4px;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  background: transparent;
  color: var(--muted);
}
.week-col.today .week-col-head {
  color: var(--accent);
}
.week-col-head .dn {
  color: var(--text);
  font-size: 15px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.week-col.today .dn {
  color: var(--accent);
}
.week-col-body {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 3px;
  align-items: stretch;
  padding: 5px;
  cursor: pointer;
  min-height: 0;
}
.week-entry {
  display: flex;
  align-items: baseline;
  gap: 4px;
  width: 100%;
  padding: 3px 5px;
  border: none;
  border-radius: 5px;
  background: var(--panel-2);
  text-align: left;
  min-width: 0;
}
.week-entry:hover {
  background: var(--accent-soft);
}
.week-entry-title {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  color: var(--text);
}
.week-empty {
  margin: 0;
  text-align: center;
  padding: 8px 0;
}
.overflow-badge {
  display: inline-flex;
  align-items: center;
  align-self: flex-start;
  gap: 4px;
  padding: 2px 8px;
  border: 1px solid var(--danger);
  border-radius: 10px;
  background: rgba(255, 107, 107, 0.12);
  color: var(--danger);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}
.overflow-badge:hover {
  background: rgba(255, 107, 107, 0.22);
}
.dot {
  display: inline-block;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--danger);
  flex-shrink: 0;
}

/* 月视图:固定 6×7 网格,补位格淡化但仍可点选。 */
.month-head,
.month-grid {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 4px;
}
.month-head {
  margin-bottom: 4px;
}
.month-weekday {
  padding: 3px 0;
  text-align: center;
  color: var(--muted);
  font-size: 11px;
}
.month-cell {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-height: 92px;
  padding: 5px 6px;
  border: 1px solid var(--border);
  border-radius: 7px;
  background: var(--panel);
  cursor: pointer;
  overflow: hidden;
  outline: none;
}
.month-cell:hover,
.month-cell:focus-visible {
  border-color: var(--accent);
}
.month-cell.outside {
  opacity: 0.45;
}
.month-cell.today {
  border-color: var(--accent);
}
.month-cell.selected {
  background: var(--accent-soft);
}
.month-cell-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 4px;
}
.month-cell-head .dn {
  color: var(--text);
  font-size: 13px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.month-cell.today .dn {
  color: var(--accent);
}
.month-cell-head .wd {
  color: var(--muted);
  font-size: 10px;
}
.month-entries {
  display: flex;
  min-height: 0;
  flex-direction: column;
  gap: 2px;
  overflow: hidden;
}
.month-entry {
  display: block;
  width: 100%;
  padding: 1px 3px;
  border: none;
  border-radius: 3px;
  background: transparent;
  text-align: left;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11px;
  color: var(--text);
}
.month-entry:hover {
  background: var(--panel-2);
}
.month-entry-title {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.month-dot {
  display: none;
  align-items: center;
  align-self: flex-start;
  gap: 3px;
  color: var(--danger);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

/* 窄屏下月格放不下条目文本:隐藏预览,只保留红点 + 条数。 */
@media (max-width: 720px) {
  .month-cell {
    min-height: 56px;
    padding: 4px;
  }
  .month-entries {
    display: none;
  }
  .month-dot {
    display: inline-flex;
  }
  .month-weekday {
    font-size: 10px;
  }
}
</style>
