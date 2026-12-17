import type { Workflow } from './types'

export type ParameterSchema =
  | { type: 'integer' | 'number'; default: number; min: number; max?: number; step: number }
  | { type: 'string'; default: string; choices?: string[]; required: boolean; max_length: number }

export function accepts(rule: ParameterSchema | undefined, value: unknown) {
  if (!rule) return false
  if (rule.type === 'string') {
    return typeof value === 'string' && (!rule.required || !!value.trim()) &&
      Array.from(value).length <= rule.max_length && (!rule.choices || rule.choices.includes(value))
  }
  if (typeof value !== 'number' || !Number.isFinite(value)) return false
  if (rule.type === 'integer' && !Number.isInteger(value)) return false
  if (value < rule.min || (rule.max != null && value > rule.max)) return false
  if (!rule.step) return true
  const offset = (value - rule.min) / rule.step
  return Math.abs(offset - Math.round(offset)) <= 1e-7
}

export function inputProps(rule: ParameterSchema) {
  if (rule.type === 'string') return { type: 'text', required: rule.required, maxLength: rule.max_length }
  return { type: 'number', required: true, min: rule.min, max: rule.max, step: rule.step || 'any' }
}

export function choicesFor(workflow: Workflow, key: string) {
  const rule = workflow.parameter_schema[key]
  return rule?.type === 'string' ? rule.choices : undefined
}
