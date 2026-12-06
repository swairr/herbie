<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue'
import type { MinuteRange } from '@shared/schedule'
import { minutesToTime } from '@shared/schedule'
import { isComposingKeyboardEvent } from '../utils'
import { topFor } from '../timeline-geometry'

// 时间轴拖选后出现的便签式新建块:选中区间显示为高亮带,输入标题回车即创建。
// 创建接口留在 ScheduleView,本组件只负责布局、标题输入与提交/取消事件。
const props = defineProps<{
  range: MinuteRange
  /** 当前像素刻度(Ctrl+滚轮缩放)。 */
  pxPerMin: number
  startMin: number
  endMin: number
  busy: boolean
}>()

const emit = defineEmits<{
  (e: 'submit', title: string): void
  (e: 'cancel'): void
}>()

const title = ref('')
const inputEl = ref<HTMLInputElement | null>(null)

const top = computed(() => topFor(props.startMin, props.range, props.pxPerMin))
const bandHeight = computed(() => Math.max(2, (props.endMin - props.startMin) * props.pxPerMin))
const rangeLabel = computed(() => `${minutesToTime(props.startMin)}–${minutesToTime(props.endMin)}`)

function submit(): void {
  const t = title.value.trim()
  if (!t || props.busy) return
  emit('submit', t)
}

function onEnter(e: KeyboardEvent): void {
  if (isComposingKeyboardEvent(e)) return
  e.preventDefault()
  submit()
}

function onEsc(e: KeyboardEvent): void {
  if (isComposingKeyboardEvent(e)) return
  e.preventDefault()
  emit('cancel')
}

onMounted(() => {
  void nextTick(() => inputEl.value?.focus())
})
</script>

<template>
  <div class="plan-draft" :style="{ top: `${top}px` }" @pointerdown.stop @click.stop>
    <div class="draft-band" :style="{ height: `${bandHeight}px` }"></div>
    <div class="draft-editor">
      <div class="draft-head">
        <span class="draft-range">{{ rangeLabel }}</span>
        <span class="draft-hint">回车添加</span>
      </div>
      <input
        ref="inputEl"
        v-model="title"
        spellcheck="false"
        placeholder="待办标题"
        @keydown.enter="onEnter"
        @keydown.esc="onEsc"
      />
      <div class="draft-actions">
        <button class="ghost" type="button" @click="emit('cancel')">取消</button>
        <button class="primary" type="button" :disabled="busy || !title.trim()" @click="submit">
          {{ busy ? '添加中…' : '添加' }}
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.plan-draft {
  position: absolute;
  left: 0;
  right: 0;
  z-index: 5;
}
.draft-band {
  border: 1px dashed var(--accent);
  border-radius: 4px;
  background: var(--accent-soft);
  pointer-events: none;
}
.draft-editor {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin-top: 4px;
  padding: 6px;
  background: var(--panel);
  border: 1px solid var(--accent);
  border-radius: 6px;
  box-shadow: 0 4px 14px rgba(0, 0, 0, 0.35);
}
.draft-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 10px;
  color: var(--muted);
}
.draft-range {
  color: var(--text);
  font-weight: 600;
  white-space: nowrap;
}
.draft-hint {
  white-space: nowrap;
}
.draft-actions {
  display: flex;
  justify-content: flex-end;
  gap: 6px;
}
.draft-actions button {
  padding: 2px 8px;
  font-size: 11px;
}
</style>
