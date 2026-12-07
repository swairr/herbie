<script setup lang="ts">
import { computed } from 'vue'
import { minutesToTime, type MinuteRange } from '@shared/schedule'
import { gridHeight, topFor } from '../timeline-geometry'

// 三轨共享的时间轴:统一小时刻度、now 线、计划 / 实际 / 日志的并排或窄屏单轨布局。
// 各轨内容由具名插槽提供,块定位仍用相同的分钟刻度(见 timeline-geometry)。
const props = defineProps<{
  range: MinuteRange
  /** 当前像素刻度(Ctrl+滚轮缩放);三轨与小时刻度共用同一刻度。 */
  pxPerMin: number
  nowLineTop: number | null
  showPlan: boolean
  showActual: boolean
  showJournal: boolean
}>()

const emit = defineEmits<{
  (e: 'drop-minutes', minutes: number): void
  /** 拖拽经过时间轴:分钟数用于渲染落位占位;null 表示已离开。 */
  (e: 'drag-over-minutes', minutes: number | null): void
}>()

const height = computed(() => gridHeight(props.range, props.pxPerMin))
const hours = computed(() => {
  const out: number[] = []
  for (let m = props.range.startMin; m <= props.range.endMin; m += 60) out.push(m)
  return out
})

const gridClass = computed(() => {
  const count = [props.showPlan, props.showActual, props.showJournal].filter(Boolean).length
  return `cols-${count}`
})

const dropEnabled = computed(() => props.showPlan)

// dragenter/dragleave 会在子元素间成对冒泡,用计数判断真正离开时间轴,
// 避免指针在轨道内移动时占位闪烁。
let dragDepth = 0

function minutesAt(e: DragEvent): number | null {
  const root = e.currentTarget as HTMLElement
  const area = root.querySelector('.area') as HTMLElement | null
  if (!area) return null
  const rect = area.getBoundingClientRect()
  const minutes = props.range.startMin + (e.clientY - rect.top) / props.pxPerMin
  // 指针在表头 / 轨道上下边缘时夹回可见网格,落位占位不会跑到刻度之外。
  return Math.max(props.range.startMin, Math.min(props.range.endMin, minutes))
}

function clearDragPreview(): void {
  dragDepth = 0
  emit('drag-over-minutes', null)
}

function onDragEnter(e: DragEvent): void {
  e.preventDefault()
  dragDepth += 1
}

function onDragOver(e: DragEvent): void {
  e.preventDefault()
  if (!dropEnabled.value) return
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
  const minutes = minutesAt(e)
  if (minutes !== null) emit('drag-over-minutes', minutes)
}

function onDragLeave(): void {
  dragDepth = Math.max(0, dragDepth - 1)
  if (dragDepth === 0) emit('drag-over-minutes', null)
}

function onDrop(e: DragEvent): void {
  e.preventDefault()
  clearDragPreview()
  if (!dropEnabled.value) return
  const minutes = minutesAt(e)
  if (minutes !== null) emit('drop-minutes', minutes)
}
</script>

<template>
  <div
    class="day-timeline"
    @dragenter="onDragEnter"
    @dragover="onDragOver"
    @dragleave="onDragLeave"
    @drop="onDrop"
  >
    <div class="heads" :class="gridClass">
      <div class="gutter"></div>
      <div v-if="showPlan" class="head">计划</div>
      <div v-if="showActual" class="head">实际</div>
      <div v-if="showJournal" class="head">日志</div>
    </div>

    <div class="body">
      <div class="gutter hours" :style="{ height: height + 'px' }">
        <span
          v-for="m in hours"
          :key="m"
          class="hour-label"
          :style="{ top: topFor(m, range, pxPerMin) + 'px' }"
        >
          {{ minutesToTime(m) }}
        </span>
      </div>

      <div class="area" :style="{ height: height + 'px' }">
        <div
          v-for="m in hours"
          :key="m"
          class="hour-line"
          :style="{ top: topFor(m, range, pxPerMin) + 'px' }"
        ></div>
        <div v-if="nowLineTop !== null" class="now-line" :style="{ top: nowLineTop + 'px' }"></div>

        <div class="tracks" :class="gridClass">
          <div v-if="showPlan" class="track track-plan">
            <slot name="plan"></slot>
          </div>
          <div v-if="showActual" class="track track-actual">
            <slot name="actual"></slot>
          </div>
          <div v-if="showJournal" class="track track-journal">
            <slot name="journal"></slot>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.day-timeline {
  min-width: 0;
}
.heads {
  position: sticky;
  top: 0;
  z-index: 6;
  display: grid;
  align-items: end;
  margin-bottom: 4px;
  background: var(--bg);
}
.heads.cols-1 {
  grid-template-columns: 42px minmax(0, 1fr);
}
.heads.cols-2 {
  grid-template-columns: 42px minmax(0, 1fr) minmax(0, 1fr);
}
.heads.cols-3 {
  grid-template-columns: 42px minmax(0, 1fr) minmax(0, 1fr) 120px;
}
.head {
  font-size: 11px;
  color: var(--muted);
  padding-bottom: 2px;
  border-bottom: 1px solid var(--border);
  text-align: center;
}
.body {
  display: flex;
  gap: 0;
}
.gutter {
  width: 42px;
  flex-shrink: 0;
}
.hours {
  position: relative;
}
.hour-label {
  position: absolute;
  right: 0;
  transform: translateY(-50%);
  font-size: 10px;
  color: var(--muted);
  white-space: nowrap;
}
.area {
  position: relative;
  flex: 1;
  min-width: 0;
  border-left: 1px solid var(--border);
}
.hour-line {
  position: absolute;
  left: 0;
  right: 0;
  border-top: 1px solid var(--border);
  opacity: 0.5;
  pointer-events: none;
}
.now-line {
  position: absolute;
  left: 0;
  right: 0;
  border-top: 2px solid var(--danger);
  z-index: 3;
  pointer-events: none;
}
.tracks {
  position: absolute;
  inset: 0;
  display: grid;
}
.tracks.cols-1 {
  grid-template-columns: minmax(0, 1fr);
}
.tracks.cols-2 {
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
}
.tracks.cols-3 {
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 120px;
}
.track {
  position: relative;
  min-width: 0;
}
.track-plan,
.track-actual {
  border-right: 1px dashed var(--border);
}
.track-journal {
  border-right: none;
}
</style>
