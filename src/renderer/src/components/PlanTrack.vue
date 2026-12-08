<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import type { Todo } from '@shared/types'
import type { MinuteRange, PositionedBlock } from '@shared/schedule'
import {
  dragSelection,
  isSlotOverdue,
  minutesToTime,
  snapMinutes,
  SNAP_MINUTES
} from '@shared/schedule'
import { stableHue } from '@shared/timeline'
import { heightFor, hueVar, laneStyle, planActualLabel, topFor } from '../timeline-geometry'
import PlanDraft from './PlanDraft.vue'
import { isActivationKey } from '../utils'

// 计划轨:待办的时间块,保留原有的拖拽 / 缩放 / 完成 / 超期样式。
// 空白处按住拖动可框选时间段,松开后由 PlanDraft 就地输入标题并创建待办。
const props = defineProps<{
  blocks: PositionedBlock[]
  actualMs: Record<string, number>
  range: MinuteRange
  /** 当前像素刻度(Ctrl+滚轮缩放)。 */
  pxPerMin: number
  now: Date
  draft: MinuteRange | null
  draftBusy: boolean
  /** 拖拽落位占位:吸附后的目标时间段(拖入待办 / 拖动已有块共用)。 */
  dropPreview: MinuteRange | null
}>()

const emit = defineEmits<{
  (e: 'open', todo: Todo): void
  (e: 'drag-start', todo: Todo, ev: DragEvent, grabOffsetMin: number): void
  (e: 'drag-end'): void
  (e: 'reschedule', todo: Todo, startMin: number, endMin: number): void
  (e: 'select-range', startMin: number, endMin: number): void
  (e: 'create-draft', title: string): void
  (e: 'cancel-draft'): void
}>()

interface ResizeState {
  id: string
  startMin: number
  endMin: number
  startY: number
  preview: number
}

interface SelectState {
  anchorMin: number
  currentMin: number
  startY: number
  moved: boolean
}

const resizing = ref<ResizeState | null>(null)
const selecting = ref<SelectState | null>(null)
const draggingId = ref<string | null>(null)
const trackEl = ref<HTMLElement | null>(null)

/** 1×1 透明 GIF:拖动计划块时替换浏览器原生拖影,只保留吸附后的落位占位框。 */
const TRANSPARENT_DRAG_IMAGE = new Image()
TRANSPARENT_DRAG_IMAGE.src =
  'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=='

function grabOffsetMinutes(e: DragEvent): number {
  const el = e.currentTarget instanceof HTMLElement ? e.currentTarget : null
  if (!el) return 0
  const rect = el.getBoundingClientRect()
  return (e.clientY - rect.top) / props.pxPerMin
}

function onBlockDragStart(b: PositionedBlock, e: DragEvent): void {
  draggingId.value = b.todo.id
  // 原生拖影跟手、占位框吸附,两者同时出现会重复且错位;块拖动只保留后者。
  if (e.dataTransfer && TRANSPARENT_DRAG_IMAGE.complete) {
    e.dataTransfer.setDragImage(TRANSPARENT_DRAG_IMAGE, 0, 0)
  }
  // 把抓取点在块内的偏移交给上层:落位时保持该偏移,避免占位框跳到指针顶部。
  emit('drag-start', b.todo, e, grabOffsetMinutes(e))
}

function onBlockDragEnd(): void {
  draggingId.value = null
  emit('drag-end')
}

const dropPreviewStyle = computed(() => {
  const p = props.dropPreview
  if (!p) return null
  return {
    top: `${topFor(p.startMin, props.range, props.pxPerMin)}px`,
    height: `${heightFor(p.startMin, p.endMin, props.range, props.pxPerMin)}px`
  }
})
const dropPreviewLabel = computed(() => {
  const p = props.dropPreview
  return p ? `${minutesToTime(p.startMin)}–${minutesToTime(p.endMin)}` : ''
})

const preview = computed(() => {
  const s = selecting.value
  if (!s) return null
  const range = dragSelection(s.anchorMin, s.currentMin)
  if (!range) return null
  return {
    ...range,
    top: topFor(range.startMin, props.range, props.pxPerMin),
    height: Math.max(2, (range.endMin - range.startMin) * props.pxPerMin),
    label: `${minutesToTime(range.startMin)}–${minutesToTime(range.endMin)}`
  }
})

function isInteractiveTarget(target: EventTarget | null): boolean {
  return (
    target instanceof Element &&
    target.closest('.block, .plan-draft, button, input, textarea, a') !== null
  )
}

function minutesAt(clientY: number, rect: DOMRect): number {
  return props.range.startMin + (clientY - rect.top) / props.pxPerMin
}

function clampToRange(minutes: number): number {
  return Math.max(props.range.startMin, Math.min(props.range.endMin, minutes))
}

function onSelectMove(e: PointerEvent): void {
  const s = selecting.value
  const rect = trackEl.value?.getBoundingClientRect()
  if (!s || !rect) return
  s.currentMin = clampToRange(minutesAt(e.clientY, rect))
  if (Math.abs(e.clientY - s.startY) >= 4) s.moved = true
}

function finishSelection(commit: boolean): void {
  window.removeEventListener('pointermove', onSelectMove)
  const s = selecting.value
  selecting.value = null
  if (!commit || !s || !s.moved) return
  const range = dragSelection(s.anchorMin, s.currentMin)
  if (range) emit('select-range', range.startMin, range.endMin)
}

function onPointerDown(e: PointerEvent): void {
  if (e.button !== 0 || props.draftBusy || isInteractiveTarget(e.target)) return
  const rect = trackEl.value?.getBoundingClientRect()
  if (!rect) return
  const minutes = clampToRange(minutesAt(e.clientY, rect))
  selecting.value = { anchorMin: minutes, currentMin: minutes, startY: e.clientY, moved: false }
  // 捕获指针:拖到应用窗口外再松开也能收到 pointerup,不会留下卡住的选框。
  try {
    trackEl.value?.setPointerCapture(e.pointerId)
  } catch {
    // 合成事件或不支持 pointer capture 的环境退化为 window 监听。
  }
  window.addEventListener('pointermove', onSelectMove)
  window.addEventListener('pointerup', onSelectUp, { once: true })
  window.addEventListener('pointercancel', onSelectCancel, { once: true })
  e.preventDefault()
}

function onSelectUp(): void {
  window.removeEventListener('pointercancel', onSelectCancel)
  finishSelection(true)
}

function onSelectCancel(): void {
  window.removeEventListener('pointerup', onSelectUp)
  finishSelection(false)
}

function isOverdue(t: Todo): boolean {
  return isSlotOverdue(t, props.now)
}

function actualOf(id: string): number {
  return props.actualMs[id] ?? 0
}

/** 块头显示的计划结束时刻:缩放预览时显示会落下的新时刻。 */
function displayEnd(b: PositionedBlock): string | null {
  const r = resizing.value
  return r?.id === b.todo.id ? minutesToTime(r.preview) : b.todo.plannedEnd
}

function styleFor(b: PositionedBlock): Record<string, string> {
  const active = resizing.value?.id === b.todo.id ? resizing.value : null
  const endMin = active ? active.preview : b.endMin
  return {
    top: `${topFor(b.startMin, props.range, props.pxPerMin)}px`,
    height: `${heightFor(b.startMin, endMin, props.range, props.pxPerMin)}px`,
    ...laneStyle(b.lane, b.lanes),
    ...hueVar(stableHue(b.todo.id))
  }
}

function startResize(b: PositionedBlock, e: PointerEvent): void {
  e.preventDefault()
  e.stopPropagation()
  resizing.value = {
    id: b.todo.id,
    startMin: b.startMin,
    endMin: b.endMin,
    startY: e.clientY,
    preview: b.endMin
  }
  window.addEventListener('pointermove', onResizeMove)
  window.addEventListener('pointerup', stopResize, { once: true })
  window.addEventListener('pointercancel', stopResize, { once: true })
}

function onBlockKeydown(b: PositionedBlock, e: KeyboardEvent): void {
  if (e.target !== e.currentTarget) return
  if (isActivationKey(e)) {
    e.preventDefault()
    emit('open', b.todo)
  }
}

function onResizeMove(e: PointerEvent): void {
  const r = resizing.value
  if (!r) return
  const delta = (e.clientY - r.startY) / props.pxPerMin
  r.preview = Math.max(r.startMin + SNAP_MINUTES, Math.min(1439, snapMinutes(r.endMin + delta)))
}

function stopResize(): void {
  window.removeEventListener('pointermove', onResizeMove)
  const r = resizing.value
  resizing.value = null
  if (!r || r.preview === r.endMin) return
  const todo = props.blocks.find((b) => b.todo.id === r.id)?.todo
  if (todo) emit('reschedule', todo, r.startMin, r.preview)
}

const hasBlocks = computed(() => props.blocks.length > 0)

onBeforeUnmount(() => {
  window.removeEventListener('pointermove', onResizeMove)
  window.removeEventListener('pointerup', stopResize)
  window.removeEventListener('pointercancel', stopResize)
  window.removeEventListener('pointermove', onSelectMove)
  window.removeEventListener('pointerup', onSelectUp)
  window.removeEventListener('pointercancel', onSelectCancel)
})
</script>

<template>
  <div ref="trackEl" class="plan-track" @pointerdown="onPointerDown">
    <article
      v-for="b in blocks"
      :key="b.todo.id"
      class="block"
      :class="{
        done: !!b.todo.completedAt,
        overdue: isOverdue(b.todo),
        resizing: resizing?.id === b.todo.id,
        dragging: draggingId === b.todo.id
      }"
      :style="styleFor(b)"
      draggable="true"
      @dragstart="onBlockDragStart(b, $event)"
      @dragend="onBlockDragEnd"
      role="button"
      tabindex="0"
      @click="emit('open', b.todo)"
      @keydown="onBlockKeydown(b, $event)"
    >
      <div class="block-time">
        <span>{{ b.todo.plannedStart }}–{{ displayEnd(b) }}</span>
        <span v-if="isOverdue(b.todo)" class="block-overdue">超期</span>
      </div>
      <div class="block-title" :class="{ strikethrough: !!b.todo.completedAt }">
        {{ b.todo.title }}
      </div>
      <div class="block-meta">
        {{ planActualLabel((b.endMin - b.startMin) * 60000, actualOf(b.todo.id)) }}
      </div>
      <div
        class="resize-handle"
        draggable="false"
        title="拖动调整结束时间"
        @pointerdown="startResize(b, $event)"
        @click.stop
      ></div>
    </article>

    <p v-if="!hasBlocks && !draft && !selecting" class="empty-hint">
      把「待安排」拖到时间轴，或按住空白处拖动快速添加
    </p>

    <div
      v-if="preview"
      class="selection"
      :style="{ top: `${preview?.top ?? 0}px`, height: `${preview?.height ?? 0}px` }"
    >
      <span class="selection-label">{{ preview?.label }}</span>
    </div>

    <div v-if="dropPreviewStyle" class="drop-preview" :style="dropPreviewStyle" aria-hidden="true">
      <span class="drop-preview-label">{{ dropPreviewLabel }}</span>
    </div>

    <PlanDraft
      v-if="draft && !selecting"
      :key="`${draft.startMin}-${draft.endMin}`"
      :range="range"
      :px-per-min="pxPerMin"
      :start-min="draft.startMin"
      :end-min="draft.endMin"
      :busy="draftBusy"
      @submit="emit('create-draft', $event)"
      @cancel="emit('cancel-draft')"
    />
  </div>
</template>

<style scoped>
.plan-track {
  position: absolute;
  inset: 0;
  cursor: crosshair;
}
.block {
  position: absolute;
  z-index: 2;
  background: hsl(var(--hue) 60% 55% / 0.16);
  border: 1px solid hsl(var(--hue) 60% 60% / 0.85);
  border-left-width: 3px;
  border-radius: 6px;
  padding: 2px 6px;
  overflow: hidden;
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.block:hover {
  background: hsl(var(--hue) 60% 55% / 0.26);
}
.block.resizing {
  opacity: 0.75;
}
.block.done {
  opacity: 0.55;
  border-color: var(--done);
  background: rgba(107, 158, 107, 0.12);
}
.block.overdue {
  border-color: var(--danger);
  background: rgba(255, 107, 107, 0.12);
}
/* 拖动中原块只作来源提示,视觉焦点交给吸附占位框。 */
.block.dragging {
  opacity: 0.3;
}
.block-time {
  line-height: 1.2;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 4px;
  font-size: 10px;
  color: var(--muted);
  flex-shrink: 0;
  white-space: nowrap;
}
.block-title {
  font-size: 12px;
  line-height: 1.2;
  flex-shrink: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.block-meta {
  font-size: 10px;
  line-height: 1.2;
  color: var(--muted);
  flex-shrink: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.block-overdue {
  font-size: 9px;
  color: var(--danger);
  flex-shrink: 0;
}
.resize-handle {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  height: 7px;
  cursor: ns-resize;
}
.selection {
  position: absolute;
  left: 0;
  right: 0;
  z-index: 4;
  border: 1px dashed var(--accent);
  border-radius: 4px;
  background: var(--accent-soft);
  pointer-events: none;
}
.drop-preview {
  position: absolute;
  left: 0;
  right: 0;
  z-index: 3;
  border: 1px dashed var(--accent);
  border-radius: 4px;
  background: var(--accent-soft);
  opacity: 0.85;
  pointer-events: none;
}
.drop-preview-label {
  position: absolute;
  top: 2px;
  left: 6px;
  padding: 0 4px;
  border-radius: 4px;
  background: var(--panel);
  color: var(--text);
  font-size: 10px;
  font-weight: 600;
  white-space: nowrap;
}
.selection-label {
  position: absolute;
  top: 2px;
  left: 6px;
  padding: 0 4px;
  border-radius: 4px;
  background: var(--panel);
  color: var(--text);
  font-size: 10px;
  white-space: nowrap;
}
.empty-hint {
  position: absolute;
  top: 10px;
  left: 8px;
  right: 8px;
  margin: 0;
  color: var(--muted);
  font-size: 12px;
  pointer-events: none;
}
.strikethrough {
  text-decoration: line-through;
  color: var(--muted);
}
</style>
