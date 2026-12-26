/** What a screen reader hears for the model and effort control. */
export function modelButtonName({ model, tiers = [], effort = null, fast = false }) {
  return [`Model: ${model}`, tiers.length > 0 && `effort: ${effort ?? 'App default'}`, fast && 'fast mode']
    .filter(Boolean).join(', ')
}
