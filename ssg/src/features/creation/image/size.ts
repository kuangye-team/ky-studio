export interface Size { width: number; height: number }
type Values = Record<string, string | number>

// Mirror the engine's size calculation for the preview, including the margins.
export function editDimensions(source: Size, mp: number, values: Values): Size {
  const direction = values.image_scene === 'outpaint' ? values.expand_direction : ''
  const sides = (axis: string, first: string, last: string) =>
    direction === 'all' || direction === axis ? 2 : Number(direction === first || direction === last)
  const x = sides('horizontal', 'left', 'right')
  const y = sides('vertical', 'top', 'bottom')
  const w = source.width * (1 + x / 4)
  const h = source.height * (1 + y / 4)
  const scale = Math.min(values.edit_size === 'maximum' ? Infinity : 1,
    16384 / w, 16384 / h, Math.sqrt(mp * 1024 ** 2 / (w * h)))
  function output(length: number, count: number) {
    const inner = Math.max(1, Math.floor(length * scale))
    return inner + count * Math.max(1, Math.floor(inner / 4))
  }
  return { width: output(source.width, x), height: output(source.height, y) }
}
