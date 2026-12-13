<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { JournalEntry, Segment, Todo } from '@shared/types'
import { localDateString } from '@shared/time'
import {
  addLocalDays,
  dayOfMonth,
  formatPlanLabel,
  gridRangeIncluding,
  isSlotOverdue,
  layoutDay,
  minutesToTime,
  moveRangeTo,
  shouldFollowTodayOnOpen,
  timeToMinutes,
  weekDates,
  weekdayLabel,
  SNAP_MINUTES,
  type MinuteRange
} from '@shared/schedule'
import { actualMsByTodo, aggregateDaySegments, placeJournals } from '@shared/timeline'
import { groupItems, isActivationKey, isComposingKeyboardEvent, journalHead } from '../utils'
import { useAddTodo } from '../composables/useAddTodo'
import { activityEnabled } from '../composables/useActivityEnabled'
import { useQuickCreate } from '../composables/useQuickCreate'
import {
  clampPxPerMin,
  MIN_ACTUAL_BLOCK_PX,
  MIN_BLOCK_PX,
  PX_PER_MIN,
  topFor,
  zoomedPxPerMin
} from '../timeline-geometry'
import ScheduleEditor from '../components/ScheduleEditor.vue'
import SegmentEditor from '../components/SegmentEditor.vue'
import JournalEditor from '../components/JournalEditor.vue'
import DayTimeline from '../components/DayTimeline.vue'
import PlanTrack from '../components/PlanTrack.vue'
import ActualTrack from '../components/ActualTrack.vue'
import JournalTrack from '../components/JournalTrack.vue'

// 日程页只做编排:状态、取数、拖拽/改期、弹层开关;三轨渲染在各自组件里,
// 聚合与布局规则在 `shared/timeline.ts` / `shared/schedule.ts`(可纯函数测试)。
const SNAP = SNAP_MINUTES
type NarrowTrack = 'plan' | 'actual' | 'journal'

const day = ref(todayLocal())
/** 用户是否仍停留在「今天」(手动切到其他日期后为 false),用于跨天打开窗口时跟随。 */
const followToday = ref(true)
const weekTodos = ref<Todo[]>([])
const allTodos = ref<Todo[]>([])
const segments = ref<Segment[]>([])
const journals = ref<JournalEntry[]>([])

const editingTodo = ref<Todo | null>(null)
const editingSegment = ref<Segment | null>(null)
const editingJournal = ref<JournalEntry | null>(null)

const now = ref(new Date())
const ZOOM_STORAGE_KEY = 'herbie.timelinePxPerMin'

function loadPxPerMin(): number {
  try {
    const raw = localStorage.getItem(ZOOM_STORAGE_KEY)
    const value = raw === null ? NaN : Number(raw)
    return Number.isFinite(value) ? clampPxPerMin(value) : PX_PER_MIN
  } catch {
    return PX_PER_MIN
  }
}

/** 时间轴像素刻度:Ctrl+滚轮缩放,默认 0.8px/分钟;上次缩放值记在 localStorage。 */
const pxPerMin = ref(loadPxPerMin())
const zoomLabel = computed(() => `${(pxPerMin.value / PX_PER_MIN).toFixed(1)}×`)

watch(pxPerMin, (value) => {
  try {
    localStorage.setItem(ZOOM_STORAGE_KEY, String(value))
  } catch {
    // 隐私模式 / 存储禁用时静默降级,缩放本身仍可用。
  }
})

function resetZoom(): void {
  pxPerMin.value = PX_PER_MIN
}
const narrow = ref(false)
const narrowTrack = ref<NarrowTrack>('plan')
const hideIdle = ref(false)
const errorMsg = ref<string | null>(null)
const journalDraftOpen = ref(false)

const newTodoTitle = ref('')
const addTitleInput = ref<HTMLInputElement | null>(null)
const { adding: addAdding, shaking: addShaking, submit: submitTodo } = useAddTodo(newTodoTitle)

const dragId = ref<string | null>(null)
const dragDuration = ref(60)
/** 拖拽经过时间轴时的指针分钟数(尚未吸附);用于渲染落位占位。 */
const dragOverMin = ref<number | null>(null)
/** 从时间块开始拖动时的抓取偏移(分钟):指针距块顶的距离,落位时保持不变。 */
const dragGrabOffsetMin = ref(0)
const timelineScrollEl = ref<HTMLElement | null>(null)
const draftRange = ref<MinuteRange | null>(null)
const draftBusy = ref(false)

let tickTimer: ReturnType<typeof setInterval> | undefined
let errorTimer: ReturnType<typeof setTimeout> | undefined
let mediaQuery: MediaQueryList | null = null
let offTodos: (() => void) | null = null
let refreshSeq = 0
let segmentsRequest = 0
let disposed = false

function todayLocal(): string {
  return localDateString(new Date().toISOString())
}

const today = computed(() => localDateString(now.value.toISOString()))
const week = computed(() => weekDates(day.value))
const weekStart = computed(() => week.value[0])
const weekEnd = computed(() => week.value[6])

const dayTodos = computed(() => weekTodos.value.filter((t) => t.plannedDate === day.value))
const untimedTodos = computed(() => dayTodos.value.filter((t) => !isTimed(t)))
const todoTitles = computed<Record<string, string>>(() => {
  const map: Record<string, string> = {}
  for (const t of allTodos.value) map[t.id] = t.title
  return map
})

const planBlocks = computed(() => layoutDay(dayTodos.value, MIN_BLOCK_PX / pxPerMin.value))
/** 落位占位与真正写入共用 `moveRangeTo`,所见即所得。 */
const dropPreview = computed<MinuteRange | null>(() =>
  dragId.value !== null && dragOverMin.value !== null
    ? moveRangeTo(dragOverMin.value, dragGrabOffsetMin.value, dragDuration.value, SNAP)
    : null
)
const actualMs = computed(() => actualMsByTodo(segments.value, now.value))
const actualBlocks = computed(() =>
  aggregateDaySegments(
    segments.value,
    todoTitles.value,
    day.value,
    now.value,
    MIN_ACTUAL_BLOCK_PX / pxPerMin.value
  )
)
const visibleActualBlocks = computed(() =>
  hideIdle.value ? actualBlocks.value.filter((b) => !b.idle) : actualBlocks.value
)
const journalPlacement = computed(() => placeJournals(journals.value))
const timedJournals = computed(() => journalPlacement.value.timed)
const untimedJournals = computed(() => journalPlacement.value.untimed)

const nowMinutes = computed(() => now.value.getHours() * 60 + now.value.getMinutes())
/** 网格纳入的「此刻」:进入页面/切日/回前台时快照,停留期间不随分钟移动,避免 06:00 跳变。 */
const gridNowMin = ref<number | null>(null)

function syncGridNow(): void {
  gridNowMin.value = day.value === today.value ? nowMinutes.value : null
}

const range = computed(() =>
  gridRangeIncluding(
    [
      ...planBlocks.value.map((b) => ({ startMin: b.startMin, endMin: b.endMin })),
      ...visibleActualBlocks.value.map((b) => ({ startMin: b.startMin, endMin: b.endMin })),
      ...timedJournals.value.map((t) => ({ startMin: t.startMin, endMin: t.startMin }))
    ],
    // 今天进入时把此刻纳入网格:凌晨也画得出当前时间线;看其他日期则不加。
    gridNowMin.value
  )
)
const nowLineTop = computed(() => {
  if (day.value !== today.value) return null
  return topFor(nowMinutes.value, range.value, pxPerMin.value)
})

const showPlan = computed(() => !narrow.value || narrowTrack.value === 'plan')
const showActual = computed(
  () => activityEnabled.value && (!narrow.value || narrowTrack.value === 'actual')
)
const showJournal = computed(() =>
  narrow.value ? narrowTrack.value === 'journal' : timedJournals.value.length > 0
)

const actualEmptyHint = computed(() => {
  if (actualBlocks.value.length > 0 && visibleActualBlocks.value.length === 0) {
    return '已隐藏空闲片段'
  }
  return '当日暂无活动片段'
})

const dayCounts = computed<Record<string, number>>(() => {
  const out: Record<string, number> = {}
  for (const t of weekTodos.value) {
    if (t.completedAt || !t.plannedDate) continue
    out[t.plannedDate] = (out[t.plannedDate] ?? 0) + 1
  }
  return out
})

// 右侧展示完整待办列表(未完成在前、已完成在后),拖拽任意条目即可安排/改期。
const groupedTodos = computed(() => groupItems(allTodos.value))
const visibleTodos = computed(() => [...groupedTodos.value.pending, ...groupedTodos.value.done])

function isTimed(t: Todo): boolean {
  const start = timeToMinutes(t.plannedStart)
  const end = timeToMinutes(t.plannedEnd)
  return start !== null && end !== null && end > start
}

function isOverdue(t: Todo): boolean {
  return isSlotOverdue(t, now.value)
}

function planLabel(t: Todo): string {
  return formatPlanLabel(t, today.value)
}

function flashError(e: unknown): void {
  errorMsg.value = e instanceof Error ? e.message : String(e)
  if (errorTimer) clearTimeout(errorTimer)
  errorTimer = setTimeout(() => (errorMsg.value = null), 4000)
}

async function refresh(): Promise<void> {
  const seq = ++refreshSeq
  // 片段请求单独编号:每分钟只刷片段时,避免旧的全量响应覆盖新片段。
  const segReq = ++segmentsRequest
  try {
    const daySegments = activityEnabled.value
      ? window.api.segments.list(day.value)
      : Promise.resolve<Segment[]>([])
    const [scheduled, all, segmentsOfDay, dayJournals] = await Promise.all([
      window.api.todos.scheduled(weekStart.value, weekEnd.value),
      window.api.todos.list(),
      daySegments,
      window.api.journal.list(day.value)
    ])
    if (seq !== refreshSeq || disposed) return
    weekTodos.value = scheduled
    allTodos.value = all
    if (segReq === segmentsRequest) segments.value = segmentsOfDay
    journals.value = dayJournals
  } catch (e) {
    if (seq === refreshSeq && !disposed) flashError(e)
  }
}

/** 每分钟只刷新实际轨片段:待办/日志由事件与操作驱动,无需整表重拉。 */
async function refreshSegments(): Promise<void> {
  if (!activityEnabled.value) return
  const req = ++segmentsRequest
  try {
    const list = await window.api.segments.list(day.value)
    if (req !== segmentsRequest || disposed) return
    segments.value = list
  } catch (e) {
    if (req === segmentsRequest && !disposed) flashError(e)
  }
}

function shiftDay(delta: number): void {
  day.value = addLocalDays(day.value, delta)
}

function goToday(): void {
  day.value = today.value
}

function selectDay(d: string): void {
  day.value = d
}

function onDayInput(e: Event): void {
  const v = (e.target as HTMLInputElement).value
  if (v) day.value = v
}

function openTodo(t: Todo): void {
  editingTodo.value = t
}

function onTodoKeydown(t: Todo, e: KeyboardEvent): void {
  if (e.target !== e.currentTarget) return
  if (isActivationKey(e)) {
    e.preventDefault()
    openTodo(t)
  }
}

function onJournalKeydown(e: JournalEntry, ev: KeyboardEvent): void {
  if (ev.target !== ev.currentTarget) return
  if (isActivationKey(ev)) {
    ev.preventDefault()
    openJournal(e)
  }
}

function openSegment(s: Segment): void {
  editingSegment.value = s
}

function openJournal(e: JournalEntry): void {
  editingJournal.value = e
}

function openJournalCreate(): void {
  journalDraftOpen.value = true
}

async function focusAddTodo(): Promise<void> {
  await nextTick()
  addTitleInput.value?.scrollIntoView({ block: 'center' })
  addTitleInput.value?.focus()
  addTitleInput.value?.select()
}

/** 日程页归入待办类页签:Ctrl+N 聚焦右侧「添加待办」,不另开弹层。 */
useQuickCreate(() => {
  void focusAddTodo()
})

async function submitAddTodo(): Promise<void> {
  try {
    const created = await submitTodo()
    if (!created) return
    await refresh()
    await focusAddTodo()
  } catch (e) {
    flashError(e)
  }
}

function onAddTodoKeydown(e: KeyboardEvent): void {
  if (isComposingKeyboardEvent(e)) return
  if (e.key === 'Enter') {
    e.preventDefault()
    void submitAddTodo()
  }
}

function findTodo(id: string): Todo | undefined {
  return weekTodos.value.find((t) => t.id === id) ?? allTodos.value.find((t) => t.id === id)
}

async function assign(
  id: string,
  slot: { plannedDate: string | null; plannedStart: string | null; plannedEnd: string | null }
): Promise<void> {
  try {
    await window.api.todos.schedule(id, slot)
    await refresh()
  } catch (e) {
    flashError(e)
  }
}

async function toggleDone(t: Todo): Promise<void> {
  try {
    await window.api.todos.toggle(t.id, !t.completedAt)
    await refresh()
  } catch (e) {
    flashError(e)
  }
}

function onDragStart(t: Todo, e: DragEvent, grabOffsetMin = 0): void {
  dragId.value = t.id
  dragOverMin.value = null
  dragGrabOffsetMin.value = Number.isFinite(grabOffsetMin) ? grabOffsetMin : 0
  const start = timeToMinutes(t.plannedStart)
  const end = timeToMinutes(t.plannedEnd)
  dragDuration.value = start !== null && end !== null && end > start ? end - start : 60
  if (e.dataTransfer) {
    e.dataTransfer.effectAllowed = 'move'
    e.dataTransfer.setData('text/plain', t.id)
  }
}

function onDragEnd(): void {
  dragId.value = null
  dragOverMin.value = null
  dragGrabOffsetMin.value = 0
}

/** 拖拽经过时间轴:只有自家拖拽(有 dragId)才显示占位,外部文件拖入不显示。 */
function onDragOverMinutes(minutes: number | null): void {
  dragOverMin.value = dragId.value !== null ? minutes : null
}

async function onTimelineDrop(minutes: number): Promise<void> {
  const id = dragId.value
  const grabOffsetMin = dragGrabOffsetMin.value
  dragId.value = null
  dragOverMin.value = null
  dragGrabOffsetMin.value = 0
  if (!id) return
  const { startMin, endMin } = moveRangeTo(minutes, grabOffsetMin, dragDuration.value, SNAP)
  await assign(id, {
    plannedDate: day.value,
    plannedStart: minutesToTime(startMin),
    plannedEnd: minutesToTime(endMin)
  })
}

async function onUntimedDrop(e: DragEvent): Promise<void> {
  e.preventDefault()
  const id = dragId.value
  dragId.value = null
  if (!id) return
  await assign(id, { plannedDate: day.value, plannedStart: null, plannedEnd: null })
}

async function onWeekDrop(target: string, e: DragEvent): Promise<void> {
  e.preventDefault()
  const id = dragId.value
  dragId.value = null
  if (!id) return
  const t = findTodo(id)
  const keepTime = t ? isTimed(t) : false
  await assign(id, {
    plannedDate: target,
    plannedStart: keepTime ? t!.plannedStart : null,
    plannedEnd: keepTime ? t!.plannedEnd : null
  })
  day.value = target
}

async function onReschedule(todo: Todo, startMin: number, endMin: number): Promise<void> {
  await assign(todo.id, {
    plannedDate: day.value,
    plannedStart: minutesToTime(startMin),
    plannedEnd: minutesToTime(endMin)
  })
}

/** 时间轴空白处拖出一个时间段:先记为草稿范围,由计划轨里的输入框确认标题。 */
function onSelectRange(startMin: number, endMin: number): void {
  draftRange.value = { startMin, endMin }
}

function cancelDraft(): void {
  draftRange.value = null
}

/** 创建 + 安排分两步走;安排失败时软删除刚建的待办,避免留下无日程的孤儿条目。 */
async function createDraftTodo(title: string): Promise<void> {
  const slot = draftRange.value
  if (!slot || draftBusy.value) return
  draftBusy.value = true
  try {
    const todo = await window.api.todos.create({ title, detail: '' })
    try {
      await window.api.todos.schedule(todo.id, {
        plannedDate: day.value,
        plannedStart: minutesToTime(slot.startMin),
        plannedEnd: minutesToTime(slot.endMin)
      })
    } catch (e) {
      await window.api.todos.softDelete(todo.id).catch(() => undefined)
      throw e
    }
    draftRange.value = null
    await refresh()
  } catch (e) {
    flashError(e)
  } finally {
    draftBusy.value = false
  }
}

function onEditorUpdated(): void {
  void refresh()
}

function onChildSaved(): void {
  void refresh()
}

function onMediaChange(): void {
  narrow.value = mediaQuery?.matches ?? false
}

function onVisibility(): void {
  if (document.hidden) return
  now.value = new Date()
  // 跨天:隐藏/最小化期间日期翻页,且此前停留在「今天」→ 打开窗口时切到新的一天,
  // watch(day) 会刷新数据并滚动到当前时间。
  if (shouldFollowTodayOnOpen(followToday.value, day.value, today.value)) {
    day.value = today.value
    return
  }
  // 从托盘/最小化回来等同一次「打开」:时间线的当前位置若已滚出视野,重新定位。
  void refresh().then(async () => {
    if (disposed) return
    syncGridNow()
    await nextTick()
    if (!disposed) revealCurrentTime()
  })
}

/** 回到前台时当前时刻不在可视范围内才滚动,已在视野内则不动,避免打断正在看的时段。 */
function revealCurrentTime(): void {
  if (day.value !== today.value) return
  const el = timelineScrollEl.value
  if (!el) return
  const top = topFor(nowMinutes.value, range.value, pxPerMin.value)
  if (top >= el.scrollTop && top <= el.scrollTop + el.clientHeight) return
  scrollToCurrentTime()
}

/**
 * Ctrl+滚轮缩放时间轴:按指针下的时刻锚定,缩放后该时刻仍停在指针处。
 * 只在按住 Ctrl 时接管滚轮,普通滚轮保持滚动行为。
 */
async function onTimelineWheel(e: WheelEvent): Promise<void> {
  if (!e.ctrlKey) return
  const el = timelineScrollEl.value
  const area = el?.querySelector<HTMLElement>('.area')
  if (!el || !area) return
  e.preventDefault()
  const oldPx = pxPerMin.value
  const delta = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaMode === 2 ? e.deltaY * 100 : e.deltaY
  const nextPx = zoomedPxPerMin(oldPx, delta)
  if (nextPx === oldPx) return
  const anchorMin = range.value.startMin + (e.clientY - area.getBoundingClientRect().top) / oldPx
  const nextScrollTop = el.scrollTop + (anchorMin - range.value.startMin) * (nextPx - oldPx)
  pxPerMin.value = nextPx
  // 等新的网格高度生效再定位,否则会被旧内容高度夹住。
  await nextTick()
  el.scrollTop = nextScrollTop
}

/** 打开/切日/回到前台时把当前时刻放进时间线可视范围(约上 1/3 处);查看其他日期则回到顶部。 */
function scrollToCurrentTime(): void {
  const el = timelineScrollEl.value
  if (!el) return
  if (day.value !== today.value) {
    el.scrollTop = 0
    return
  }
  const target = topFor(nowMinutes.value, range.value, pxPerMin.value) - el.clientHeight * 0.35
  const max = Math.max(0, el.scrollHeight - el.clientHeight)
  el.scrollTop = Math.min(Math.max(0, target), max)
}

watch(day, async (d) => {
  followToday.value = d === today.value
  draftRange.value = null
  await refresh()
  if (disposed) return
  syncGridNow()
  await nextTick()
  scrollToCurrentTime()
})

// 活动记录开关变化:关闭时清空实际轨并退回「计划」;重新开启时补拉当天片段。
watch(activityEnabled, async (on) => {
  if (!on) {
    segments.value = []
    if (narrowTrack.value === 'actual') narrowTrack.value = 'plan'
    return
  }
  await refresh()
})

onMounted(async () => {
  mediaQuery = window.matchMedia('(max-width: 899px)')
  narrow.value = mediaQuery.matches
  mediaQuery.addEventListener('change', onMediaChange)
  document.addEventListener('visibilitychange', onVisibility)
  offTodos = window.api.todos.onChanged(() => {
    void refresh()
  })
  await refresh()
  if (disposed) return
  syncGridNow()
  await nextTick()
  scrollToCurrentTime()
  tickTimer = setInterval(() => {
    if (document.hidden) return
    now.value = new Date()
    void refreshSegments()
  }, 60000)
})

onBeforeUnmount(() => {
  disposed = true
  if (tickTimer) clearInterval(tickTimer)
  if (errorTimer) clearTimeout(errorTimer)
  mediaQuery?.removeEventListener('change', onMediaChange)
  document.removeEventListener('visibilitychange', onVisibility)
  if (offTodos) offTodos()
})
</script>

<template>
  <div class="page page--fixed">
    <header class="page-header">
      <h1>日程</h1>
      <div class="page-actions">
        <button :disabled="addAdding" title="Ctrl+N" @click="focusAddTodo">+ 待办</button>
        <button class="primary" @click="openJournalCreate">+ 日志</button>
      </div>
    </header>

    <div v-if="errorMsg" class="toast error-toast">{{ errorMsg }}</div>

    <section class="dayrow">
      <div class="date-controls">
        <button class="nav-btn" title="前一天" @click="shiftDay(-1)">‹</button>
        <input class="date-input" type="date" :value="day" @change="onDayInput" />
        <span class="date-weekday">{{ weekdayLabel(day) }}</span>
        <button class="nav-btn" title="后一天" @click="shiftDay(1)">›</button>
        <button class="ghost" @click="goToday">今天</button>
        <button
          class="ghost zoom-btn"
          :title="`Ctrl+滚轮缩放时间轴，当前 ${zoomLabel}，点击恢复默认`"
          @click="resetZoom"
        >
          {{ zoomLabel }}
        </button>
      </div>

      <div class="weekstrip">
        <button
          v-for="d in week"
          :key="d"
          class="weekday"
          :class="{ active: d === day, today: d === today }"
          @click="selectDay(d)"
          @dragover.prevent
          @drop="onWeekDrop(d, $event)"
        >
          <span class="wd">{{ weekdayLabel(d) }}</span>
          <span class="dn">{{ dayOfMonth(d) }}</span>
          <span v-if="dayCounts[d]" class="count">{{ dayCounts[d] }}</span>
        </button>
      </div>

      <label v-if="activityEnabled" class="idle-toggle">
        <input v-model="hideIdle" type="checkbox" />
        <span>隐藏空闲</span>
      </label>
    </section>

    <div class="board">
      <section class="day-panel">
        <div v-if="narrow" class="segmented">
          <button :class="{ active: narrowTrack === 'plan' }" @click="narrowTrack = 'plan'">
            计划
          </button>
          <button
            v-if="activityEnabled"
            :class="{ active: narrowTrack === 'actual' }"
            @click="narrowTrack = 'actual'"
          >
            实际
          </button>
          <button :class="{ active: narrowTrack === 'journal' }" @click="narrowTrack = 'journal'">
            日志
          </button>
        </div>

        <div ref="timelineScrollEl" class="timeline-scroll" @wheel="onTimelineWheel">
          <DayTimeline
            :range="range"
            :px-per-min="pxPerMin"
            :now-line-top="nowLineTop"
            :show-plan="showPlan"
            :show-actual="showActual"
            :show-journal="showJournal"
            @drop-minutes="onTimelineDrop"
            @drag-over-minutes="onDragOverMinutes"
          >
            <template #plan>
              <PlanTrack
                :blocks="planBlocks"
                :actual-ms="actualMs"
                :range="range"
                :px-per-min="pxPerMin"
                :now="now"
                :draft="draftRange"
                :draft-busy="draftBusy"
                :drop-preview="dropPreview"
                @open="openTodo"
                @drag-start="onDragStart"
                @drag-end="onDragEnd"
                @reschedule="onReschedule"
                @select-range="onSelectRange"
                @create-draft="createDraftTodo"
                @cancel-draft="cancelDraft"
              />
            </template>
            <template #actual>
              <ActualTrack
                :blocks="visibleActualBlocks"
                :range="range"
                :px-per-min="pxPerMin"
                :empty-hint="actualEmptyHint"
                @open-segment="openSegment"
              />
            </template>
            <template #journal>
              <JournalTrack
                :items="timedJournals"
                :range="range"
                :px-per-min="pxPerMin"
                :narrow="narrow"
                @open="openJournal"
              />
            </template>
          </DayTimeline>
        </div>
      </section>

      <aside class="side-panel">
        <section class="untimed-zone panel" @dragover.prevent @drop="onUntimedDrop">
          <h2>全天 / 未定时间</h2>
          <div class="untimed-list">
            <article
              v-for="t in untimedTodos"
              :key="t.id"
              class="untimed-item"
              :class="{ done: !!t.completedAt, overdue: isOverdue(t) }"
              draggable="true"
              role="button"
              tabindex="0"
              @dragstart="onDragStart(t, $event)"
              @dragend="onDragEnd"
              @click="openTodo(t)"
              @keydown="onTodoKeydown(t, $event)"
            >
              <input
                class="check"
                type="checkbox"
                :checked="!!t.completedAt"
                @click.stop="toggleDone(t)"
              />
              <span class="title" :class="{ strikethrough: !!t.completedAt }">{{ t.title }}</span>
              <span v-if="isOverdue(t)" class="overdue-tag">超期</span>
            </article>
            <article
              v-for="e in untimedJournals"
              :key="e.id"
              class="untimed-item journal"
              role="button"
              tabindex="0"
              @click="openJournal(e)"
              @keydown="onJournalKeydown(e, $event)"
            >
              <span class="kind">日志</span>
              <span class="title">{{ journalHead(e) }}</span>
            </article>
            <p v-if="untimedTodos.length === 0 && untimedJournals.length === 0" class="muted hint">
              把待办拖到这里，安排到当天
            </p>
          </div>
        </section>

        <section class="todos-panel panel">
          <h2>
            待办 <span class="total">{{ allTodos.length }}</span>
          </h2>
          <section class="add-todo" :class="{ shake: addShaking }">
            <input
              ref="addTitleInput"
              v-model="newTodoTitle"
              spellcheck="false"
              placeholder="添加待办，回车提交（Ctrl+N）"
              @keydown="onAddTodoKeydown"
            />
          </section>
          <div class="todos-scroll">
            <article
              v-for="t in visibleTodos"
              :key="t.id"
              class="todo-item"
              :class="{ done: !!t.completedAt, overdue: !t.completedAt && isOverdue(t) }"
              draggable="true"
              role="button"
              tabindex="0"
              @dragstart="onDragStart(t, $event)"
              @dragend="onDragEnd"
              @click="openTodo(t)"
              @keydown="onTodoKeydown(t, $event)"
            >
              <input
                class="check"
                type="checkbox"
                :checked="!!t.completedAt"
                @click.stop="toggleDone(t)"
              />
              <div class="todo-main">
                <div class="todo-title" :class="{ strikethrough: !!t.completedAt }">
                  {{ t.title }}
                </div>
                <div class="todo-meta">
                  <span
                    v-if="t.plannedDate"
                    class="plan-chip"
                    :class="{ overdue: !t.completedAt && isOverdue(t) }"
                  >
                    {{ planLabel(t) }}
                  </span>
                  <span v-else class="muted">未安排</span>
                </div>
              </div>
              <span class="drag-dots">⠿</span>
            </article>
            <p v-if="allTodos.length === 0" class="muted empty">还没有待办</p>
          </div>
        </section>
      </aside>
    </div>

    <ScheduleEditor
      v-if="editingTodo"
      :todo="editingTodo"
      :default-date="day"
      @updated="onEditorUpdated"
      @close="editingTodo = null"
    />

    <SegmentEditor
      v-if="editingSegment"
      :segment="editingSegment"
      :todos="allTodos"
      @saved="onChildSaved"
      @close="editingSegment = null"
    />

    <JournalEditor
      v-if="editingJournal"
      :entry="editingJournal"
      :default-date="day"
      @saved="onChildSaved"
      @close="editingJournal = null"
    />

    <JournalEditor
      v-if="journalDraftOpen"
      :entry="null"
      :default-date="day"
      @saved="onChildSaved"
      @close="journalDraftOpen = false"
    />
  </div>
</template>

<style scoped>
/* 日期导航与周条合并为一行，给时间轴让出垂直空间；窄屏自动换行。 */
.dayrow {
  display: flex;
  flex-shrink: 0;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
  margin: 0 0 12px;
}
.date-controls {
  display: flex;
  align-items: center;
  gap: 4px;
}
.nav-btn {
  padding: 4px 9px;
}
.zoom-btn {
  padding: 4px 8px;
  font-variant-numeric: tabular-nums;
  color: var(--muted);
}
.date-input {
  width: 138px;
  padding: 4px 8px;
}
.date-weekday {
  min-width: 2.4em;
  color: var(--muted);
  font-size: 12px;
  text-align: center;
}
.weekstrip {
  display: grid;
  flex: 1 1 340px;
  order: 2;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 4px;
}
.weekday {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 1px;
  padding: 3px 2px 4px;
  border-radius: 7px;
  background: var(--panel);
  color: var(--muted);
  line-height: 1.2;
}
.weekday.active {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--text);
}
.weekday.today .dn {
  color: var(--accent);
  font-weight: 700;
}
.wd {
  font-size: 10px;
}
.dn {
  font-size: 14px;
  font-weight: 600;
}
.weekday .count {
  position: absolute;
  top: 2px;
  right: 4px;
  font-size: 9px;
  color: var(--accent);
}
.idle-toggle {
  display: flex;
  order: 3;
  align-items: center;
  gap: 6px;
  margin-left: auto;
  font-size: 12px;
  color: var(--muted);
  cursor: pointer;
  white-space: nowrap;
}
.idle-toggle input {
  width: auto;
}

/* 左侧只保留时间轴，右侧待办栏承载「全天」与全部待办，互不挤压。 */
.board {
  display: grid;
  flex: 1;
  min-height: 0;
  grid-template-columns: minmax(0, 1fr) 252px;
  gap: 12px;
}
.day-panel {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
}
.segmented {
  display: flex;
  flex-shrink: 0;
  align-self: flex-start;
  gap: 2px;
  margin-bottom: 8px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 7px;
  padding: 2px;
}
.segmented button {
  border: none;
  background: transparent;
  color: var(--muted);
  padding: 3px 12px;
  border-radius: 5px;
}
.segmented button.active {
  background: var(--accent-soft);
  color: var(--text);
}
.timeline-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
}

.side-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-height: 0;
}
.untimed-zone {
  display: flex;
  flex-shrink: 0;
  flex-direction: column;
  max-height: 150px;
  padding: 8px 10px;
  border-style: dashed;
}
.untimed-list {
  min-height: 32px;
  overflow-y: auto;
}
.untimed-zone h2,
.todos-panel h2 {
  font-size: 12px;
  color: var(--muted);
  margin: 0 0 6px;
}
.untimed-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 6px;
  border-radius: 6px;
  cursor: pointer;
}
.untimed-item:hover {
  background: var(--panel-2);
}
.untimed-item .title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.untimed-item.done {
  opacity: 0.6;
}
.untimed-item.journal .kind {
  font-size: 10px;
  color: #b58cff;
  border: 1px solid #b58cff;
  border-radius: 8px;
  padding: 0 5px;
  flex-shrink: 0;
}
.overdue {
  color: var(--danger);
}
.overdue-tag {
  font-size: 10px;
  color: var(--danger);
  border: 1px solid var(--danger);
  border-radius: 8px;
  padding: 0 5px;
  flex-shrink: 0;
}
.hint {
  margin: 4px 0 0;
}

.todos-panel {
  display: flex;
  flex: 1;
  flex-direction: column;
  min-height: 0;
  padding: 10px;
}
.todos-panel h2 .total {
  margin-left: 2px;
  color: var(--text);
}
.add-todo {
  flex-shrink: 0;
  margin-bottom: 6px;
}
.add-todo input {
  width: 100%;
  font-size: 12px;
  padding: 4px 6px;
}
.add-todo.shake {
  animation: shake 0.4s;
}
@keyframes shake {
  0%,
  100% {
    transform: translateX(0);
  }
  25% {
    transform: translateX(-6px);
  }
  75% {
    transform: translateX(6px);
  }
}
.todos-scroll {
  flex: 1;
  min-height: 0;
  margin: 0 -4px;
  padding: 0 4px;
  overflow-y: auto;
}
.todo-item {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 5px 4px;
  border-radius: 6px;
  cursor: pointer;
}
.todo-item:hover {
  background: var(--panel-2);
}
.todo-item.done {
  opacity: 0.6;
}
.todo-item.overdue .todo-title {
  color: var(--danger);
}
.todo-main {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.todo-title {
  font-size: 13px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.todo-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 10px;
  color: var(--muted);
}
.plan-chip {
  background: var(--panel-2);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 0 7px;
  font-size: 10px;
  white-space: nowrap;
}
.plan-chip.overdue {
  color: var(--danger);
  border-color: var(--danger);
}
.drag-dots {
  color: var(--muted);
  font-size: 11px;
  cursor: grab;
  flex-shrink: 0;
}
.strikethrough {
  text-decoration: line-through;
  color: var(--muted);
}
.check {
  width: auto;
  flex-shrink: 0;
  cursor: pointer;
}

@media (max-width: 899px) {
  .weekstrip {
    order: 3;
    flex-basis: 100%;
  }
  .idle-toggle {
    order: 2;
  }
  /* 窄屏不再把时间轴和待办挤在同一屏：整页可滚，时间轴保持可用高度，
     待办栏顺次排在下方。 */
  .page--fixed {
    height: auto;
    overflow: visible;
  }
  .board {
    display: flex;
    flex-direction: column;
    flex: none;
    gap: 10px;
  }
  .day-panel {
    flex: none;
    height: max(320px, 55vh);
  }
  .side-panel {
    flex: none;
  }
  .untimed-zone {
    max-height: 120px;
  }
  .todos-panel {
    flex: none;
    max-height: 320px;
  }
}
</style>
