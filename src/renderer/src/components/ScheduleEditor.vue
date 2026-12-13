<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import type { Todo, TodoSchedule } from '@shared/types'
import { parseLabels } from '@shared/labels'
import { weekdayShort } from '@shared/time'

const props = defineProps<{
  todo: Todo
  defaultDate: string
}>()

const emit = defineEmits<{
  (e: 'updated', todo: Todo): void
  (e: 'close'): void
}>()

const title = ref(props.todo.title)
const detail = ref(props.todo.detail)
const date = ref(props.todo.plannedDate ?? props.defaultDate)
const useTime = ref(Boolean(props.todo.plannedStart && props.todo.plannedEnd))
const start = ref(props.todo.plannedStart ?? '09:00')
const end = ref(props.todo.plannedEnd ?? '10:00')
const error = ref<string | null>(null)
const busy = ref(false)
const labels = computed(() => parseLabels(detail.value))

watch(useTime, (on) => {
  if (!on) return
  if (!start.value) start.value = '09:00'
  if (!end.value) end.value = '10:00'
})

function currentSlot(): TodoSchedule {
  if (!date.value) {
    return { plannedDate: null, plannedStart: null, plannedEnd: null }
  }
  return {
    plannedDate: date.value,
    plannedStart: useTime.value ? start.value || null : null,
    plannedEnd: useTime.value ? end.value || null : null
  }
}

async function save(): Promise<void> {
  error.value = null
  if (!title.value.trim()) {
    error.value = '标题不能为空'
    return
  }
  if (!date.value) {
    error.value = '请先选择日期'
    return
  }
  if (useTime.value) {
    if (!start.value || !end.value) {
      error.value = '请填写开始和结束时间'
      return
    }
    if (start.value >= end.value) {
      error.value = '结束时间必须晚于开始时间'
      return
    }
  }
  busy.value = true
  try {
    // 标题 / 详情与计划时段一起保存:先写文本,再写时段;返回带两者的最新待办。
    await window.api.todos.update(props.todo.id, {
      title: title.value.trim(),
      detail: detail.value
    })
    const updated = await window.api.todos.schedule(props.todo.id, currentSlot())
    emit('updated', updated)
    emit('close')
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    busy.value = false
  }
}

async function clear(): Promise<void> {
  busy.value = true
  error.value = null
  try {
    const updated = await window.api.todos.schedule(props.todo.id, {
      plannedDate: null,
      plannedStart: null,
      plannedEnd: null
    })
    emit('updated', updated)
    emit('close')
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    busy.value = false
  }
}

async function toggleDone(): Promise<void> {
  busy.value = true
  error.value = null
  try {
    const updated = await window.api.todos.toggle(props.todo.id, !props.todo.completedAt)
    emit('updated', updated)
    emit('close')
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <ModalShell :title="title.trim() || todo.title" width="460px" @close="emit('close')">
    <label class="field">
      <span>标题</span>
      <input v-model="title" spellcheck="false" placeholder="待办标题" />
    </label>

    <label class="field">
      <span>详情</span>
      <textarea
        v-model="detail"
        spellcheck="false"
        rows="4"
        placeholder="详情，#标签 自动识别"
      ></textarea>
    </label>
    <p v-if="labels.length" class="hint">将解析标签：{{ labels.join(', ') }}</p>

    <label class="field">
      <span
        >计划日期 <em class="weekday-hint">{{ weekdayShort(date) }}</em></span
      >
      <input v-model="date" type="date" />
    </label>

    <label class="check-row">
      <input v-model="useTime" type="checkbox" />
      <span>安排具体时间段</span>
    </label>

    <div v-if="useTime" class="time-row">
      <label class="field">
        <span>开始</span>
        <input v-model="start" type="time" step="900" />
      </label>
      <label class="field">
        <span>结束</span>
        <input v-model="end" type="time" step="900" />
      </label>
    </div>

    <p v-if="error" class="error">{{ error }}</p>

    <div class="modal-actions">
      <button v-if="todo.plannedDate" class="danger" :disabled="busy" @click="clear">
        清除安排
      </button>
      <button class="ghost" :disabled="busy" @click="toggleDone">
        {{ todo.completedAt ? '取消完成' : '完成' }}
      </button>
      <span class="spacer"></span>
      <button class="ghost" :disabled="busy" @click="emit('close')">取消</button>
      <button class="primary" :disabled="busy" @click="save">保存</button>
    </div>
  </ModalShell>
</template>

<style scoped>
.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.field > span {
  font-size: 12px;
  color: var(--muted);
}
.check-row {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  color: var(--muted);
}
.check-row input {
  width: auto;
}
.time-row {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}
.hint {
  margin: 0;
  font-size: 11px;
  color: var(--muted);
}
.weekday-hint {
  font-style: normal;
  color: var(--text);
}
.error {
  color: var(--danger);
  font-size: 12px;
  margin: 0;
}
.modal-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}
.spacer {
  flex: 1;
}
</style>
