type Values = Record<string, string | number>

export function editDimensions(source: Dimensions, values: Values) {
  if (values.edit_size === 'custom') {
    return { width: Number(values.edit_width), height: Number(values.edit_height) }
  }
  const even = (n: number) => Math.max(2, 2 * Math.floor(n / 2))
  return { width: even(source.width), height: even(source.height) }
}

type Dimensions = { width: number; height: number }

export function linkedSize(source: Dimensions, axis: keyof Dimensions, value: number) {
  const other = axis === 'width' ? 'height' : 'width'
  const selected = Math.max(2, Math.round(value / 2) * 2)
  const scaled = Math.round(selected * source[other] / source[axis] / 2) * 2
  const paired = Math.max(2, scaled)
  return axis === 'width'
    ? { edit_width: selected, edit_height: paired }
    : { edit_height: selected, edit_width: paired }
}

export function validEditSize(source: Dimensions, size: Dimensions) {
  const { width, height } = size
  return width >= 2 && height >= 2 &&
    width % 2 === 0 && height % 2 === 0 &&
    Math.abs(width * source.height - height * source.width) < 2 * Math.max(source.width, source.height)
}
